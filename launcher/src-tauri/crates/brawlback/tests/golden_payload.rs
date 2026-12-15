//! tests/golden/payload.json (made by golden/payload.golden.ts from setup.ts): Brawlback's endpoints
//! given payloads of every odd shape, nothing installed and no session stored, the server a plain http
//! one elsewhere (a sign-in fails before it asks anything). brawlback_connect, brawlback_watchRooms
//! and brawlback_joinRoom: the same answer as the bridge sends it or the rejection's text, the calls
//! of the stand-ins, the log and the pages opened. The others: whether they answered and the
//! rejection's text.
//!
//! (A test binary of its own: it captures the log.)
#![cfg(windows)]

use ppo_accounts::session_store::Cipher;
use ppo_brawlback::setup::{setup, BrawlbackDolphin, BrawlbackSettings, BrawlbackSetup, BrawlbackSocial};
use ppo_brawlback::transition_window::{HandOverWindow, HandOverWindows, WindowPlace, WorkArea};
use ppo_brawlback::BoxFuture;
use ppo_common::js_payload::without_zone_names;
use ppo_common::node_path::join;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_settings::SettingsSchema;
use ppo_social::types::QueueState;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Backwards;

impl Cipher for Backwards {
    fn is_encryption_available(&self) -> bool {
        true
    }
    fn encrypt_string(&self, plain: &str) -> Result<Vec<u8>, String> {
        Ok(plain.chars().rev().collect::<String>().into_bytes())
    }
    fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String> {
        Ok(String::from_utf8_lossy(encrypted).chars().rev().collect())
    }
}

struct NoWindows;

impl HandOverWindows for NoWindows {
    fn work_area_near(&self, _: Option<(f64, f64)>) -> Result<WorkArea, String> {
        Err("the test asked for the screen".into())
    }
    fn open(&self, _: WindowPlace) -> Result<Arc<dyn HandOverWindow>, String> {
        Err("the test opened a window".into())
    }
}

type Calls = Arc<Mutex<Vec<Value>>>;

struct Dolphin {
    calls: Calls,
    netplay: String,
}

impl BrawlbackDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.netplay.clone()
    }
    fn netplay_user_folder(&self) -> String {
        join(&[&self.netplay, "User"])
    }
    fn plain_sd_card_image(&self) -> Option<String> {
        None
    }
    fn close_netplay_for_brawlback(&self, patient_ms: Option<u64>) -> BoxFuture<'static, Result<(), String>> {
        self.calls.lock().unwrap().push(json!(["closeNetplayForBrawlback", patient_ms]));
        Box::pin(async { Ok(()) })
    }
    fn is_netplay_running(&self) -> bool {
        false
    }
    fn running_other_game(&self) -> bool {
        false
    }
    fn set_brawlback_match(&self, _in_match: Arc<dyn Fn() -> bool + Send + Sync>) {}
    fn on_netplay_closed(&self, _listener: Arc<dyn Fn() + Send + Sync>) {}
}

struct Settings {
    calls: Calls,
    settings: SettingsSchema,
}

impl BrawlbackSettings for Settings {
    fn settings(&self) -> SettingsSchema {
        self.settings.clone()
    }
    fn turn_crossplay_on(&self) -> BoxFuture<'static, Result<(), String>> {
        self.calls.lock().unwrap().push(json!(["updateSettings", [{ "key": "brawlbackCrossplay", "value": true }]]));
        Box::pin(async { Ok(()) })
    }
    fn on_setting_change(&self, _key: &str, _listener: Arc<dyn Fn() + Send + Sync>) {}
}

struct Social;

impl BrawlbackSocial for Social {
    fn queue(&self) -> Option<QueueState> {
        None
    }
    fn on_state(&self, _listener: Arc<dyn Fn(Option<QueueState>) + Send + Sync>) {}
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

fn mask(text: &str, dir: &str) -> String {
    let escaped = serde_json::to_string(dir).unwrap();
    let text = text.replace(&escaped[1..escaped.len() - 1], "<dir>");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("127.0.0.1:") {
        out.push_str(&rest[..at + "127.0.0.1:".len()]);
        rest = &rest[at + "127.0.0.1:".len()..];
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        out.push_str(if digits > 0 { "<port>" } else { "" });
        rest = &rest[digits..];
    }
    out.push_str(rest);
    out
}

const FULL: [&str; 3] = ["brawlback_connect", "brawlback_watchRooms", "brawlback_joinRoom"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/payload.json")).unwrap()).unwrap();
    let captured = ppo_core::log::capture();
    let temp = tempfile::Builder::new().prefix("bbpayload-").tempdir().unwrap();
    let dir = temp.path().to_string_lossy().into_owned();
    let user_data = join(&[&dir, "userData"]);
    std::fs::create_dir_all(&user_data).unwrap();
    std::fs::write(join(&[&dir, "brawlback.zip"]), "not a zip at all").unwrap();
    std::fs::write(join(&[&dir, "pplus.zip"]), "not one either").unwrap();
    let env: HashMap<String, String> = [
        ("PPO_BRAWLBACK_SERVER", "http://brawlback.test".to_string()),
        ("PPO_BRAWLBACK_TEST_PLAYER", "1".into()),
        ("PPO_BRAWLBACK_TEST_NAME", "Payload Tester".into()),
        ("PPO_BRAWLBACK_ZIP", join(&[&dir, "brawlback.zip"])),
        ("PPO_BRAWLBACK_PPLUS_ZIP", join(&[&dir, "pplus.zip"])),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();

    let calls: Calls = Arc::default();
    let mut schema = ppo_settings::default_settings::default_app_settings_at(dir.clone()).settings;
    schema.iso_path = None;
    schema.enable_netplay_replays = true;
    schema.brawlback_crossplay = false;
    schema.brawlback_delay = None;
    schema.brawlback_buffer = Some(2.0);
    schema.brawlback_max_ping = 150.0;
    schema.enable_music = false;
    schema.theme_color = Some("#123456".into());
    let opened: Arc<Mutex<Vec<String>>> = Arc::default();
    let opened2 = opened.clone();
    let mut registry = Registry::new();
    let _handle = setup(
        &mut registry,
        Events::new(RecordedEvents::new()),
        BrawlbackSetup {
            dolphin: Arc::new(Dolphin { calls: calls.clone(), netplay: join(&[&dir, "netplay"]) }),
            settings: Arc::new(Settings { calls: calls.clone(), settings: schema }),
            social: Arc::new(Social),
            windows: Arc::new(NoWindows),
            user_data,
            is_packaged: false,
            when_ready: Arc::new(|| Box::pin(async {})),
            safe_storage: Some(Arc::new(Backwards)),
            open_external: Arc::new(move |url| {
                opened2.lock().unwrap().push(url);
                Box::pin(async { Ok(()) })
            }),
            env: Arc::new(move |name| env.get(name).cloned()),
            platform: "win32".into(),
        },
    );

    tokio::time::sleep(Duration::from_millis(200)).await;
    captured.take();
    calls.lock().unwrap().clear();
    opened.lock().unwrap().clear();

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let answer = registry.invoke(channel, step["payload"].clone()).expect("a handler").await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let log: Vec<String> =
            captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect();
        let made = std::mem::take(&mut *calls.lock().unwrap());
        let pages = std::mem::take(&mut *opened.lock().unwrap());
        let (got, want) = if FULL.contains(&channel) {
            let mut got = match answer {
                Ok(answer) => json!({ "result": answer }),
                Err(err) => json!({ "error": err.js_string() }),
            };
            got["calls"] = json!(made);
            got["log"] = json!(log);
            got["opened"] = json!(pages);
            let mut want = json!({});
            for key in ["result", "error", "calls", "log", "opened"] {
                if let Some(v) = step.get(key) {
                    want[key] = v.clone();
                }
            }
            (got, want)
        } else {
            let mut got = json!({ "answered": answer.is_ok() });
            if let Err(err) = &answer {
                got["error"] = json!(err.js_string());
            }
            let mut want = json!({});
            for key in ["answered", "error"] {
                if let Some(v) = step.get(key) {
                    want[key] = v.clone();
                }
            }
            (got, want)
        };
        let got = without_zone_names(&mask(&norm(got).to_string(), &dir));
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
