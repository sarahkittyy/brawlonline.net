//! tests/golden/discord_payload.json, recorded reference data: Discord's two endpoints given 334
//! payloads of every odd shape (every whole payload, every kind of `activity`, every field of an
//! activity given every kind, the party's numbers, the buttons, mixed parties, texts cut and trimmed), each step with a setup of its own
//! whose client reaches a stand-in Discord app in memory. The same answer (and the bridge's hash of
//! the payload after it), the same SET_ACTIVITY frames byte for byte, the same error thrown in the
//! timer that sends (written on the log as `Unhandled <error>`), the same log lines.
//!
//! (A test binary of its own: it captures the log.)

use ppo_common::js_payload;
use ppo_ipc::Registry;
use ppo_social::discord::discord_rpc::{decode_frames, encode_frame, Connect, DiscordRpcOptions, Socket};
use ppo_social::discord::setup::{setup, DiscordSetup};
use ppo_social::js::json_stringify;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Bodies = Arc<Mutex<Vec<String>>>;

/// The stand-in's end: READY for the handshake, the text of every other frame kept.
async fn discord_end(mut sock: tokio::io::DuplexStream, bodies: Bodies) {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match sock.read(&mut chunk).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        let (frames, used) = decode_frames(&buf).unwrap();
        buf.drain(..used);
        for f in frames {
            if f.op == 0 {
                let ready = encode_frame(1, &json!({ "cmd": "DISPATCH", "evt": "READY", "data": { "v": 1 } }));
                if sock.write_all(&ready).await.is_err() {
                    return;
                }
            } else {
                bodies.lock().unwrap().push(json_stringify(&f.data));
            }
        }
    }
}

fn deps(bodies: Bodies) -> DiscordSetup {
    let connect: Connect = Arc::new(move |_path| {
        let bodies = bodies.clone();
        Box::pin(async move {
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            tokio::spawn(discord_end(theirs, bodies));
            Ok(Box::new(ours) as Box<dyn Socket>)
        })
    });
    DiscordSetup {
        is_netplay_running: Arc::new(|| false),
        running_plus_family: Arc::new(|| None),
        running_other_game: Arc::new(|| None),
        netplay_online_dir: Arc::new(|| Ok(PathBuf::from("online"))),
        is_playback_open: Arc::new(|| false),
        playback_status: Arc::new(|| Box::pin(async { Ok(None) })),
        read_game_status: Arc::new(|_| Box::pin(async { None })),
        read_replay_header: Arc::new(|_| Box::pin(async { Err("none".to_string()) })),
        rpc: Some(DiscordRpcOptions {
            connect: Some(connect),
            paths: Some(Arc::new(|| vec!["stand-in".to_string()])),
            pid: Some(42),
            now: Some(Arc::new(|| 1_000_000.0)),
        }),
    }
}

/// The recording names the variables of a thrown TypeError `s` and `a`; the launcher writes `n`, as
/// players' logs have always had it.
fn as_bundled(text: &str) -> String {
    text.replace("s.trim is not a function", "n.trim is not a function").replace("(a.buttons ?? []).map", "(n.buttons ?? []).map")
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn odd_payloads_reach_discord_as_recorded() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/discord_payload.json")).unwrap();
    let golden: Value = serde_json::from_str(&text).unwrap();
    let steps = golden["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 334);
    let captured = ppo_core::log::capture();
    for step in steps {
        let name = format!("{} {}", step["channel"].as_str().unwrap(), step["name"].as_str().unwrap());
        let bodies: Bodies = Arc::default();
        let mut registry = Registry::new();
        let rpc = setup(&mut registry, deps(bodies.clone()));
        captured.take();
        let channel = step["channel"].as_str().unwrap();
        let answer = registry.invoke(channel, step["payload"].clone()).unwrap().await;
        let want_frames: Vec<String> = step["frames"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_string()).collect();
        let want_uncaught: Vec<String> = step["uncaught"].as_array().unwrap().iter().map(|u| as_bundled(u.as_str().unwrap())).collect();
        // The send is a timer after the stand-in's READY: wait for it (or, with none to come, a while).
        let started = std::time::Instant::now();
        let mut lines = Vec::new();
        loop {
            lines.extend(captured.take());
            let uncaught = lines.iter().filter(|l| l.scope.is_empty()).count();
            let done = bodies.lock().unwrap().len() >= want_frames.len() && uncaught >= want_uncaught.len();
            let quiet = want_frames.is_empty() && want_uncaught.is_empty();
            if (done && !quiet) || started.elapsed() > Duration::from_secs(if quiet { 0 } else { 60 }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(if want_frames.is_empty() && want_uncaught.is_empty() { 40 } else { 10 })).await;
        lines.extend(captured.take());
        rpc.close();

        let payload = js_payload::of(&step["payload"]);
        let got = match answer {
            Err(err) => json!({ "error": err.js_string() }),
            Ok(result) => match js_payload::json_failure(&payload) {
                Some(err) => json!({ "error": err.js_string() }),
                None => json!({ "result": result }),
            },
        };
        let want = match step.get("error") {
            Some(error) => json!({ "error": error }),
            None => json!({ "result": step["result"] }),
        };
        ppo_common::assert_json_eq!(got, want, "{name}");
        assert_eq!(*bodies.lock().unwrap(), want_frames, "{name}");
        let uncaught: Vec<String> =
            lines.iter().filter(|l| l.scope.is_empty()).map(|l| l.text.strip_prefix("Unhandled ").unwrap_or(&l.text).to_string()).collect();
        assert_eq!(uncaught, want_uncaught, "{name}");
        // (A handler's error is logged with the scope "ipc" by the IPC layer, not here.)
        let logged: Vec<String> = lines.iter().filter(|l| !l.scope.is_empty()).map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).collect();
        let want_log: Vec<String> =
            step["log"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).filter(|l| !l.starts_with("error (ipc)")).collect();
        assert_eq!(logged, want_log, "{name}");
    }
}
