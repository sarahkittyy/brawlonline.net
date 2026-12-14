//! How execute_command starts a program, against the original (tests/golden/spawn.golden.ts): the stand-in
//! program (ppo-common's node_probe, built as this crate's `ppo-dolphin-install-probe`) in Dolphin's place
//! sees the same command line, environment, working folder, start-up flags, handles, console and job, and
//! `execute_command` answers the same.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_dolphin_install::execute_command::execute_command;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[tokio::test]
async fn golden_execute_command_starts_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("dolphin-install-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (own, "<own>".to_owned())];
    let mask = |s: &str| masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to));
    let exe = dir.join("Dolphin Folder").join("Dolphin.exe");
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-dolphin-install-probe"));
    let mut failures = Vec::new();
    let runs = g["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 5);
    for case in runs {
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, &exe, &config);
        let parent = node_probe::parent_env();
        let env: Option<Vec<(String, String)>> = match case["env"].as_str() {
            Some("small") => Some(vec![
                ("PPO_PROBE_B".into(), "ünï=côdé".into()),
                ("ppo_probe_b".into(), "lower".into()),
                ("PPO_PROBE_A".into(), String::new()),
                ("SystemRoot".into(), std::env::var("SystemRoot").unwrap_or_default()),
            ]),
            // `{ ...process.env, PPO_PROBE_DOLPHIN: "1" }`
            Some("dolphin") => {
                let mut env = ppo_common::node_spawn::process_env();
                env.push(("PPO_PROBE_DOLPHIN".into(), "1".into()));
                Some(env)
            }
            _ => None,
        };
        let args: Vec<String> = case["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_owned()).collect();
        let result = match execute_command(&exe.to_string_lossy(), &args, env.as_deref()).await {
            Ok(out) => json!({ "ok": mask(&out) }),
            Err(e) => json!({ "error": mask(&e.message), "code": e.code }),
        };
        let seen = node_probe::normalize(&node_probe::take_seen(&exe), &parent, &masks, false);
        let ours = json!({ "result": result, "seen": seen });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{}: {difference}\n  ours   {ours}\n  theirs {theirs}", case["name"]));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
