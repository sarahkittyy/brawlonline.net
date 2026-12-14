//! small_files.json (made by small_files.golden.ts from download.ts, execute_command.ts and
//! fetch_latest_version.ts): the same downloads from the same raw local server must send the same
//! requests and give the same progress, files, log lines and errors; the same commands the same
//! output or error; fetchLatestVersion the same answer and log line.

use crate::golden;
use crate::support::{join, TempDir};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::download::download_latest_dolphin;
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::execute_command::execute_command;
use ppo_dolphin_install::fetch_latest_version::fetch_latest_version;
use ppo_dolphin_install::InstallError;
use serde_json::{json, Map, Value};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn bytes(n: usize, seed: u32) -> Vec<u8> {
    let mut s = seed;
    (0..n)
        .map(|_| {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            (s >> 24) as u8
        })
        .collect()
}

struct Answer {
    head: &'static str,
    pieces: Vec<Vec<u8>>,
    cut: bool,
}

fn answer(path: &str) -> Answer {
    let body = bytes(7000, 1);
    let cat = |parts: &[&[u8]]| parts.concat();
    let a = |head, pieces| Answer { head, pieces, cut: false };
    match path {
        "/ok/Dolphin.zip" => a(
            "HTTP/1.1 200 OK\r\nContent-Length: 7000\r\nConnection: close\r\n\r\n",
            vec![body[..1000].to_vec(), body[1000..5000].to_vec(), body[5000..].to_vec()],
        ),
        "/chunked/Dolphin.zip" => a(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            vec![cat(&[b"3e8\r\n", &body[..1000], b"\r\n"]), cat(&[b"7d0\r\n", &body[1000..3000], b"\r\n0\r\n\r\n"])],
        ),
        "/closed/Dolphin.zip" => a("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n", vec![body[..1000].to_vec(), body[1000..2500].to_vec()]),
        "/files/Dolphin%20Build%C3%A9.zip" => a("HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n", vec![body[..10].to_vec()]),
        "/broken.zip" => a("HTTP/1.1 500 Broken Thing\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", vec![]),
        "/cut.zip" => Answer {
            head: "HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n",
            pieces: vec![body[..1000].to_vec()],
            cut: true,
        },
        "/empty.zip" => a("HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", vec![]),
        _ => a("HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\nConnection: close\r\n\r\n", vec![b"nope".to_vec()]),
    }
}

/// The script's server, on the first free port from 18765 (as the script's).
fn serve(requests: Arc<Mutex<Vec<Vec<String>>>>) -> u16 {
    let listener = (18765u16..).find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok()).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let requests = requests.clone();
            std::thread::spawn(move || {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                let end = loop {
                    let Ok(n) = stream.read(&mut buf) else { return };
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                    if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        break end;
                    }
                };
                let lines: Vec<String> = got[..end].split(|b| *b == b'\n').map(|l| String::from_utf8_lossy(l).trim_end_matches('\r').to_owned()).collect();
                let target = lines[0].split(' ').nth(1).unwrap_or("").to_owned();
                requests.lock().unwrap().push(lines);
                let answer = answer(target.split('?').next().unwrap());
                let _ = stream.write_all(answer.head.as_bytes());
                for piece in &answer.pieces {
                    std::thread::sleep(Duration::from_millis(150));
                    let _ = stream.write_all(piece);
                }
                std::thread::sleep(Duration::from_millis(150));
                if !answer.cut {
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
    });
    port
}

fn class(err: &InstallError) -> &'static str {
    match err.kind {
        ErrorKind::Type => "TypeError",
        _ => "Error",
    }
}

#[tokio::test]
async fn small_files_match_the_typescript() {
    let _globals = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let expected = golden("small_files.json");
    let want = expected["steps"].as_array().unwrap();
    let root = TempDir::new("small-files-");
    let requests: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let port = serve(requests.clone());
    let masked = |text: &str| text.replace(&root.str(), "<root>").replace(&port.to_string(), "<port>");
    let base = format!("http://127.0.0.1:{port}");
    let captured = ppo_core::log::capture();
    let log_lines = |captured: &ppo_core::log::Captured| -> Vec<String> {
        captured.take().into_iter().map(|l| masked(&format!("{} [{}] {}", l.level.name(), l.scope, l.text))).collect()
    };

    let mut steps: Vec<Value> = Vec::new();
    let dest = root.join(&["downloads", "Ünï côdé"]);
    std::fs::create_dir_all(&dest).unwrap();
    std::fs::write(join(&[&dest, "Dolphin.zip"]), "an older file, written over").unwrap();
    let downloads = [
        ("whole, with a length", format!("{base}/ok/Dolphin.zip")),
        ("chunked, no length", format!("{base}/chunked/Dolphin.zip?x=1#frag")),
        ("no length, ends at the close", format!("{base}/closed/Dolphin.zip")),
        ("escaped name", format!("{base}/files/Dolphin%20Build%C3%A9.zip")),
        ("not found", format!("{base}/missing.zip")),
        ("server error", format!("{base}/broken.zip")),
        ("cut short", format!("{base}/cut.zip")),
        ("empty", format!("{base}/empty.zip")),
        ("not a URL", "not a url".to_owned()),
        ("nothing listening", "http://127.0.0.1:9/x.zip".to_owned()),
    ];
    for (name, url) in downloads {
        captured.take();
        requests.lock().unwrap().clear();
        let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
        let p = progress.clone();
        // `total` as JSON.stringify writes a JavaScript number (NaN as null).
        let mut on_progress = move |c: u64, t: f64| {
            let t = if t.is_finite() && t.fract() == 0.0 && t.abs() < 9e15 { json!(t as i64) } else { json!(t) };
            p.lock().unwrap().push(json!([c, t]))
        };
        let mut s = Map::new();
        s.insert("name".into(), json!(name));
        s.insert("url".into(), json!(masked(&url)));
        match download_latest_dolphin(&url, &dest, Some(&mut on_progress)).await {
            Ok(file) => {
                s.insert("result".into(), json!(masked(&file)));
            }
            Err(err) => {
                s.insert("error".into(), json!({ "class": class(&err), "message": masked(&err.message), "code": err.code }));
            }
        }
        s.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
        s.insert("logs".into(), json!(log_lines(&captured)));
        let reqs: Vec<Vec<String>> = requests.lock().unwrap().iter().map(|r| r.iter().map(|l| masked(l)).collect()).collect();
        s.insert("requests".into(), json!(reqs));
        let mut names: Vec<String> = std::fs::read_dir(&dest).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        let files: Vec<Value> = names
            .iter()
            .map(|n| {
                let data = std::fs::read(join(&[&dest, n])).unwrap();
                json!({ "name": n, "size": data.len(), "sha256": ppo_dolphin_install::sd_card::sha256(&data) })
            })
            .collect();
        s.insert("files".into(), json!(files));
        steps.push(Value::Object(s));
    }

    // SAFETY: no other thread of this test binary reads the environment while it changes (the lock).
    unsafe { std::env::set_var("PPO_OTHER", "the launcher's") };
    for w in &want[steps.len()..] {
        if w.get("command").is_none() {
            break;
        }
        let command = w["command"].as_str().unwrap().replace("<root>", &root.str());
        let args: Vec<String> = w["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap().to_owned()).collect();
        let env: Option<Vec<(String, String)>> =
            w["env"].as_object().map(|env| env.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect());
        let mut s = Map::new();
        s.insert("name".into(), w["name"].clone());
        s.insert("command".into(), json!(masked(&command)));
        s.insert("args".into(), json!(args));
        s.insert("env".into(), w["env"].clone());
        match execute_command(&command, &args, env.as_deref()).await {
            Ok(out) => {
                let length = out.encode_utf16().count();
                let value = if length > 200 { json!({ "length": length, "sha256": ppo_dolphin_install::sd_card::sha256(out.as_bytes()) }) } else { json!(out) };
                s.insert("result".into(), value);
            }
            Err(err) => {
                s.insert("error".into(), json!({ "class": class(&err), "message": masked(&err.message), "code": err.code }));
            }
        }
        steps.push(Value::Object(s));
    }

    for (type_name, launch) in [("netplay", DolphinLaunchType::Netplay), ("playback", DolphinLaunchType::Playback)] {
        for beta in [Some(false), Some(true), None] {
            captured.take();
            let result = fetch_latest_version(launch, beta.unwrap_or(false)).await;
            assert!(result.is_none());
            let name = format!("fetchLatestVersion {type_name} {}", beta.map_or("null".to_owned(), |b| b.to_string()));
            steps.push(json!({ "name": name, "type": type_name, "beta": beta, "result": null, "logs": log_lines(&captured) }));
        }
    }

    // Each request's lines are compared exactly: the request line and every header's name, case, value and
    // place, as Node's fetch wrote them.
    for (i, w) in want.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
        ppo_common::assert_json_eq!(steps.get(i), Some(w), "step {}", w["name"]);
    }
    assert_eq!(steps.len(), want.len());
}
