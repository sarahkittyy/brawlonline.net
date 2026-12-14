//! The ignore list's write when it fails, against the original's (tests/golden/hidden_write.json,
//! made by hidden_write.golden.ts): Node's error for each place it can fail, the files left, and
//! what `social_setIgnored` answers and logs.
#![cfg(windows)]

mod common;

use common::temp_dir;
use ppo_core::log::Level;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_social::shared_files::{write_hidden, HIDDEN_FILE};
use ppo_social::{setup, SocialSetup};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

const CAROL: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/hidden_write.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn masked(text: &str, dir: &Path) -> String {
    text.replace(&*dir.to_string_lossy(), "<dir>").replace(&std::process::id().to_string(), "<pid>")
}

fn make(dir: &Path, entries: &Value) {
    for entry in entries.as_array().unwrap() {
        let entry = entry.as_str().unwrap().replace("<pid>", &std::process::id().to_string());
        let full = dir.join(entry.trim_end_matches('/'));
        if entry.ends_with('/') {
            std::fs::create_dir_all(&full).unwrap();
        } else {
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, "x").unwrap();
        }
    }
}

fn list_files(dir: &Path, base: &Path) -> Vec<String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()).collect();
    entries.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
    for entry in entries {
        let full = entry.path();
        let rel = full.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
        if entry.file_type().unwrap().is_dir() {
            out.push(masked(&format!("{rel}/"), base));
            out.extend(list_files(&full, base));
        } else {
            out.push(masked(&format!("{rel} {}", std::fs::read_to_string(&full).unwrap().len()), base));
        }
    }
    out
}

#[tokio::test]
async fn a_failed_write_is_nodes_error() {
    let golden = golden();
    let root = temp_dir("social-hidden-write-");
    for (i, case) in golden["writes"].as_array().unwrap().iter().enumerate() {
        let dir = root.join(i.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        make(&dir, &case["make"]);
        let online = case["online"].as_str().unwrap().split('/').fold(dir.clone(), |p, part| p.join(part));
        let error = match write_hidden(&online, &[CAROL.to_owned()], HIDDEN_FILE).await {
            Ok(()) => Value::Null,
            Err(err) => json!({ "code": err.code, "message": masked(&err.message, &dir) }),
        };
        ppo_common::assert_json_eq!(error, case["error"], "{}", case["name"]);
        ppo_common::assert_json_eq!(json!(list_files(&dir, &dir)), case["after"], "{}", case["name"]);
    }

    // The endpoint.
    let dir = root.join("endpoint");
    make(&dir, &json!(["Online/chat-hidden.json/"]));
    let online_dir = dir.join("Online");
    let mut registry = Registry::new();
    setup(
        &mut registry,
        Events::new(RecordedEvents::new()),
        SocialSetup {
            accounts_api: "http://127.0.0.1:9".into(),
            user_data: dir.clone(),
            session_token: Arc::new(|_| Box::pin(async { None })),
            netplay_online_dir: Arc::new(move || Ok(online_dir.clone())),
        },
    );
    let captured = ppo_core::log::capture();
    let err = registry.invoke("social_setIgnored", json!({ "uid": CAROL, "ignored": true })).unwrap().await.unwrap_err();
    let rejected = masked(&format!("Error invoking remote method 'social_setIgnored': {}", err.js_string()), &dir);
    ppo_common::assert_json_eq!(json!(rejected), golden["endpoint"]["rejected"]);
    let warned: Vec<String> = captured
        .take()
        .into_iter()
        .filter(|line| line.level == Level::Warn)
        .map(|line| format!("warn: {}", masked(&line.text, &dir)))
        .collect();
    // (The "error" line is utils/ipc.ts's, of every endpoint that fails.)
    let expected: Vec<Value> =
        golden["endpoint"]["logged"].as_array().unwrap().iter().filter(|l| l.as_str().unwrap().starts_with("warn:")).cloned().collect();
    ppo_common::assert_json_eq!(json!(warned), json!(expected));
    let _ = std::fs::remove_dir_all(&root);
}
