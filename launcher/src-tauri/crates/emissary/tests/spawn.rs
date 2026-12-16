//! How EmissaryRecomp's programs are started, against recorded starts (tests/golden/spawn.json, recorded
//! on Windows from Node's `spawn` and `execFile`): the stand-in program (ppo-common's node_probe, built as this crate's `ppo-emissary-probe`) in the place of
//! the system's tar, the game (its engine question and disc probe), DolphinTool's extract and taskkill
//! sees the same command line, environment, working folder, start-up flags, handles, console and job,
//! and each call answers the same. One test in its own binary: it changes SystemRoot and PATH for a while.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_emissary::abort::AbortController;
use ppo_emissary::close::{close_emissary, CloseOptions};
use ppo_emissary::emissary::{ask_engine, run_extract, run_probe, unpack_archive};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[tokio::test(flavor = "multi_thread")]
async fn golden_programs_start_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("emissary-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (own, "<own>".to_owned())];
    let mask = |s: &str| masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to));
    let at = |parts: &[&str]| parts.iter().fold(dir.clone(), |p, x| p.join(x)).to_string_lossy().into_owned();
    let game = at(&["Emissary Recomp", "WiiCompiled.exe"]);
    let tool = at(&["tool", "DolphinTool.exe"]);
    let tar = at(&["sysroot", "System32", "tar.exe"]);
    let taskkill = at(&["bin", "taskkill.exe"]);
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-emissary-probe"));
    let mut failures = Vec::new();
    for case in g["runs"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let exe = match name {
            "unpackArchive, a .tar.gz" => tar.clone(),
            "runExtract" => tool.clone(),
            "closeEmissary, taskkill" => taskkill.clone(),
            _ => game.clone(),
        };
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, Path::new(&exe), &config);
        let (system_root, path) = (std::env::var("SystemRoot").unwrap(), std::env::var("PATH").unwrap());
        match name {
            "unpackArchive, a .tar.gz" => std::env::set_var("SystemRoot", at(&["sysroot"])),
            "closeEmissary, taskkill" => std::env::set_var("PATH", format!("{};{path}", at(&["bin"]))),
            _ => {}
        }
        let parent = node_probe::parent_env();
        let result = match name {
            "unpackArchive, a .tar.gz" => match unpack_archive(at(&["the release.tar.gz"]), at(&["out dir"]), AbortController::new().signal()).await {
                Ok(()) => json!({ "ok": null }),
                Err(e) => json!({ "error": mask(e.message()) }),
            },
            "askEngine" => json!({ "ok": ask_engine(game.clone()).await }),
            "runProbe" => {
                let probed = run_probe(game.clone(), at(&["the disc.rvz"]), Some(AbortController::new().signal())).await;
                json!({ "ok": { "code": probed.code, "line": mask(&probed.line) } })
            }
            "runExtract" => {
                let percents = Arc::new(Mutex::new(Vec::<Value>::new()));
                let seen = percents.clone();
                let on: Arc<dyn Fn(f64) + Send + Sync> = Arc::new(move |p| seen.lock().unwrap().push(json!(p as i64)));
                match run_extract(tool.clone(), at(&["the disc.iso"]), at(&["out dir"]), on, AbortController::new().signal()).await {
                    Ok(()) => json!({ "ok": *percents.lock().unwrap() }),
                    Err(e) => json!({ "error": mask(e.message()) }),
                }
            }
            _ => {
                let seen_file = node_probe::seen_path(Path::new(&taskkill));
                let is_open = move || !seen_file.exists();
                let opts = CloseOptions {
                    platform: Some("win32".into()),
                    sleep: Some(Box::new(|_| Box::pin(tokio::time::sleep(std::time::Duration::from_millis(20))))),
                    ..Default::default()
                };
                match close_emissary(Some(4242), &is_open, &|| {}, opts).await {
                    Ok(closed) => json!({ "ok": closed }),
                    Err(e) => json!({ "error": e.0 }),
                }
            }
        };
        std::env::set_var("SystemRoot", system_root);
        std::env::set_var("PATH", path);
        let seen = node_probe::normalize(&node_probe::take_seen(Path::new(&exe)), &parent, &masks, false);
        let ours = json!({ "result": result, "seen": seen });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{name}: {difference}\n  ours   {ours}\n  theirs {theirs}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
