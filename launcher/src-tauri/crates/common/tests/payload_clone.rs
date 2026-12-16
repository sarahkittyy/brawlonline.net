//! tests/golden/payload_clone.json, recorded reference data: for each kind of value the page or the
//! preload can pass to an endpoint, the value a handler is to be given (a structured clone of it), and
//! the JSON the page's bridge sends for it. Here that JSON is read as a handler registered with
//! `Registry::handle_wire` reads it (`JsValue::from_wire`), described as the recording describes a
//! value, and compared.
//!
//! Each case's hash (what the endpoint wrapper's `JSON.stringify` of the payload throws after the handler:
//! a BigInt's error, a cycle's lines) is compared with `js_payload::json_failure` of the same value.
//!
//! What the bridge gives otherwise, each checked as named below: a hole in a list made in the preload
//! (a structured clone keeps it; the bridge sends `undefined`, what reading it gives), a list's own
//! non-index key made in the preload (dropped), and text with a lone surrogate (the golden file has it
//! as well-formed text marked "(not well formed)"): the bridge sends U+FFFD in its place, as a Rust
//! string cannot hold it.

use ppo_common::js::number_to_string;
use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_ipc::js::{base64_decode, TAG};
use serde_json::{json, Value};

fn number(n: f64) -> Value {
    json!({ "number": if n == 0.0 && n.is_sign_negative() { "-0".to_string() } else { number_to_string(n) } })
}

/// The recording's description of a value as a handler has it.
fn describe(v: &JsValue) -> Value {
    match v {
        JsValue::Undefined => json!("undefined"),
        JsValue::Null => json!("null"),
        JsValue::Bool(b) => json!({ "boolean": b }),
        JsValue::Number(n) => number(*n),
        JsValue::String(s) => json!({ "string": s }),
        JsValue::Date(ms) => json!({ "date": number_to_string(*ms) }),
        JsValue::Array(items) => json!({ "array": items.iter().map(describe).collect::<Vec<_>>() }),
        JsValue::Object(object) => json!({ "object": object.iter().map(|(k, v)| json!([k, describe(v)])).collect::<Vec<_>>() }),
        JsValue::Other(tagged) => {
            let wire = |v: &Value| describe(&JsValue::from_wire(v));
            let field = |key: &str| tagged.get(key).cloned().unwrap_or(Value::Null);
            match tagged.get(TAG).and_then(Value::as_str) {
                Some("bigint") => json!({ "bigint": field("v") }),
                Some("map") => json!({ "map": field("v").as_array().unwrap().iter().map(|pair| json!([wire(&pair[0]), wire(&pair[1])])).collect::<Vec<_>>() }),
                Some("set") => json!({ "set": field("v").as_array().unwrap().iter().map(wire).collect::<Vec<_>>() }),
                Some("bytes") => {
                    let bytes = base64_decode(field("v").as_str().unwrap()).unwrap();
                    json!({ "bytes": field("t"), "hex": bytes.iter().map(|b| format!("{b:02x}")).collect::<String>() })
                }
                Some("error") => json!({ "error": field("name"), "message": field("message") }),
                Some("regexp") => json!({ "object": [], "proto": "RegExp" }),
                Some("booleanObject") => json!({ "object": [], "proto": "Boolean" }),
                Some("numberObject") => json!({ "object": [], "proto": "Number" }),
                Some("bigintObject") => json!({ "object": [], "proto": "BigInt" }),
                Some("stringObject") => {
                    // A String object's own keys are its UTF-16 units' indexes.
                    let text = field("v").as_str().unwrap().to_string();
                    let units: Vec<u16> = text.encode_utf16().collect();
                    let keys: Vec<Value> = units.iter().enumerate().map(|(i, unit)| json!([i.to_string(), { "string": String::from_utf16_lossy(&[*unit]) }])).collect();
                    json!({ "object": keys, "proto": "String" })
                }
                // The object the value is inside of, met again: the recording's "seen".
                Some("ref") => json!("seen"),
                other => panic!("a wire tag {other:?}"),
            }
        }
    }
}

/// A hole read as what reading it gives.
fn holes_read(v: &Value) -> Value {
    match v {
        Value::String(s) if s == "hole" => json!("undefined"),
        Value::Array(items) => Value::Array(items.iter().map(holes_read).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), holes_read(v))).collect()),
        other => other.clone(),
    }
}

#[test]
fn a_handler_reads_every_kind_of_payload_as_the_page_sends_it() {
    let g: Value = serde_json::from_str(include_str!("golden/payload_clone.json")).unwrap();
    let cases = g["cases"].as_array().unwrap();
    assert!(cases.len() >= 58, "{} cases", cases.len());
    let mut wrong = Vec::new();
    let mut compared = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        for (side, wire_key) in [("page", "wire"), ("preload", "preloadWire")] {
            let expected = &case[side];
            let wire = &case[wire_key];
            let what = format!("{name} ({side})");
            if let Some(rejected) = expected.get("rejected") {
                // A function or a symbol: the page's call rejects before anything is sent.
                if wire.get("rejected") != Some(rejected) || wire.get("payload").is_some() {
                    wrong.push(format!("{what}: expected a rejection with {rejected}, the bridge {wire}"));
                }
                compared += 1;
                continue;
            }
            let Some(payload) = wire.get("payload") else {
                wrong.push(format!("{what}: expected {expected}, the bridge sent nothing ({wire})"));
                continue;
            };
            let mut want = expected["value"].clone();
            if want == "nothing" {
                // No argument: the listener's payload parameter is undefined.
                want = json!("undefined");
            }
            if side == "preload" && ["hole", "only a hole", "Array(3)"].contains(&name) {
                want = holes_read(&want);
            }
            if side == "preload" && name == "list with a key" {
                want.as_object_mut().unwrap().shift_remove("extra");
            }
            if name.starts_with("lone surrogate") {
                assert!(!payload.to_string().contains("(not well formed)"), "{what}: {payload}");
                want = serde_json::from_str(&want.to_string().replace(" (not well formed)", "")).unwrap();
            }
            let value = JsValue::from_wire(payload);
            let got = describe(&value);
            if got.to_string() != want.to_string() {
                wrong.push(format!("{what}:\n   got: {got}\n  want: {want}"));
            }
            // The wrapper's hash after the handler: what it throws, as js_payload::hashed throws it.
            let hash = js_payload::json_failure(&value).map(|err| err.js_string());
            if hash.as_deref() != expected.get("hash").and_then(Value::as_str) {
                wrong.push(format!("{what}: the hash throws {hash:?}, expected {:?}", expected.get("hash")));
            }
            compared += 1;
        }
    }
    assert!(wrong.is_empty(), "{} of {compared} differ:\n{}", wrong.len(), wrong.join("\n"));
}
