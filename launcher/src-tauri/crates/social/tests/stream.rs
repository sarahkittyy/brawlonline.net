//! The recorded run of tests/golden/stream.json against this client (17 steps: refusals of the
//! stream with their waits, a welcome in pieces, 34 events, line endings, a stream that ends,
//! refusals for good, a ban): after each step its state (as the page gets it), its events, its
//! waits before reconnecting and its log lines are the recorded ones. One test: the log's sink is the process's.

mod common;

use common::*;
use ppo_social::shared_files::IDENTITY_FILE;
use ppo_social::social_client::{SocialClient, SocialClientDeps};
use ppo_social::types::SocialEvent;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NOW: f64 = 1_765_000_000_000.0;

/// An invite's id is random: `<id>`.
fn masked(v: Value) -> Value {
    match v {
        Value::Array(items) => Value::Array(items.into_iter().map(masked).collect()),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| match &value {
                    Value::String(s)
                        if key == "id" && s.len() == 36 && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f' | b'-')) =>
                    {
                        (key, json!("<id>"))
                    }
                    _ => (key, masked(value)),
                })
                .collect(),
        ),
        other => other,
    }
}

fn written<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_string(&masked(serde_json::to_value(v).unwrap())).unwrap()
}

fn bytes(hex: &str) -> Vec<u8> {
    ppo_social::crypto::from_hex(hex, None).unwrap()
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn a_stream_is_taken_as_recorded() {
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/stream.json")).unwrap(),
    )
    .unwrap();
    let steps = golden["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 17);

    let captured = ppo_core::log::capture();
    let dir = temp_dir("golden-stream-");
    std::fs::write(dir.join(IDENTITY_FILE), format!("{}\n", "0123456789abcdef".repeat(4))).unwrap();
    let server = Server::start().await;
    let uid = |c: &str| format!("{0}-{1}-4{2}-8{2}-{3}", c.repeat(8), c.repeat(4), c.repeat(3), c.repeat(12));
    let friends = json!({
        "friends": [{ "uid": uid("c"), "displayName": "carol", "connectCode": "CA#1", "since": "2026-11-01T00:00:00Z" }],
        "incoming": [{ "uid": uid("d"), "displayName": "dave", "connectCode": "DA#2", "since": "2026-11-14T00:00:00Z", "main": "fox" }],
        "outgoing": [],
    });
    server.route("GET /v1/friends", move |_| friends.clone());

    let sleeps: Arc<Mutex<Vec<f64>>> = Arc::default();
    let (slept, online_dir) = (sleeps.clone(), dir.clone());
    let client = SocialClient::new(SocialClientDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        online_dir: Arc::new(move || Ok(online_dir.clone())),
        history: None,
        http: Some(server.http()),
        now: Some(Arc::new(|| NOW)),
        sleep: Some(Arc::new(move |ms, _| {
            slept.lock().unwrap().push(ms);
            Box::pin(async {})
        })),
        random: Some(Arc::new(|| 0.5)),
    });
    let events: Arc<Mutex<Vec<SocialEvent>>> = Arc::default();
    let seen = events.clone();
    let _ = client.on_event(move |e| seen.lock().unwrap().push(e.clone()));
    let mut logs: Vec<String> = Vec::new();

    for step in steps {
        let name = step["name"].as_str().unwrap();
        for refusal in step["refuse"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
            let headers = refusal["headers"]
                .as_object()
                .map(|h| h.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect())
                .unwrap_or_default();
            server.refuse_stream(refusal["status"].as_u64().unwrap() as u16, headers, refusal["body"].as_str().unwrap());
        }
        match step["act"].as_str() {
            Some("connect") => client.connect(ME).await.unwrap(),
            Some("disconnect") => client.disconnect(),
            Some("close") => server.close(),
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        for (i, piece) in step["push"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().enumerate() {
            let piece = bytes(piece.as_str().unwrap());
            // The step's first piece waits for the stream the client is asking for; a later one may find
            // the client gone (the recording wrote it to a closed socket).
            match i {
                0 => server.raw_bytes(&piece).await,
                _ => server.raw_bytes_now(&piece),
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let want_sleeps: Vec<f64> = step["sleeps"].as_array().unwrap().iter().map(|ms| ms.as_f64().unwrap()).collect();
        let want_logs: Vec<String> = step["logs"].as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect();
        // The step is over when everything is as recorded (the recording was given time to settle).
        let started = Instant::now();
        loop {
            logs.extend(captured.take().iter().map(|l| format!("{} ({}) {}", l.level.name(), l.scope, l.text)));
            let state = written(&*client.get_state());
            let told = written(&*events.lock().unwrap());
            let waited = sleeps.lock().unwrap().clone();
            let same = state == step["state"] && told == step["events"] && waited == want_sleeps && logs == want_logs;
            if same {
                break;
            }
            if started.elapsed() > PATIENCE {
                assert_eq!(state, step["state"].as_str().unwrap(), "the state after: {name}");
                assert_eq!(told, step["events"].as_str().unwrap(), "the events after: {name}");
                assert_eq!(waited, want_sleeps, "the waits after: {name}");
                assert_eq!(logs, want_logs, "the log after: {name}");
            }
            tick().await;
        }
    }
    client.disconnect();
    tick().await;
    let _ = std::fs::remove_dir_all(&dir);
}
