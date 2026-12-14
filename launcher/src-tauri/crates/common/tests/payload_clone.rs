//! tests/golden/payload_clone.json (golden/payload_clone.golden.js, run in the launcher's Electron):
//! for each kind of value the page or the preload can pass to `ipcRenderer.invoke`, what Electron's
//! `ipcMain.handle` listener is given, and the JSON the Tauri launcher's bridge sends for it. Here
//! that JSON is read as a handler registered with `Registry::handle_wire` reads it
//! (`JsValue::from_wire`), described as the script describes a value, and compared.
//!
//! What the port cannot give, each checked as named below (and listed in crates/ipc/PORT_NOTES.md):
//! a hole in a list made in the preload (Electron keeps it; the bridge sends `undefined`, what
//! reading it gives), a list's own non-index key made in the preload, a RegExp and the Boolean
//! and String wrapper objects (they arrive as plain objects), an object that contains itself (the
//! bridge refuses it), and text with a lone surrogate: Electron gives it as it is (the golden file
//! has it as well-formed text marked "(not well formed)"), the bridge sends U+FFFD in its place, as
//! a Rust string cannot hold it.

use ppo_common::js::number_to_string;
use ppo_common::js_value::JsValue;
use ppo_ipc::js::{base64_decode, TAG};
use serde_json::{json, Value};

fn number(n: f64) -> Value {
    json!({ "number": if n == 0.0 && n.is_sign_negative() { "-0".to_string() } else { number_to_string(n) } })
}

/// The script's `describe`, of a value as a handler has it.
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
fn a_handler_reads_every_kind_of_payload_as_electrons_handler_has_it() {
    let g: Value = serde_json::from_str(include_str!("golden/payload_clone.json")).unwrap();
    let cases = g["cases"].as_array().unwrap();
    assert!(cases.len() >= 58, "{} cases", cases.len());
    let mut wrong = Vec::new();
    let mut compared = 0;
    for case in cases {
        let name = case["name"].as_str().unwrap();
        for (side, wire_key) in [("page", "wire"), ("preload", "preloadWire")] {
            let electron = &case[side];
            let wire = &case[wire_key];
            let what = format!("{name} ({side})");
            if let Some(rejected) = electron.get("rejected") {
                // A function or a symbol: the page's call rejects before anything is sent.
                if wire.get("rejected") != Some(rejected) || wire.get("payload").is_some() {
                    wrong.push(format!("{what}: Electron rejects with {rejected}, the bridge {wire}"));
                }
                compared += 1;
                continue;
            }
            if name == "cycle" {
                assert!(wire["rejected"].as_str().unwrap().contains("contains itself"), "{what}: {wire}");
                continue;
            }
            let Some(payload) = wire.get("payload") else {
                wrong.push(format!("{what}: Electron delivers {electron}, the bridge sent nothing ({wire})"));
                continue;
            };
            let mut want = electron["value"].clone();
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
            if let Some(proto) = want.get("proto").and_then(Value::as_str) {
                assert!(["RegExp", "Boolean", "String"].contains(&proto), "{what}: a prototype {proto}");
                want.as_object_mut().unwrap().shift_remove("proto");
            }
            if name.starts_with("lone surrogate") {
                assert!(!payload.to_string().contains("(not well formed)"), "{what}: {payload}");
                want = serde_json::from_str(&want.to_string().replace(" (not well formed)", "")).unwrap();
            }
            let got = describe(&JsValue::from_wire(payload));
            if got.to_string() != want.to_string() {
                wrong.push(format!("{what}:\n   got: {got}\n  want: {want}"));
            }
            compared += 1;
        }
    }
    assert!(wrong.is_empty(), "{} of {compared} differ:\n{}", wrong.len(), wrong.join("\n"));
}
