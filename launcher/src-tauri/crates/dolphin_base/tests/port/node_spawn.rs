//! node_spawn.rs against Node's own spawn (tests/golden/spawn.golden.ts): the probe program started
//! the same ways sees the same command line, environment block, working folder, start-up
//! information and standard handles, and the launcher gets the same output and exit.

use crate::support::{assert_json, golden, TempDir};
use ppo_dolphin_base::node_spawn::{spawn, NodeSpawnOptions, NodeStdio};
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

const REQUIRED: [&str; 11] =
    ["HOMEDRIVE", "HOMEPATH", "LOGONSERVER", "PATH", "SYSTEMDRIVE", "SYSTEMROOT", "TEMP", "USERDOMAIN", "USERNAME", "USERPROFILE", "WINDIR"];

fn mask(v: &Value, dir: &str, own: &str) -> Value {
    match v {
        Value::String(s) => {
            let s = s.replace(dir, "<dir>").replace(own, "<own>");
            let re = regex_lite(&s);
            Value::String(re)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| mask(x, dir, own)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), mask(x, dir, own))).collect()),
        other => other.clone(),
    }
}

/// `\uv\<16 hex>-<digits>` as `\uv\<id>`.
fn regex_lite(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(at) = rest.find("\\uv\\") {
        out.push_str(&rest[..at + 4]);
        rest = &rest[at + 4..];
        let hex = rest.chars().take(16).filter(|c| c.is_ascii_digit() || ('A'..='F').contains(c)).count();
        if hex == 16 && rest[16..].starts_with('-') {
            let digits = rest[17..].chars().take_while(char::is_ascii_digit).count();
            if digits > 0 {
                out.push_str("<id>");
                rest = &rest[17 + digits..];
            }
        }
    }
    out.push_str(rest);
    out
}

async fn read_all(pipe: Option<ppo_dolphin_base::node_spawn::NodeChildOutput>) -> String {
    let Some(mut pipe) = pipe else { return String::new() };
    let mut bytes = Vec::new();
    let _ = pipe.read_to_end(&mut bytes).await;
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(windows)]
#[tokio::test]
async fn golden_spawns_as_node() {
    let g = golden("spawn");
    let tmp = TempDir::new("spawn-");
    let dir = tmp.str().replace('/', "\\");
    let probe = env!("CARGO_BIN_EXE_ppo-spawn-probe");
    let program = |name: &str| match name {
        "plain" => tmp.join(&["plain", "ppo-spawn-probe.exe"]),
        "spaced" => tmp.join(&["with space", "pröbe 漢字.exe"]),
        "noext" => tmp.join(&["plain", "ppo-spawn-probe"]),
        _ => tmp.join(&["plain", "nothing here.exe"]),
    };
    for name in ["plain", "spaced"] {
        let file = program(name);
        std::fs::create_dir_all(std::path::Path::new(&file).parent().unwrap()).unwrap();
        std::fs::copy(probe, &file).unwrap();
    }
    let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let runs = g["runs"].as_array().unwrap();
    assert!(runs.len() >= 17);
    for (i, case) in runs.iter().enumerate() {
        let name = case["name"].as_str().unwrap();
        let out = tmp.join(&[&format!("out-{i}.json")]);
        let _ = std::fs::remove_file(&out);
        let file = program(case["program"].as_str().unwrap());
        let args: Vec<String> = case["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_owned()).collect();
        let mut options = NodeSpawnOptions::default();
        match case.get("env").and_then(Value::as_array) {
            Some(env) => {
                let mut pairs: Vec<(String, String)> =
                    env.iter().map(|e| (e[0].as_str().unwrap().to_owned(), e[1].as_str().unwrap().to_owned())).collect();
                pairs.push(("PPO_PROBE_OUT".into(), out.clone()));
                options.env = Some(pairs);
            }
            None => std::env::set_var("PPO_PROBE_OUT", &out),
        }
        if let Some(cwd) = case.get("cwd").and_then(Value::as_str) {
            options.cwd = Some(tmp.join(&[cwd]));
        }
        if case.get("stdio").and_then(Value::as_str) == Some("ignore") {
            options.stdio = [NodeStdio::Ignore; 3];
        }
        options.detached = case.get("detached").and_then(Value::as_bool).unwrap_or(false);
        options.windows_hide = case.get("windowsHide").and_then(Value::as_bool).unwrap_or(false);
        options.windows_verbatim_arguments = case.get("windowsVerbatimArguments").and_then(Value::as_bool).unwrap_or(false);
        let kill = case.get("kill").and_then(Value::as_bool).unwrap_or(false);
        let result = match spawn(&file, &args, &options) {
            Err(err) => json!({ "error": ppo_common::node_error::code_of(&err) }),
            Ok(mut child) => {
                let stdout = tokio::spawn(read_all(child.stdout.take()));
                let stderr = tokio::spawn(read_all(child.stderr.take()));
                if kill {
                    let killer = child.killer();
                    for _ in 0..2400 {
                        if std::path::Path::new(&out).exists() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                    }
                    killer.kill();
                }
                let status = child.wait().await.unwrap();
                let (stdout, stderr) = (stdout.await.unwrap(), stderr.await.unwrap());
                if kill {
                    json!({ "code": null, "signal": "SIGTERM", "stdout": stdout, "stderr": stderr })
                } else {
                    json!({ "code": status.code().map(|c| c as u32 as i64), "signal": null, "stdout": stdout, "stderr": stderr })
                }
            }
        };
        std::env::remove_var("PPO_PROBE_OUT");
        let mut seen = match std::fs::read_to_string(&out) {
            Ok(text) => serde_json::from_str::<Value>(&text).unwrap(),
            Err(_) => Value::Null,
        };
        if case.get("env").and_then(Value::as_array).is_none() && !seen.is_null() {
            let env: Vec<Value> = seen["env"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| {
                    let up = e[0].as_str().unwrap().to_uppercase();
                    up.starts_with("PPO_PROBE") || REQUIRED.contains(&up.as_str())
                })
                .map(|e| {
                    let mut e = e.as_array().unwrap().clone();
                    e[0] = json!(e[0].as_str().unwrap().to_uppercase());
                    Value::Array(e)
                })
                .collect();
            seen["env"] = Value::Array(env);
        }
        let seen = mask(&seen, &dir, &own);
        assert_json(&result, &case["result"], format!("{name}: result"));
        assert_json(&seen, &case["seen"], format!("{name}: what the program saw"));
    }
}
