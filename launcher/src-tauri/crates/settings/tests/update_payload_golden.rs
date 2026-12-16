//! The `updateSettings` endpoint against recorded answers (tests/golden/update_payload.json): per payload, the
//! answer or the rejection's text, what the windows were told, the Settings file once saved, and `get()`.
//!
//! A list of updates that is not iterable rejects with "e is not iterable" (see `handle_update_settings`); the
//! recording says "updates is not iterable", which the test reads as that.

use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_settings::default_settings::default_app_settings_at;
use ppo_settings::electron_settings::ElectronSettings;
use ppo_settings::js_value::JsValue;
use ppo_settings::setup::handle_update_settings;
use ppo_settings::SettingsManager;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join("update_payload.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// A value as the bridge carries it, read and written again (as the other golden test compares them).
fn wire(value: &Value) -> String {
    serde_json::to_string(&JsValue::from_wire(value).to_wire()).unwrap()
}

fn scratch() -> PathBuf {
    let tmp = env!("CARGO_TARGET_TMPDIR").replace('/', std::path::MAIN_SEPARATOR_STR);
    let dir = PathBuf::from(tmp).join("ppo-settings").join(format!("payload-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_payload_golden() {
    if !cfg!(windows) {
        // The golden file was recorded on Windows: its paths are Windows'.
        return;
    }
    let golden = golden();
    let root = scratch();
    let root_text = root.to_string_lossy().into_owned();
    let root_json = serde_json::to_string(&root_text).unwrap().trim_matches('"').to_owned();
    let clean = |text: &str| text.replace(&root_json, "<root>").replace(&root_text, "<root>");
    let defaults = default_app_settings_at(format!("{root_text}\\home\\Documents\\Brawl Online"));
    let mut wrong = Vec::new();
    let cases = golden["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 42);
    for (index, case) in cases.iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let mut same = |what: &str, got: String, want: String| {
            if got != want {
                wrong.push(format!("{name}: {what}\n   got:  {got}\n   want: {want}"));
            }
        };
        let dir = root.join(format!("profile-{index}"));
        fs::create_dir_all(&dir).unwrap();
        let told = RecordedEvents::new();
        let manager = SettingsManager::with_store(Arc::new(ElectronSettings::new(&dir)), defaults.clone(), Events::new(told.clone())).unwrap();
        let mut registry = Registry::new();
        handle_update_settings(&mut registry, manager.clone());

        let answer = match registry.invoke("updateSettings", case["payload"].clone()).unwrap().await {
            Ok(result) => json!({ "result": result }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        let mut expected = case["answer"].clone();
        if expected["error"] == "TypeError: updates is not iterable" {
            expected["error"] = json!("TypeError: e is not iterable");
        }
        same("answer", wire(&answer), wire(&expected));

        manager.when_saved().await;
        let sent: Vec<Value> = told.take().into_iter().map(|(channel, payload)| json!({ "channel": channel, "payload": payload })).collect();
        same("told", wire(&Value::Array(sent)), wire(&case["told"]));
        let file = match fs::read_to_string(dir.join("Settings")) {
            Ok(text) => Value::String(clean(&text)),
            Err(_) => Value::Null,
        };
        same("file", file.to_string(), case["file"].to_string());
        same("get", clean(&wire(&manager.get_value())), wire(&case["get"]));
    }
    let _ = fs::remove_dir_all(&root);
    assert!(wrong.is_empty(), "{} differences:\n{}", wrong.len(), wrong.join("\n"));
}
