//! tests/golden/payload_sweep.json, recorded reference data: the 21 endpoints given payloads of every
//! odd shape (a RegExp, the wrapper objects, an object that contains itself among them) in every
//! field they read, signed out and the server
//! at a closed port: the same answers as the bridge sends them or the rejection's text, events,
//! the session store's calls, the ignore list file and log lines. A Date's text is compared without
//! its zone's name (V8 writes ICU's long name).
//!
//! (A test binary of its own: it captures the log and sets TZ.)
#![cfg(windows)]

use ppo_common::js_payload::without_zone_names;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_social::{setup, SocialSetup};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

/// Numbers as doubles (the golden's 5 and the launcher's 5.0 are one value).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_field_takes_any_value() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload_sweep.json")).unwrap()).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let tmp = std::env::temp_dir().join(format!("social-payload-sweep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let online = tmp.join("Online");
    std::fs::create_dir_all(&online).unwrap();
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _gone = Gone(tmp.clone());
    let dir = tmp.to_string_lossy().into_owned();
    let escaped = serde_json::to_string(&dir).unwrap();
    let escaped = escaped[1..escaped.len() - 1].to_owned();

    let calls: Arc<Mutex<Vec<Value>>> = Arc::default();
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let asked = calls.clone();
    let online_dir = online.clone();
    let _client = setup(
        &mut registry,
        Events::new(recorded.clone()),
        SocialSetup {
            accounts_api: "http://127.0.0.1:9/".into(),
            user_data: tmp.clone(),
            session_token: Arc::new(move |uid: String| {
                asked.lock().unwrap().push(json!(["sessionToken", uid]));
                Box::pin(async { None })
            }),
            netplay_online_dir: Arc::new(move || Ok(online_dir.clone())),
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    recorded.take();
    calls.lock().unwrap().clear();
    captured.take();

    let hidden = online.join("chat-hidden.json");
    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let mut got = match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = Value::Array(std::mem::take(&mut *calls.lock().unwrap()));
        got["hidden"] = json!(std::fs::read_to_string(&hidden).ok());
        got["log"] = json!(captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let mut want = json!({});
        for key in ["result", "error", "events", "calls", "hidden", "log"] {
            if let Some(v) = step.get(key) {
                want[key] = v.clone();
            }
        }
        let got = without_zone_names(&norm(got).to_string().replace(&escaped, "<dir>"));
        let want = without_zone_names(&norm(want).to_string());
        if got != want {
            wrong.push(format!("step {i} {channel} {}:\n   got: {got}\n  want: {want}", step["name"]));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {}\n{}",
        wrong.len(),
        steps.len(),
        wrong.iter().filter_map(|w| w.lines().next()).collect::<Vec<_>>().join(" | "),
        wrong.iter().take(30).cloned().collect::<Vec<_>>().join("\n")
    );
}
