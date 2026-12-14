//! How the SD card checks start DolphinTool, against the original (tests/golden/spawn.golden.ts):
//! the stand-in program (ppo-common's node_probe, built as this crate's `ppo-dolphin-mods-probe`) in
//! DolphinTool's place sees the same command line, environment, working folder, start-up flags,
//! handles, console and job, and `sd_card_root`, `read_sd_listing` and `compare_sd_listing` answer
//! the same.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_dolphin_mods::sd_hash::sd_card_root;
use ppo_dolphin_mods::sd_listing::{compare_sd_listing, read_sd_listing};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[tokio::test(flavor = "multi_thread")]
async fn golden_dolphin_tool_starts_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    let root = g["root"].as_str().unwrap().to_owned();
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("mods-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (own, "<own>".to_owned()), (ppo_common::node_os::tmpdir(), "<tmp>".to_owned())];
    let uuid = regex::Regex::new(r"brawl-online-([a-z-]+)-[0-9a-f-]{36}\.bin").unwrap();
    let mask = |s: &str| {
        let s = masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to));
        uuid.replace_all(&s, "brawl-online-$1-<uuid>.bin").into_owned()
    };
    let tool = dir.join("Dolphin Tool").join("DolphinTool.exe");
    let (t, sd, user) = (tool.to_string_lossy().into_owned(), dir.join("the card.raw").to_string_lossy().into_owned(), dir.join("User").to_string_lossy().into_owned());
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-dolphin-mods-probe"));
    let mut failures = Vec::new();
    for case in g["runs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, &tool, &config);
        let parent = node_probe::parent_env();
        let result = match name {
            "sdCardRoot" => {
                let progress = Arc::new(Mutex::new(Vec::<Value>::new()));
                let seen = progress.clone();
                let on: ppo_dolphin_mods::build_hash::Progress = Arc::new(move |done, total| seen.lock().unwrap().push(json!([done as i64, total as i64])));
                match sd_card_root(&t, &sd, &user, Some(on)).await {
                    Ok(root) => json!({ "ok": { "root": root, "progress": *progress.lock().unwrap() } }),
                    Err(e) => json!({ "error": mask(&e.message) }),
                }
            }
            "sdCardRoot, a failure" => match sd_card_root(&t, &sd, &user, None).await {
                Ok(root) => json!({ "ok": root }),
                Err(e) => json!({ "error": mask(&e.message) }),
            },
            "readSdListing" => match read_sd_listing(&t, &sd, &user).await {
                Ok(listing) => json!({ "ok": listing.root }),
                Err(e) => json!({ "error": mask(&e.message) }),
            },
            _ => match compare_sd_listing(&t, &sd, &user, b"a listing", &root).await {
                Ok(_) => json!({ "ok": "differs" }),
                Err(e) => json!({ "error": mask(&e.message) }),
            },
        };
        let mut seen = node_probe::normalize(&node_probe::take_seen(&tool), &parent, &masks, false);
        if let Some(cmdline) = seen.get("cmdline").and_then(Value::as_str).map(&mask) {
            seen["cmdline"] = json!(cmdline);
        }
        let ours = json!({ "result": result, "seen": seen });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{name}: {difference}\n  ours   {ours}\n  theirs {theirs}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
