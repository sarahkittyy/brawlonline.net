//! tests/golden/payload.json, recorded reference data: the 3 endpoints given 71 payloads of every
//! odd shape (among them a RegExp, the wrapper objects, an object that contains itself, and
//! `new String("pplus")` for `game`), no disc set and the cache in a scratch folder: the same answers as
//! the bridge sends them or the rejection's text, events, calls of the stand-ins and log lines. A
//! Date's text is compared without its zone's name (V8 writes ICU's long name).
//!
//! (A test binary of its own: it captures the log and sets TZ.)
#![cfg(windows)]

use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt};
use ppo_common::js_payload::without_zone_names;
use ppo_dolphin_base::DolphinResult;
use ppo_game_assets::game_stage_icons::find_card_fn;
use ppo_game_assets::setup::{setup, DolphinManagerForGameAssets, GameAssetsSetup};
use ppo_ipc::{Events, RecordedEvents, Registry};
use serde_json::{json, Value};

struct Fake {
    calls: Arc<Mutex<Vec<String>>>,
    dir: String,
}

impl DolphinManagerForGameAssets for Fake {
    fn netplay_sd_card_image(&self) -> String {
        format!("{}\\User\\Wii\\sd.raw", self.dir)
    }
    fn ensure_netplay_user_folder(&self) -> BoxFuture<'static, DolphinResult<()>> {
        self.calls.lock().unwrap().push("ensureUserFolder".into());
        async { Ok(()) }.boxed()
    }
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>> {
        self.calls.lock().unwrap().push("bundledDolphinReady".into());
        async { Ok(()) }.boxed()
    }
    fn dolphin_tool_path(&self) -> String {
        format!("{}\\Dolphin\\DolphinTool.exe", self.dir)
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
async fn the_endpoints_take_any_payload() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let tmp = std::env::temp_dir().join(format!("game-assets-payload-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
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

    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let cache = format!("{dir}\\cache");
    let mut registry = Registry::new();
    let recorded = RecordedEvents::new();
    let game_assets = setup(
        &mut registry,
        Events::new(recorded.clone()),
        GameAssetsSetup {
            is_packaged: true,
            cwd: dir.clone(),
            user_data: format!("{dir}\\userData"),
            env: Arc::new(move |name| (name == "PPO_ASSET_CACHE").then(|| cache.clone())),
            when_ready: futures::future::ready(()).boxed(),
            iso_path: Arc::new(|| None),
            dolphin_manager: Arc::new(Fake { calls: calls.clone(), dir: dir.clone() }),
            check_iso: {
                let calls = calls.clone();
                Arc::new(move |iso_path| {
                    calls.lock().unwrap().push(format!("checkIso {iso_path}"));
                    async { ppo_common::types::IsoValidity::Valid }.boxed()
                })
            },
            find_game_card: {
                let calls = calls.clone();
                find_card_fn(move |game: Value| {
                    // (`findGameCard ${game}`.)
                    calls.lock().unwrap().push(format!("findGameCard {}", ppo_common::js_payload::string_of(&ppo_common::js_value::JsValue::from_wire(&game))));
                    async move { Ok(None) }
                })
            },
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    game_assets.game_assets_manager.idle().await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    recorded.take();
    calls.lock().unwrap().clear();
    captured.take();

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let mut got = match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        game_assets.game_assets_manager.idle().await;
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = json!(std::mem::take(&mut *calls.lock().unwrap()));
        got["log"] = json!(captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let mut want = json!({});
        for key in ["result", "error", "events", "calls", "log"] {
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
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
