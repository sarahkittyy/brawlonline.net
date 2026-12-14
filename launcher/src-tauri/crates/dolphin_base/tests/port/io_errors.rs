//! A failed file call's error as Node's: the golden file of tests/golden/io_errors.golden.ts (the
//! TypeScript's own functions on a folder where a file is written, a file where a folder is looked
//! into, a missing folder; and `fs.promises.mkdir(..., { recursive: true })`).

use crate::playkey::KeyOnly;
use crate::support::{assert_json, golden, TempDir};
use futures::future::BoxFuture;
use ppo_dolphin_base::hand_off_target::CREATE_ROOM;
use ppo_dolphin_base::input_delay_handoff::{write_input_delay_request, InputDelayChange};
use ppo_dolphin_base::missing_dlls::find_missing_dlls;
use ppo_dolphin_base::node_fs::mkdir_recursive;
use ppo_dolphin_base::playkey::{delete_play_key_file, write_play_key_file};
use ppo_dolphin_base::quit_if_idle::{close_if_idle, QuitIfIdleOptions};
use ppo_dolphin_base::room_handoff::write_room_request;
use ppo_dolphin_base::DolphinError;
use serde_json::{json, Value};
use std::sync::Arc;

/// The scratch folder as "<tmp>", a random id (8-4-4-4-12 lowercase hex digits) as "<id>".
fn scrub(text: &str, root: &str) -> String {
    let text = text.replace(root, "<tmp>");
    let is_id = |s: &str| {
        let parts: Vec<&str> = s.split('-').collect();
        parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    };
    let mut out = String::new();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        if rest.len() >= 36 && rest.is_char_boundary(36) && is_id(&rest[..36]) {
            out.push_str("<id>");
            rest = &rest[36..];
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

#[cfg(windows)]
#[tokio::test]
async fn golden_a_failed_file_call_rejects_with_nodes_error() {
    let g = golden("io_errors");
    let tmp = TempDir::new("io-errors-");
    // (As `path.join` writes it: the target folder may be given with forward slashes.)
    let root = tmp.str().replace('/', "\\");
    let at = |parts: &[&str]| tmp.join(parts);
    std::fs::create_dir(at(&["folder"])).unwrap();
    std::fs::write(at(&["file"]), "x").unwrap();
    for dir in [&["online"][..], &["online", "input-delay.json"], &["online", "join-room.json"], &["online", "quit-if-idle.json"]] {
        std::fs::create_dir(at(dir)).unwrap();
    }
    let cases = g["cases"].as_array().unwrap();
    let mut wrote_folder_file = false;
    for (i, case) in cases.iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let arg = case["arg"].as_str().unwrap().replace("<tmp>", &root);
        // (The script writes `folder\file` after it lists its cases, before it runs them.)
        if !wrote_folder_file {
            std::fs::write(at(&["folder", "file"]), "x").unwrap();
            wrote_folder_file = true;
        }
        let answer: Result<Option<String>, DolphinError> = match name {
            "writePlayKeyFile" => write_play_key_file(&KeyOnly(arg.clone()), &json!({ "uid": "u" })).await.map(|()| None),
            "deletePlayKeyFile" => delete_play_key_file(&KeyOnly(arg.clone())).await.map(|()| None),
            "writeInputDelayRequest" => write_input_delay_request(&arg, InputDelayChange { input_delay: Some(2.0), offline_delay: None }, 0).await.map(|r| Some(serde_json::to_string(&r).unwrap())),
            "writeRoomRequest" => write_room_request(&arg, CREATE_ROOM, 0, None, None).await.map(|r| Some(serde_json::to_string(&r).unwrap())),
            "closeIfIdle" => {
                let sleep: ppo_dolphin_base::room_handoff::SleepFn = Arc::new(|_| -> BoxFuture<'static, ()> { Box::pin(async {}) });
                let opts = QuitIfIdleOptions { answer_timeout_ms: Some(0), sleep: Some(sleep), ..Default::default() };
                close_if_idle(&arg, &|| true, opts).await.map(|closed| Some(closed.to_string()))
            }
            "findMissingDlls" => find_missing_dlls(&arg, Some(&at(&["system"])), Some(&[])).await.map(|found| Some(serde_json::to_string(&found).unwrap())),
            "mkdir" => mkdir_recursive(&arg).await,
            other => panic!("no case {other}"),
        };
        let got = match answer {
            Ok(result) => json!({ "name": name, "arg": case["arg"], "result": result.map(|r| scrub(&r, &root)) }),
            Err(err) => json!({ "name": name, "arg": case["arg"], "error": scrub(&err.js_string(), &root), "code": err.code.map_or(Value::Null, |c| json!(c)) }),
        };
        assert_json(&got, case, format!("case {i} ({name} {})", case["arg"]));
    }
}
