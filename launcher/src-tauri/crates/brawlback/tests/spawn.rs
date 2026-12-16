//! How the Brawlback module starts its Dolphin, against recorded reference data (tests/golden/spawn.json): the
//! stand-in program (ppo-common's node_probe, built as this crate's `ppo-brawlback-probe`) as the Dolphin
//! sees the same command line, environment, working folder, start-up flags, handles, console and job, and
//! validate_ticket, disc_md5 (with NodeExecFile) and a match's spawn (r#match::node_spawn) answer the same.

#![cfg(windows)]

use ppo_brawlback::install::{disc_md5, validate_ticket, BrawlbackFiles, NodeExecFile};
use ppo_brawlback::r#match::{node_spawn, ChildEvent};
use ppo_common::node_probe;
use ppo_settings::js_value::JsValue;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[tokio::test(flavor = "multi_thread")]
async fn golden_dolphin_starts_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("brawlback-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (ppo_common::node_os::tmpdir(), "<tmp>".to_owned()), (own, "<own>".to_owned())];
    let mask = |s: &str| temp_names(&masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to)));
    let files = BrawlbackFiles::new(dir.join("Brawlback Root").to_string_lossy().into_owned(), "Dolphin.exe");
    let exe = PathBuf::from(files.dolphin());
    let disc = dir.join("the disc.iso").to_string_lossy().into_owned();
    std::fs::write(&disc, "a disc").unwrap();
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-brawlback-probe"));
    let mut failures = Vec::new();
    let runs = g["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 6);
    for case in runs {
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, &exe, &config);
        let parent = node_probe::parent_env();
        let call = case["call"].as_str().unwrap();
        let result = match call {
            "validateTicket" => match validate_ticket(&files, &JsValue::from_wire(&json!({ "a": 1 })), &NodeExecFile).await {
                Ok((ok, reason)) => json!({ "ok": { "ok": ok, "reason": reason } }),
                Err(e) => json!({ "error": mask(&e.message) }),
            },
            "discMd5" => match disc_md5(&files, &disc, None, &NodeExecFile).await {
                Ok(md5) => json!({ "ok": md5 }),
                Err(e) => json!({ "error": mask(&e.message) }),
            },
            _ => {
                // { ...process.env }
                let env = ppo_common::node_spawn::process_env();
                let args: Vec<String> = ["--user".to_owned(), files.user(), "--batch".to_owned(), "--brawlback-ticket".to_owned(), dir.join("ticket.json").to_string_lossy().into_owned()].to_vec();
                let mut spawned = node_spawn(&files.dolphin(), &args, &env);
                if call == "spawn, killed" {
                    node_probe::wait_seen(&exe).await;
                    (spawned.kill)();
                }
                match spawned.events.recv().await {
                    Some(ChildEvent::Exit { code, signal }) => json!({ "ok": { "code": code, "signal": signal } }),
                    Some(ChildEvent::Error(message)) => json!({ "ok": { "error": message } }),
                    None => json!(null),
                }
            }
        };
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let mut seen = node_probe::normalize(&node_probe::take_seen(&exe), &parent, &masks, false);
        if let Some(cmdline) = seen.get("cmdline").and_then(Value::as_str).map(|c| mask(c)) {
            seen["cmdline"] = json!(cmdline);
        }
        let ours = json!({ "result": result, "seen": seen });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{}: {difference}\n  ours   {ours}\n  theirs {theirs}", case["name"]));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The script's `/(brawlback-[a-z-]+)-\d+-\d+\.json/g` -> `$1-<n>.json`, for the two temporary names.
fn temp_names(s: &str) -> String {
    let mut out = s.to_owned();
    for prefix in ["brawlback-ticket-check-", "brawlback-disc-hash-"] {
        let mut from = 0;
        while let Some(at) = out[from..].find(prefix).map(|i| from + i) {
            let rest = &out[at + prefix.len()..];
            let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
            let a = digits(rest);
            let b = if a > 0 && rest[a..].starts_with('-') { digits(&rest[a + 1..]) } else { 0 };
            if b > 0 && rest[a + 1 + b..].starts_with(".json") {
                out.replace_range(at + prefix.len()..at + prefix.len() + a + 1 + b + 5, "<n>.json");
            }
            from = at + prefix.len();
        }
    }
    out
}
