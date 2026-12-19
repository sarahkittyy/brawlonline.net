//! tests/golden/payload.json, recorded reference data: the 4 endpoints given 75 payloads of every
//! odd shape, the releases from an empty folder: the same answers as the bridge
//! sends them or the rejection's text, emissary_state events, log lines and calls of the settings.
//! A Date's text is compared without its zone's name (V8 writes ICU's long name).
//!
//! (A test binary of its own: it captures the log and sets TZ and PPO_EMISSARY_RELEASES.)
#![cfg(windows)]

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use ppo_common::js_payload::without_zone_names;
use ppo_common::node_path::join;
use ppo_emissary::setup::{setup, EmissaryDolphin, EmissarySettings, EmissarySetup};
use ppo_emissary::test_support::Scratch;
use ppo_ipc::{EventSink, Events, IpcResult, Registry};
use serde_json::{json, Value};

#[derive(Default)]
struct Recorded {
    events: Mutex<Vec<(String, Value)>>,
    asked: Mutex<Vec<String>>,
}

struct Sink(Arc<Recorded>);

impl EventSink for Sink {
    fn emit(&self, channel: &str, payload: Value) {
        self.0.events.lock().unwrap().push((channel.to_owned(), payload));
    }
}

struct Settings {
    dir: String,
    recorded: Arc<Recorded>,
}

impl EmissarySettings for Settings {
    fn iso_path(&self) -> Option<String> {
        Some(join(&[&self.dir, "brawl.iso"]))
    }
    fn plays_with_emissary(&self) -> bool {
        true
    }
    fn emissary_auto_update(&self) -> bool {
        true
    }
    fn on_iso_path_change(&self, _listener: Box<dyn Fn() + Send + Sync>) {
        self.recorded.asked.lock().unwrap().push("onSettingChange(isoPath)".into());
    }
    fn play_with_dolphin(&self) -> BoxFuture<'static, IpcResult<()>> {
        self.recorded.asked.lock().unwrap().push("updateSetting(playProjectPlusWith, \"dolphin\")".into());
        Box::pin(async { Ok(()) })
    }
}

struct Dolphin(String);

impl EmissaryDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        join(&[&self.0, "netplay"])
    }
    fn dolphin_tool_path(&self) -> String {
        join(&[&self.0, "DolphinTool.exe"])
    }
    fn is_emissary_running(&self) -> bool {
        false
    }
    fn netplay_online_dir(&self) -> String {
        join(&[&self.0, "netplay", "Online"])
    }
    fn close_emissary_for_update(&self) -> BoxFuture<'static, Result<bool, String>> {
        Box::pin(async { Ok(false) })
    }
}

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
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_endpoints_take_any_payload() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let log = ppo_core::log::capture();
    let scratch = Scratch::new("payload");
    let dir = scratch.s();
    std::fs::create_dir_all(join(&[&dir, "releases"])).unwrap();
    std::fs::write(join(&[&dir, "brawl.iso"]), "disc").unwrap();
    std::env::set_var("PPO_EMISSARY_RELEASES", join(&[&dir, "releases"]));
    std::env::remove_var("PPO_EMISSARY_TAG");

    let escaped = serde_json::to_string(&dir).unwrap();
    let escaped = escaped[1..escaped.len() - 1].to_owned();
    let time = regex::Regex::new(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{3}Z").unwrap();
    let shown = |v: &Value| -> String { without_zone_names(&time.replace_all(&norm(v.clone()).to_string().replace(&escaped, "<dir>"), "<time>")) };

    let recorded = Arc::new(Recorded::default());
    let mut registry = Registry::new();
    let _handle = setup(
        &mut registry,
        Events::new(Arc::new(Sink(recorded.clone()))),
        EmissarySetup {
            dolphin: Arc::new(Dolphin(dir.clone())),
            settings: Arc::new(Settings { dir: dir.clone(), recorded: recorded.clone() }),
            check_iso: Arc::new(|_| Box::pin(async { true })),
            testing: true,
            under_arm64_translation: false,
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    recorded.events.lock().unwrap().clear();
    recorded.asked.lock().unwrap().clear();
    log.take();

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let mut got = match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let states: Vec<Value> = recorded.events.lock().unwrap().drain(..).filter(|(c, _)| c == "emissary_state").map(|(_, p)| p).collect();
        got["states"] = json!(states);
        got["log"] = json!(log.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        got["asked"] = json!(std::mem::take(&mut *recorded.asked.lock().unwrap()));
        let mut want = json!({});
        for key in ["result", "error", "states", "log", "asked"] {
            if let Some(v) = step.get(key) {
                want[key] = v.clone();
            }
        }
        let (got, want) = (shown(&got), without_zone_names(&norm(want).to_string()));
        if got != want {
            wrong.push(format!("step {i} {channel} {}:\n   got: {got}\n  want: {want}", step["name"]));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), steps.len(), wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
}
