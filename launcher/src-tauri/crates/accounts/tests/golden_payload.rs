//! tests/golden/payload.json (made by golden/payload.golden.ts from setup.ts): the 50 accounts
//! endpoints given whole payloads of every odd shape, no player signed in (Windows, not packaged,
//! no sessions file) and an accounts server on this computer that answers every request 503 with no
//! body: the same answer as the bridge sends it or the rejection's text, the same request lines, the
//! same log lines.
//!
//! (A test binary of its own: it captures the log.)
#![cfg(windows)]

use ppo_common::js_payload::without_zone_names;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Numbers as doubles (the golden's 5 and the port's 5.0 are one value).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

/// Reads each request's head, keeps its first line and answers 503 with no body.
async fn serve(requests: Arc<Mutex<Vec<String>>>) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let requests = requests.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let Ok(n) = socket.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    head.extend_from_slice(&buf[..n]);
                    if let Some(end) = head.windows(2).position(|w| w == b"\r\n") {
                        requests.lock().unwrap().push(String::from_utf8_lossy(&head[..end]).into_owned());
                        let _ = socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        let _ = socket.shutdown().await;
                        return;
                    }
                }
            });
        }
    });
    port
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    // The endpoints reach the script's server over TCP (setup.ts' client takes the process's fetch, with no socketPath): run again only when connections of this computer to itself did not get through.
    ppo_common::testing::loopback::again_when_held_up("the_endpoints_take_any_payload_as_the_original_did", the_endpoints_take_any_payload_as_the_original_did_once).await;
}

async fn the_endpoints_take_any_payload_as_the_original_did_once() {
    let g: Value = serde_json::from_str(include_str!("golden/payload.json")).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    let captured = ppo_core::log::capture();
    let requests: Arc<Mutex<Vec<String>>> = Arc::default();
    let port = serve(requests.clone()).await;
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("ppo-accounts-payload").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&root);
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _gone = Gone(root.clone());
    let mut app = ppo_core::AppInfo::for_tests(&root);
    let user_data = app.paths.user_data.clone();
    std::fs::create_dir_all(&user_data).unwrap();
    app.platform = ppo_core::Platform::Windows;
    app.packaged = false;
    let url = format!("http://127.0.0.1:{port}");
    let env = move |key: &str| (key == "PPO_ACCOUNTS_URL").then(|| url.clone());
    let user_data_text = user_data.to_string_lossy().into_owned();
    let mask = move |text: &str| {
        text.replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>")
            .replace(&user_data_text.replace('\\', "\\\\"), "<userData>")
            .replace(&user_data_text, "<userData>")
    };
    let mut registry = ppo_ipc::Registry::new();
    let _accounts = ppo_accounts::setup(
        &mut registry,
        ppo_ipc::Events::new(ppo_ipc::RecordedEvents::new()),
        ppo_accounts::AccountsSetup { app, env: Arc::new(env), test_mode_active: false },
    );
    captured.take();

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        requests.lock().unwrap().clear();
        let mut got = match registry.invoke(channel, step["payload"].clone()).expect("a handler").await {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        got["requests"] = json!(std::mem::take(&mut *requests.lock().unwrap()));
        got["log"] = json!(captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect::<Vec<_>>());
        let mut want = json!({});
        for key in ["result", "error", "requests", "log"] {
            if let Some(v) = step.get(key) {
                want[key] = v.clone();
            }
        }
        let got = without_zone_names(&mask(&norm(got).to_string()));
        let want = without_zone_names(&norm(want).to_string());
        if got != want {
            wrong.push(format!("step {i} {channel} {}:\n   got: {got}\n  want: {want}", step["name"]));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {}\n{}",
        wrong.len(),
        steps.len(),
        wrong.iter().filter_map(|w| w.lines().next()).collect::<Vec<_>>().join(" | "),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
