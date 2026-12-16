//! node_spawn and node_exec against Node 20's own spawn and execFile (tests/golden/node_exec.json,
//! recorded on Windows 11): the stand-in program (node_probe/main.rs) started the
//! same ways sees the same command line, environment block, working folder, start-up information,
//! standard handles, console and job, and the caller gets the same output, exit and error object.

#![cfg(windows)]

use ppo_common::abort::AbortController;
use ppo_common::node_exec::{exec_file_node, ErrorCode, ExecData, ExecEncoding, ExecFileError, ExecFileOptions};
use ppo_common::node_probe;
use ppo_common::node_spawn::{self, NodeShell, NodeSpawnOptions, NodeStdio};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/node_exec.json")).unwrap()
}

fn error_object(e: &ExecFileError) -> Value {
    let mut o = Map::new();
    o.insert("name".into(), json!(e.name));
    o.insert("message".into(), json!(e.message));
    if let Some(code) = &e.code {
        o.insert(
            "code".into(),
            match code {
                ErrorCode::Number(n) => json!(n),
                ErrorCode::Text(t) => json!(t),
                ErrorCode::Null => Value::Null,
            },
        );
    }
    if let Some(killed) = e.killed {
        o.insert("killed".into(), json!(killed));
    }
    if let Some(signal) = &e.signal {
        o.insert("signal".into(), json!(signal));
    }
    o.insert("cmd".into(), json!(e.cmd));
    if let Some(errno) = e.errno {
        o.insert("errno".into(), json!(errno));
    }
    if let Some(syscall) = &e.syscall {
        o.insert("syscall".into(), json!(syscall));
    }
    if let Some(path) = &e.path {
        o.insert("path".into(), json!(path));
    }
    if let Some(args) = &e.spawnargs {
        o.insert("spawnargs".into(), json!(args));
    }
    Value::Object(o)
}

/// What the golden keeps of an output: bytes as hex; a text past 400 UTF-16 units as its length, start and end.
fn data(d: &ExecData) -> Value {
    match d {
        ExecData::Bytes(b) => json!({ "hex": b.iter().map(|x| format!("{x:02x}")).collect::<String>() }),
        ExecData::Text(t) => text(t),
    }
}

fn text(t: &str) -> Value {
    let units: Vec<u16> = t.encode_utf16().collect();
    if units.len() > 400 {
        json!({
            "length": units.len(),
            "start": String::from_utf16_lossy(&units[..40]),
            "end": String::from_utf16_lossy(&units[units.len() - 40..]),
        })
    } else {
        json!(t)
    }
}

fn mask(v: &Value, masks: &[(String, String)]) -> Value {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            for (from, to) in masks {
                s = s.replace(from.as_str(), to);
            }
            Value::String(s)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| mask(x, masks)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), mask(x, masks))).collect()),
        other => other.clone(),
    }
}

async fn read_all(pipe: Option<node_spawn::NodeChildOutput>) -> String {
    let Some(mut pipe) = pipe else { return String::new() };
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().map(|x| x.as_str().unwrap().to_owned()).collect()).unwrap_or_default()
}

fn stdio_of(v: &Value) -> [NodeStdio; 3] {
    let one = |s: &str| if s == "ignore" { NodeStdio::Ignore } else { NodeStdio::Pipe };
    match v {
        Value::String(s) => [one(s); 3],
        Value::Array(a) => [one(a[0].as_str().unwrap()), one(a[1].as_str().unwrap()), one(a[2].as_str().unwrap())],
        _ => [NodeStdio::Pipe; 3],
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_starts_and_collects_as_node() {
    let g = golden();
    // cmd.exe gives its children PROMPT=$P$G when its own environment has none. The script was run
    // from a shell that had it (npm's cmd.exe), so in the golden file a shell's child has no name
    // its parent lacks. Started from a shell without PROMPT, the test would see one more: have it
    // here too, with the value cmd.exe gives it.
    if cfg!(windows) && std::env::var_os("PROMPT").is_none() {
        std::env::set_var("PROMPT", "$P$G");
    }
    let base = std::env::var("PPO_SPAWN_SCRATCH").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
    let scratch = base.join(format!("exec-rs-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let dir = scratch.to_string_lossy().into_owned();
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let masks = vec![(dir.clone(), "<dir>".to_owned()), (own, "<own>".to_owned())];
    let probe = Path::new(env!("CARGO_BIN_EXE_ppo-node-probe"));
    let program = |name: &str| -> PathBuf {
        match name {
            "plain" => scratch.join("plain").join("probe.exe"),
            "spaced" => scratch.join("with space").join("pröbe 漢字.exe"),
            "missing" => scratch.join("plain").join("nothing here.exe"),
            _ => scratch.join("plain").join("tool.bat"),
        }
    };
    let runs = g["runs"].as_array().unwrap();
    assert!(runs.len() >= 30);
    let mut failures = Vec::new();
    for case in runs {
        let name = case["name"].as_str().unwrap();
        let which = case["program"].as_str().unwrap();
        let file = program(which);
        let config: Vec<(String, String)> = case
            .get("config")
            .and_then(Value::as_array)
            .map(|a| a.iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect())
            .unwrap_or_default();
        if which == "batch" {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "@echo off\r\n").unwrap();
        } else if which != "missing" {
            let config: Vec<(&str, &str)> = config.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            node_probe::install(probe, &file, &config);
        }
        let parent = node_probe::parent_env();
        let env: Option<Vec<(String, String)>> = case.get("env").and_then(Value::as_array).map(|a| {
            let pairs: Vec<(String, String)> = a.iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
            if name.contains("one more") {
                parent.iter().cloned().chain(pairs).collect()
            } else {
                pairs
            }
        });
        let cwd = case.get("cwd").and_then(Value::as_str).map(|c| scratch.join(c).to_string_lossy().into_owned());
        let flag = |k: &str| case.get(k).and_then(Value::as_bool).unwrap_or(false);
        let shell = flag("shell");
        let file_text = file.to_string_lossy().into_owned();
        let target = if shell { format!("\"{file_text}\"") } else { file_text.clone() };
        let args = strings(&case["args"]);
        let detached = flag("detached");
        let result: Value = if case["how"] == "execFile" {
            let controller = AbortController::new();
            let options = ExecFileOptions {
                env,
                cwd,
                timeout_ms: case.get("timeout").and_then(Value::as_u64).unwrap_or(0),
                max_buffer: case.get("maxBuffer").and_then(Value::as_u64).map_or(1024 * 1024, |n| n as usize),
                kill_signal: case.get("killSignal").and_then(Value::as_str).unwrap_or("SIGTERM").to_owned(),
                windows_hide: flag("windowsHide"),
                windows_verbatim_arguments: flag("windowsVerbatimArguments"),
                shell: shell.then_some(NodeShell::Default),
                encoding: if case.get("encoding").and_then(Value::as_str) == Some("buffer") { ExecEncoding::Buffer } else { ExecEncoding::Utf8 },
                signal: flag("abort").then(|| controller.signal()),
            };
            if flag("abort") {
                let (file, controller) = (file.clone(), controller.clone());
                tokio::spawn(async move {
                    node_probe::wait_seen(&file).await;
                    controller.abort();
                });
            }
            match exec_file_node(&target, &args, &options).await {
                Ok(r) => json!({
                    "error": r.error.as_ref().map(error_object),
                    "stdout": data(&r.stdout),
                    "stderr": data(&r.stderr),
                    "exitCode": r.exit_code,
                    "signalCode": r.signal_code,
                    "pid": r.pid.is_some(),
                }),
                Err(t) => json!({ "thrown": { "name": "Error", "message": t.message, "code": t.code, "errno": t.errno, "syscall": t.syscall } }),
            }
        } else {
            let options = NodeSpawnOptions {
                env,
                cwd,
                stdio: case.get("stdio").map(stdio_of).unwrap_or([NodeStdio::Pipe; 3]),
                detached,
                windows_hide: flag("windowsHide"),
                windows_verbatim_arguments: flag("windowsVerbatimArguments"),
            };
            match node_spawn::spawn(&target, &args, &options) {
                Err(err) => {
                    let code = ppo_common::node_error::code_of(&err);
                    if node_spawn::spawn_error_is_emitted(code) {
                        json!({ "error": {
                            "name": "Error",
                            "message": format!("spawn {target} {code}"),
                            "code": code,
                            "errno": node_spawn::uv_errno(code),
                            "syscall": format!("spawn {target}"),
                            "path": target,
                            "spawnargs": args,
                        } })
                    } else {
                        json!({ "thrown": { "name": "Error", "message": format!("spawn {code}"), "code": code, "errno": node_spawn::uv_errno(code), "syscall": "spawn" } })
                    }
                }
                Ok(mut child) => {
                    if detached {
                        node_probe::wait_seen(&file).await;
                        json!({ "detached": true })
                    } else {
                        let stdout = tokio::spawn(read_all(child.stdout.take()));
                        let stderr = tokio::spawn(read_all(child.stderr.take()));
                        if let Some(signal) = case.get("kill").and_then(Value::as_str) {
                            let killer = child.killer();
                            node_probe::wait_seen(&file).await;
                            killer.kill_with(signal);
                        }
                        let exit = child.wait_exit().await.unwrap();
                        json!({ "code": exit.code, "signal": exit.signal, "stdout": stdout.await.unwrap(), "stderr": stderr.await.unwrap() })
                    }
                }
            }
        };
        if detached {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        let seen = if which == "missing" || which == "batch" { Value::Null } else { node_probe::take_seen(&file) };
        // A name the case's own block gives is compared with its value whatever the parent has: the
        // recording's parent had SystemRoot=C:\WINDOWS, unlike the case's C:\Windows, while a
        // GitHub runner's has C:\Windows, which alone would show the name without its value.
        let compared_parent: Vec<(String, String)> = match case.get("env").and_then(Value::as_array) {
            Some(given) if !name.contains("one more") => {
                let given: Vec<String> = given.iter().map(|e| e[0].as_str().unwrap().to_uppercase()).collect();
                parent.iter().filter(|(k, _)| !given.contains(&k.to_uppercase())).cloned().collect()
            }
            _ => parent.clone(),
        };
        let ours = json!({ "result": mask(&result, &masks), "seen": node_probe::normalize(&seen, &compared_parent, &masks, detached || shell) });
        let theirs = json!({ "result": case["result"], "seen": case["seen"] });
        if let Some(difference) = ppo_common::testing::json_difference(&ours, &theirs) {
            failures.push(format!("{name}: {difference}\n  ours   {ours}\n  theirs {theirs}"));
        }
    }
    // The launcher's own process: what it adds to its environment, and a child given it.
    let launcher = &g["electron"];
    let added: Vec<Value> = node_spawn::child_env_additions().into_iter().map(|(k, v)| json!([k, v])).collect();
    if let Some(difference) = ppo_common::testing::json_difference(&json!(added), &launcher["electronAdded"]) {
        failures.push(format!("the launcher's additions to its environment: {difference}"));
    }
    // (The folder and argument are named as in the recording, whose command line has them.)
    let file = scratch.join("electron-main").join("probe.exe");
    node_probe::install(probe, &file, &[]);
    let parent = node_probe::parent_env();
    let options = NodeSpawnOptions { windows_hide: true, ..Default::default() };
    let mut child = node_spawn::spawn(&file.to_string_lossy(), &["from electron".to_owned()], &options).unwrap();
    let (stdout, stderr) = (tokio::spawn(read_all(child.stdout.take())), tokio::spawn(read_all(child.stderr.take())));
    let exit = child.wait_exit().await.unwrap();
    let _ = (stdout.await, stderr.await);
    let seen = node_probe::normalize(&node_probe::take_seen(&file), &parent, &masks, false);
    if let Some(difference) = ppo_common::testing::json_difference(&json!({ "code": exit.code, "seen": seen }), &json!({ "code": launcher["code"], "seen": launcher["seen"] })) {
        failures.push(format!("in the launcher's own process: {difference}"));
    }
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), runs.len(), failures.join("\n"));
}
