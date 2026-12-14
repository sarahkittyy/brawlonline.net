//! tests/golden/payload.json (made by golden/payload.golden.ts from setup.ts): the 6 endpoints given
//! payloads of every odd shape, signed out (no request is made): the same answers as the bridge
//! sends them or the rejection's text, events, calls of the stand-ins and log lines.
//!
//! Compared as named here: a Date's text without its zone's name (V8 writes ICU's long name), and a
//! TypeError that names a variable with the launcher's bundle's name (the golden runs the source:
//! `games is not iterable`, the shipped app.js `e is not iterable`).
//!
//! (A test binary of its own: it captures the log and sets TZ.)
#![cfg(windows)]

use futures::future::BoxFuture;
use ppo_common::js_payload::without_zone_names;
use ppo_ipc::{Events, IpcResult, RecordedEvents, Registry};
use ppo_spectate::setup::{setup, SpectateDolphin, SpectateSettings, SpectateSetup};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Stand {
    calls: Arc<Mutex<Vec<Value>>>,
    dir: PathBuf,
}

impl SpectateDolphin for Stand {
    fn spectate_dir(&self) -> IpcResult<String> {
        Ok(self.dir.join("Spectate").to_str().unwrap().to_owned())
    }
    fn netplay_online_dir(&self) -> IpcResult<String> {
        Ok(self.dir.join("Online").to_str().unwrap().to_owned())
    }
    fn write_playback_chat(&self, _id: &str, _chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn write_playback_spectators(&self, _id: &str, _list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        Box::pin(async { Ok(false) })
    }
    fn launch_playback_dolphin(&self, id: &str, comm: Value, pplus_release: Option<String>) -> BoxFuture<'static, IpcResult<()>> {
        self.calls.lock().unwrap().push(json!(["launchPlaybackDolphin", id, comm, { "pplusRelease": pplus_release }]));
        Box::pin(async { Ok(()) })
    }
    fn playback_status(&self, _id: &str) -> BoxFuture<'static, Option<Value>> {
        Box::pin(async { None })
    }
    fn is_playback_open(&self, _id: &str) -> bool {
        false
    }
    fn close_playback_dolphin(&self, id: &str) {
        self.calls.lock().unwrap().push(json!(["closePlaybackDolphin", id]));
    }
}

impl SpectateSettings for Stand {
    fn get_disable_chat(&self) -> bool {
        false
    }
    fn get_close_dolphin_after_spectating(&self) -> bool {
        false
    }
    fn on_disable_chat_change(&self, _listener: Box<dyn Fn() + Send + Sync>) {}
}

/// Numbers as doubles (the golden's 5 and the port's 5.0 are one value).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

/// The bundle's names for the variables V8 names in a TypeError (release/app/dist/main/app.js).
fn bundle_names(text: String) -> String {
    text.replace("TypeError: games is not iterable", "TypeError: e is not iterable")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let log = ppo_core::log::capture();
    let tmp = std::env::temp_dir().join(format!("spectate-payload-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    struct Gone(PathBuf);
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
    let stand = Stand { calls: calls.clone(), dir: tmp.clone() };
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let asked = calls.clone();
    let _client = setup(
        &mut registry,
        Events::new(recorded.clone()),
        SpectateSetup {
            accounts_api: "http://127.0.0.1:9/".into(),
            session_token: Arc::new(move |uid: String| {
                asked.lock().unwrap().push(json!(["sessionToken", uid]));
                Box::pin(async { None })
            }),
            dolphin: Arc::new(stand.clone()),
            settings: Arc::new(stand),
        },
    )
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    recorded.take();
    calls.lock().unwrap().clear();
    log.take();

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let mut got = match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = Value::Array(std::mem::take(&mut *calls.lock().unwrap()));
        got["log"] = json!(log.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let mut want = json!({});
        for key in ["result", "error", "events", "calls", "log"] {
            if let Some(v) = step.get(key) {
                want[key] = v.clone();
            }
        }
        let got = without_zone_names(&norm(got).to_string().replace(&escaped, "<dir>"));
        let want = bundle_names(without_zone_names(&norm(want).to_string()));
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
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
