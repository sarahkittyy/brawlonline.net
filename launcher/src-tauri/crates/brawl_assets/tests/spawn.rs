//! How DiscIsoSource starts DolphinTool, against recorded reference data (tests/golden/spawn.json): the
//! stand-in program (ppo-common's node_probe, built as this crate's `ppo-brawl-assets-probe`) in
//! DolphinTool's place sees the same command line, environment, working folder, start-up flags,
//! handles, console and job, and `read` answers the same.

#![cfg(windows)]

use ppo_brawl_assets::sources::{DiscIsoOptions, DiscIsoSource, GameFileSource};
use ppo_common::node_probe;
use serde_json::{json, Value};
use std::path::Path;

#[test]
fn golden_dolphin_tool_starts_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(std::path::PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("brawl-assets-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (own, "<own>".to_owned())];
    let mask = |s: &str| masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to));
    let tool = dir.join("tool").join("DolphinTool.exe");
    let iso = dir.join("the disc.iso");
    std::fs::write(&iso, "a disc").unwrap();
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-brawl-assets-probe"));
    let mut failures = Vec::new();
    let runs = g["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    for case in runs {
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, &tool, &config);
        let parent = node_probe::parent_env();
        let opened = DiscIsoSource::open(DiscIsoOptions {
            iso_path: iso.to_string_lossy().into_owned(),
            dolphin_tool_path: tool.to_string_lossy().into_owned(),
            tmp_dir: Some(dir.join("tmp").to_string_lossy().into_owned()),
            exec: None,
        });
        let result = match opened {
            Ok(mut src) => {
                let r = match src.read(case["rel"].as_str().unwrap()) {
                    Ok(data) => json!({ "ok": data.map(|d| d.len()) }),
                    Err(e) => json!({ "error": mask(&e.to_string()) }),
                };
                let _ = src.close();
                r
            }
            Err(e) => json!({ "openError": mask(&e.to_string()) }),
        };
        let seen = node_probe::normalize(&node_probe::take_seen(&tool), &parent, &masks, false);
        let ours = json!({ "result": result, "seen": seen });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{}: {difference}\n  ours   {ours}\n  theirs {theirs}", case["name"]));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
