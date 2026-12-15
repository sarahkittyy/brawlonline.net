//! endpoints.json (made by endpoints.golden.ts from setup.ts itself, with Electron stood in for):
//! `ppo_accounts::setup` set up as each group sets it up (environment, platform, test mode,
//! sessions.json), and its channels called with the page's payloads, sends the same requests,
//! answers the same, logs the same lines and leaves the same sessions file.

use ppo_common::testing::same_json;
use ppo_accounts::config::service_urls_value;
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/endpoints.json")).unwrap()
}

#[derive(Default)]
struct Script {
    answers: VecDeque<Value>,
    requests: Vec<Value>,
}

fn header<'a>(head: &'a [&'a str], name: &str) -> Option<&'a str> {
    head.iter().skip(1).find_map(|h| {
        let (key, value) = h.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The script's answer bytes.
fn bytes_of(answer: &Value) -> Vec<u8> {
    let status = answer["status"].as_u64().unwrap();
    let reason = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        _ => "Status",
    };
    let body = answer.get("body").and_then(Value::as_str);
    let mut lines = vec![format!("HTTP/1.1 {status} {reason}")];
    if body.is_some() {
        lines.push("content-type: application/json".to_owned());
    }
    for h in answer.get("headers").and_then(Value::as_array).into_iter().flatten() {
        lines.push(h.as_str().unwrap().to_owned());
    }
    if status != 204 {
        lines.push(format!("content-length: {}", body.unwrap_or("").len()));
    }
    [format!("{}\r\n\r\n", lines.join("\r\n")).into_bytes(), body.unwrap_or("").as_bytes().to_vec()].concat()
}

/// The script's server: each request gets the step's next answer, a 404 when there is none.
async fn serve(script: Arc<Mutex<Script>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let version = ppo_common::constants::app_version();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let script = script.clone();
            tokio::spawn(async move {
                let mut buf: Vec<u8> = Vec::new();
                loop {
                    let (end, length) = loop {
                        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..end]).into_owned();
                            let lines: Vec<&str> = head.split("\r\n").collect();
                            let length = header(&lines, "content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                            if buf.len() >= end + 4 + length {
                                break (end, length);
                            }
                        }
                        let mut chunk = [0u8; 16384];
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let head: String = buf[..end].iter().map(|&b| b as char).collect();
                    let body = String::from_utf8_lossy(&buf[end + 4..end + 4 + length]).into_owned();
                    buf.drain(..end + 4 + length);
                    let lines: Vec<&str> = head.split("\r\n").collect();
                    let mut request = Map::new();
                    request.insert("line".into(), lines[0].into());
                    if let Some(authorization) = header(&lines, "authorization") {
                        request.insert("authorization".into(), authorization.into());
                    }
                    if let Some(content_type) = header(&lines, "content-type") {
                        request.insert("contentType".into(), content_type.into());
                    }
                    if length > 0 {
                        request.insert("body".into(), body.into());
                    }
                    if let Some(agent) = header(&lines, "user-agent") {
                        request.insert("userAgent".into(), agent.replace(version, "<version>").into());
                    }
                    let answer = {
                        let mut script = script.lock().unwrap();
                        script.requests.push(Value::Object(request));
                        script.answers.pop_front().unwrap_or_else(|| {
                            json!({ "status": 404, "body": r#"{"error":{"code":"not_found","message":"Not found"}}"#, "headers": [] })
                        })
                    };
                    if socket.write_all(&bytes_of(&answer)).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn read(path: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

#[tokio::test]
async fn every_channel_answers_as_setup_ts() {
    // The endpoints reach the script's server over TCP (setup.ts' client takes the process's fetch, with no socketPath): run again only when connections of this computer to itself did not get through.
    ppo_common::testing::loopback::again_when_held_up("every_channel_answers_as_setup_ts", every_channel_answers_as_setup_ts_once).await;
}

async fn every_channel_answers_as_setup_ts_once() {
    let golden = golden();
    let captured = ppo_core::log::capture();
    let script = Arc::new(Mutex::new(Script::default()));
    let port = serve(script.clone()).await;
    let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-accounts-endpoints").join(std::process::id().to_string());
    let mut differ: Vec<String> = Vec::new();
    let mut steps = 0;
    let mut channels = std::collections::BTreeSet::new();

    for (i, group) in golden["groups"].as_array().unwrap().iter().enumerate() {
        let name = group["name"].as_str().unwrap();
        let root = base.join(i.to_string());
        let _ = std::fs::remove_dir_all(&root);
        let mut app = ppo_core::AppInfo::for_tests(&root);
        let user_data = app.paths.user_data.clone();
        std::fs::create_dir_all(&user_data).unwrap();
        let sessions_path = user_data.join("sessions.json");
        if let Some(text) = group.get("sessions").and_then(Value::as_str) {
            std::fs::write(&sessions_path, text).unwrap();
        }
        app.platform = match group["platform"].as_str().unwrap() {
            "darwin" => ppo_core::Platform::Mac,
            "win32" => ppo_core::Platform::Windows,
            _ => ppo_core::Platform::Linux,
        };
        app.packaged = group["isPackaged"].as_bool().unwrap();
        let env: Map<String, Value> = group["env"].as_object().unwrap().clone();
        let env = move |key: &str| env.get(key).and_then(Value::as_str).map(|v| v.replace("<port>", &port.to_string()));
        let user_data_text = user_data.to_string_lossy().into_owned();
        let mask = move |text: &str| {
            text.replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>")
                .replace(&user_data_text, "<userData>")
                .replace(&user_data_text.replace('\\', "\\\\"), "<userData>")
        };
        let log_lines = |captured: &ppo_core::log::Captured| -> Vec<Value> {
            captured.take().iter().map(|l| Value::String(mask(&format!("{} ({}): {}", l.level.name(), l.scope, l.text)))).collect()
        };

        captured.take();
        let mut registry = ppo_ipc::Registry::new();
        let deps = ppo_accounts::AccountsSetup {
            app,
            env: Arc::new(env),
            test_mode_active: group["testModeActive"].as_bool().unwrap(),
        };
        let accounts = ppo_accounts::setup(&mut registry, ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new()), deps);
        let setup_log = Value::Array(log_lines(&captured));
        if !same_json(&setup_log, &group["setupLog"]) {
            differ.push(format!("{name}: setup log\n  want {}\n  got  {setup_log}", group["setupLog"]));
        }
        let returned = mask(&service_urls_value(&accounts.service_urls).to_string());
        if returned != group["returned"]["serviceUrls"].as_str().unwrap() {
            differ.push(format!("{name}: serviceUrls returned\n  want {}\n  got  {returned}", group["returned"]["serviceUrls"]));
        }

        for step in group["steps"].as_array().unwrap() {
            steps += 1;
            let what = format!("{name} / {}", step["name"].as_str().unwrap());
            let channel = step["channel"].as_str().unwrap();
            channels.insert(channel.to_owned());
            {
                let mut script = script.lock().unwrap();
                script.answers = step.get("answers").and_then(Value::as_array).cloned().unwrap_or_default().into();
                script.requests.clear();
            }
            let before = read(&sessions_path);
            let answer = registry.invoke(channel, step["payload"].clone()).expect("the channel is registered").await;
            let after = read(&sessions_path);
            let (requests, left) = {
                let mut script = script.lock().unwrap();
                (std::mem::take(&mut script.requests), script.answers.len())
            };
            if left > 0 {
                differ.push(format!("{what}: {left} answers not asked for"));
            }
            match (answer, step.get("result")) {
                (Ok(got), Some(want)) => {
                    let got: Value = serde_json::from_str(&mask(&got.to_string())).unwrap();
                    if got.to_string() != want.to_string() {
                        differ.push(format!("{what}: answer\n  want {want}\n  got  {got}"));
                    }
                }
                (got, want) => differ.push(format!("{what}: answer\n  want {want:?} / threw {:?}\n  got  {got:?}", step.get("threw"))),
            }
            let requests: Vec<Value> = requests.iter().map(|r| serde_json::from_str(&mask(&r.to_string())).unwrap()).collect();
            if !same_json(&Value::Array(requests.clone()), &step["requests"]) {
                differ.push(format!("{what}: requests\n  want {}\n  got  {}", step["requests"], Value::Array(requests)));
            }
            let log = Value::Array(log_lines(&captured));
            if !same_json(&log, &step["log"]) {
                differ.push(format!("{what}: log\n  want {}\n  got  {log}", step["log"]));
            }
            let changed = if after != before { after } else { None };
            let want_after = step.get("sessionsAfter").and_then(Value::as_str).map(str::to_owned);
            if changed != want_after {
                differ.push(format!("{what}: sessions file\n  want {want_after:?}\n  got  {changed:?}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert_eq!(channels.len(), 50, "every channel of ipc.ts is called");
    if !differ.is_empty() {
        let shown: Vec<&str> = differ.iter().take(15).map(String::as_str).collect();
        panic!("{} differences in {steps} steps:\n{}", differ.len(), shown.join("\n"));
    }
}
