//! Payload values as the original's endpoints took them (tests/golden/payload.json, made by
//! payload.golden.ts): `!!v`, `===`, `String(v)` and `JSON.stringify` of every kind of value the
//! page can send, and the endpoints' answers and rejections with payloads of every shape, the
//! client not connected (the ignore list file after each step).

mod common;

use common::temp_dir;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_social::payload::{string_of, strict_equals, to_json, truthy};
use ppo_social::{setup, SocialSetup};
use serde_json::{json, Value};
use std::sync::Arc;

fn golden() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/payload.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// A value as a payload's field arrives: `{ x: value }` through the bridge, then `plain` (an
/// `undefined` field is absent).
fn field(wire: &Value) -> Option<Value> {
    ppo_ipc::js::plain(json!({ "x": wire })).get("x").cloned()
}

/// An object of the page's own with the tag's key: the bridge wraps it (`{ $ppo: "object", v }`),
/// and ppo_ipc's `plain` unwraps it before a handler sees it, so it reads as the value its key
/// names (PORT_NOTES.md, "Deviations"). The page sends none.
fn wraps_an_object_with_the_tag_key(wire: &Value) -> bool {
    wire.to_string().contains(r#""$ppo":"object""#)
}

#[test]
fn values_are_taken_as_javascript_takes_them() {
    let golden = golden();
    let values = golden["values"].as_array().unwrap();
    let mut fields = Vec::new();
    for case in values {
        let name = case["name"].as_str().unwrap();
        let v = field(&case["wire"]);
        if wraps_an_object_with_the_tag_key(&case["wire"]) {
            continue;
        }
        ppo_common::assert_json_eq!(Value::Bool(v.as_ref().is_some_and(truthy)), case["truthy"], "!!{name}");
        // `String(v)`: an absent field is undefined.
        let text = match &v {
            None => Some("undefined".to_owned()),
            Some(v) => string_of(v),
        };
        match text {
            Some(text) => ppo_common::assert_json_eq!(json!({ "value": text }), case["string"], "String({name})"),
            // A Date's text is not made (string_of's note): its weekday and a space.
            None => {
                let expected = case["string"]["value"].as_str().unwrap();
                assert!(expected == "Invalid Date" || expected.as_bytes()[3] == b' ', "String({name}) is {expected}");
            }
        }
        let object = json!({ "x": v.clone().unwrap_or_else(ppo_ipc::js::undefined) });
        let written = match to_json(&object) {
            Ok(json) => json!({ "value": ppo_social::js::json_stringify(&json.unwrap()) }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        ppo_common::assert_json_eq!(written, case["json"], "JSON.stringify({{ x: {name} }})");
        fields.push((name, v));
    }
    let mut equal = Vec::new();
    for (a, va) in &fields {
        for (b, vb) in &fields {
            let same = match (va, vb) {
                (None, None) => true,
                (Some(x), Some(y)) => strict_equals(x, y),
                _ => false,
            };
            if same {
                equal.push(json!([a, b]));
            }
        }
    }
    let expected: Vec<Value> = golden["equal"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|pair| pair.as_array().unwrap().iter().all(|name| fields.iter().any(|(n, _)| *n == name.as_str().unwrap())))
        .cloned()
        .collect();
    ppo_common::assert_json_eq!(Value::Array(equal), Value::Array(expected));
}

#[tokio::test]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let dir = temp_dir("social-payload-");
    let online = dir.join("Online");
    std::fs::create_dir_all(&online).unwrap();
    let online_dir = online.clone();
    let mut registry = Registry::new();
    setup(
        &mut registry,
        Events::new(RecordedEvents::new()),
        SocialSetup {
            accounts_api: "http://127.0.0.1:9/".into(),
            user_data: dir.clone(),
            session_token: Arc::new(|_| Box::pin(async { None })),
            netplay_online_dir: Arc::new(move || Ok(online_dir.clone())),
        },
    );
    let hidden = online.join("chat-hidden.json");
    let golden = golden();
    let steps = golden["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        if wraps_an_object_with_the_tag_key(&step["payload"]) {
            // (Still answered; the file it leaves is compared from the next step on.)
            let _ = registry.invoke(channel, step["payload"].clone()).unwrap().await;
            if let Some(text) = step["hidden"].as_str() {
                std::fs::write(&hidden, text).unwrap();
            }
            continue;
        }
        let answer = registry.invoke(channel, step["payload"].clone()).unwrap().await;
        let got = match answer {
            Ok(result) => json!({ "result": result }),
            Err(err) => json!({ "rejected": format!("Error invoking remote method '{channel}': {}", err.js_string()) }),
        };
        let mut expected = json!({});
        for key in ["result", "rejected"] {
            if let Some(v) = step.get(key) {
                expected[key] = v.clone();
            }
        }
        // The bridge sends `undefined` and `null` alike as null (ppo_ipc's `plain`): a destructured
        // null payload reads as undefined (PORT_NOTES.md, "Deviations").
        if step["payload"].is_null() {
            if let Some(text) = expected["rejected"].as_str() {
                expected["rejected"] = json!(text.replace("of 'object null' as it is null.", "of 'undefined' as it is undefined."));
            }
        }
        // (Key order included at every depth: the page sees it.)
        if let Some(difference) = ppo_common::testing::json_difference(&got, &expected) {
            wrong.push(format!("{i} {channel} {}: {difference}: {got} != {expected}", step["payload"]));
        }
        let file = std::fs::read_to_string(&hidden).ok();
        if json!(file) != step["hidden"] {
            wrong.push(format!("{i} {channel} {}: the file is {file:?}", step["payload"]));
        }
    }
    assert!(wrong.is_empty(), "{} of {} steps differ:\n{}", wrong.len(), steps.len(), wrong.join("\n"));
    let _ = std::fs::remove_dir_all(&dir);
}
