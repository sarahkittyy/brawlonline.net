//! How the main module starts programs, against tests/golden/spawn.json (recorded from Node's spawn): the stand-in
//! program (ppo-common's node_probe, built as this crate's `ppo-main-probe`) as wevtutil.exe, powershell.exe
//! (under cmd.exe) and tracert.exe in a folder put first in PATH sees the same command line, environment,
//! working folder, start-up flags, handles, console and job, and driver_events_text, verify_update_signature
//! and count_hops answer the same. One test in its own binary: it changes PATH for a while.

#![cfg(windows)]

use ppo_common::node_probe;
use ppo_main::gpu_driver_events::driver_events_text;
use ppo_main::net::default_gateway::{v4_default_gateway, NodeSpawner};
use ppo_main::traceroute::{count_hops, CountHopsOptions};
use ppo_main::update_engine::install::{self, InstallOps};
use ppo_main::update_signature::{run_in_shell, verify_update_signature, SignatureLogger};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[tokio::test(flavor = "multi_thread")]
async fn golden_programs_start_as_under_node() {
    let g: Value = serde_json::from_str(include_str!("golden/spawn.json")).unwrap();
    // cmd.exe gives its children PROMPT=$P$G when its own environment has none; the script was run
    // with it set, so a shell's child has no name its parent lacks. The same here, whatever shell
    // started the test (see ppo-common's tests/node_exec.rs).
    if cfg!(windows) && std::env::var_os("PROMPT").is_none() {
        std::env::set_var("PROMPT", "$P$G");
    }
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let dir = base.join(format!("main-spawn-rs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let d = dir.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(d.clone(), "<dir>".to_owned()), (own, "<own>".to_owned())];
    let mask = |s: &str| masks.iter().fold(s.to_owned(), |s, (from, to)| s.replace(from.as_str(), to));
    let bin = dir.join("bin");
    let path_before = std::env::var("PATH").unwrap();
    // (a short PATH: cmd.exe does not search one past 8191 characters, as cargo test's can be)
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    std::env::set_var("PATH", format!("{};{root}\\System32;{root}", bin.to_string_lossy()));
    let installer = dir.join("the update's installer.exe").to_string_lossy().into_owned();
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-main-probe"));
    let mut failures = Vec::new();
    let runs = g["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 10);
    for case in runs {
        let program = case["program"].as_str().unwrap();
        let exe = match program {
            "installer" => dir.join("the update").join("Brawl Online Setup.exe"),
            "gateway" => bin.join("powershell.exe"),
            _ => bin.join(format!("{program}.exe")),
        };
        let config: Vec<(String, String)> =
            case["config"].as_array().unwrap().iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
        let lingers = config.iter().any(|(k, _)| k == "linger");
        let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        node_probe::install(probe, &exe, &config);
        let parent = node_probe::parent_env();
        let logs = Arc::new(Mutex::new(Vec::<String>::new()));
        let result = match program {
            "wevtutil" => json!({ "ok": driver_events_text().await }),
            "powershell" => {
                let (info, warn) = (logs.clone(), logs.clone());
                let logger = SignatureLogger {
                    info: Arc::new(move |m: &str| info.lock().unwrap().push(format!("info {m}"))),
                    warn: Arc::new(move |m: &str| warn.lock().unwrap().push(format!("warn {m}"))),
                };
                let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64;
                match verify_update_signature(&["Test".to_owned()], &installer, &logger, &run_in_shell, &now).await {
                    Ok(answer) => json!({ "ok": answer }),
                    Err(e) => json!({ "error": mask(&e.message) }),
                }
            }
            "gateway" => match v4_default_gateway(ppo_core::Platform::Windows, &NodeSpawner).await {
                Ok(gateway) => json!({ "ok": gateway }),
                Err(e) => json!({ "error": mask(&e.0) }),
            },
            "installer" => {
                // BaseUpdater.spawnLog: SystemOps' detached start with the process's own environment.
                let args: Vec<String> = ["--updated", "/S", "--force-run", "--package-file=C:\\a b\\p.7z"].map(String::from).to_vec();
                let started = install::SystemOps.spawn_detached(&exe.to_string_lossy(), &args, None);
                node_probe::wait_seen(&exe).await;
                json!({ "ok": started.is_ok() })
            }
            _ => {
                let options = CountHopsOptions { timeout_ms: Some(if lingers { 1500.0 } else { 9000.0 }), ..Default::default() };
                match count_hops("192.0.2.1", options).await {
                    Ok(hops) => json!({ "ok": { "hops": hops.hops, "finished": hops.finished } }),
                    Err(e) => json!({ "error": mask(&e.message) }),
                }
            }
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let result = mask_value(&result, &mask);
        let logs: Vec<String> = logs.lock().unwrap().iter().map(|l| mask(l)).collect();
        let seen = node_probe::normalize(&node_probe::take_seen(&exe), &parent, &masks, program == "powershell" || program == "installer");
        let ours = json!({ "result": result, "logs": logs, "seen": seen });
        let theirs = json!({ "result": case["result"], "logs": case["logs"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{}: {difference}\n  ours   {ours}\n  theirs {theirs}", case["name"]));
        }
    }
    std::env::set_var("PATH", path_before);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every text in `v` masked (the script masks the JSON text, which is the same for these paths).
fn mask_value(v: &Value, mask: &dyn Fn(&str) -> String) -> Value {
    match v {
        Value::String(s) => Value::String(mask(s)),
        Value::Array(a) => Value::Array(a.iter().map(|x| mask_value(x, mask)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), mask_value(x, mask))).collect()),
        _ => v.clone(),
    }
}
