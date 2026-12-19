//! tests/golden/auth.json, recorded reference data: the sign-in (auth.rs) and the connection check
//! (peer_ping.rs) over many inputs.

use ppo_common::testing::loopback::again_when_held_up;
use ppo_brawlback::auth::*;
use ppo_brawlback::peer_ping::*;
use ppo_common::abort::AbortController;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/auth.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap()
}

#[test]
fn authorize_and_callbacks_as_recorded() {
    let g = golden();
    for case in g["authorize"].as_array().unwrap() {
        let i = &case["input"];
        let url = authorize_url(s(&i["mode"]), s(&i["redirectUri"]), s(&i["state"]), s(&i["challenge"]), i["clientId"].as_str());
        assert_eq!(url, s(&case["url"]), "{i}");
    }
    for case in g["callbacks"].as_array().unwrap() {
        let got = match read_callback(s(&case["url"]), "s") {
            None => Value::Null,
            Some(Callback::Code(code)) => json!({ "code": code }),
            Some(Callback::Error(error)) => json!({ "error": error }),
        };
        ppo_common::assert_json_eq!(got, case["answer"], "{}", case["url"]);
    }
    for case in g["hostPorts"].as_array().unwrap() {
        let got = split_host_port(s(&case["address"])).map_or(Value::Null, |(host, port)| json!({"host": host, "port": port}));
        ppo_common::assert_json_eq!(got, case["split"], "{}", case["address"]);
    }
}

#[test]
fn summaries_as_recorded() {
    for case in golden()["summaries"].as_array().unwrap() {
        let samples: Vec<(String, Vec<Sample>)> = case["samples"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let list = entry[1]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| Sample { nonce: x["nonce"].as_f64().unwrap(), micros: x["micros"].as_f64().unwrap() })
                    .collect();
                (s(&entry[0]).to_string(), list)
            })
            .collect();
        let got = summarize(&samples, case["sent"].as_f64().unwrap());
        // JSON.stringify writes NaN as null.
        let num = |n: f64| if n.is_nan() { Value::Null } else { json!(n) };
        let got = json!({"pingMs": num(got.ping_ms), "jitterMs": num(got.jitter_ms), "lossPercent": num(got.loss_percent)});
        let want = &case["summary"];
        for key in ["pingMs", "jitterMs", "lossPercent"] {
            assert_eq!(got[key].as_f64(), want[key].as_f64(), "{case}");
        }
        // The numbers go to the server in match_probe_result: as the text JSON.stringify writes.
        let summary = summarize(&samples, case["sent"].as_f64().unwrap());
        for (key, n) in [("pingMs", summary.ping_ms), ("jitterMs", summary.jitter_ms), ("lossPercent", summary.loss_percent)] {
            assert_eq!(ppo_brawlback::protocol::wire_text(&ppo_brawlback::protocol::num(n)), ppo_common::js_json::stringify_value(&want[key]), "{key}: {case}");
        }
    }
}

/// Raw bytes on a fresh connection: what comes back within 400 ms of the last piece, and whether the
/// listener closed the connection.
async fn exchange(port: u16, request: &str) -> (String, bool) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(&request.chars().map(|c| c as u8).collect::<Vec<_>>()).await.unwrap();
    let mut got = Vec::new();
    let mut piece = [0u8; 4096];
    let mut closed = false;
    loop {
        match tokio::time::timeout(Duration::from_millis(400), stream.read(&mut piece)).await {
            Ok(Ok(0)) | Ok(Err(_)) => {
                closed = true;
                break;
            }
            Ok(Ok(n)) => got.extend_from_slice(&piece[..n]),
            Err(_) => break,
        }
    }
    let mut text: String = got.iter().map(|b| *b as char).collect();
    let mut out = String::new();
    while let Some(at) = text.find("Date: ") {
        let end = at + text[at..].find("\r\n").unwrap();
        out.push_str(&text[..at]);
        out.push_str("Date: <date>");
        text = text[end..].to_string();
    }
    out.push_str(&text);
    (out, closed)
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_listener_answers_as_nodes_server() {
    again_when_held_up("the_listener_answers_as_nodes_server", || async {
        let listener = SignInListener::new(None);
        let port = listener.open().await.unwrap();
        let _release = listener.attach(Arc::new(|url: &str| {
            if url == "/go" {
                return Some(ListenerAnswer::Redirect("https://example.com/a?b=c&d=%20".into()));
            }
            if url == "/page" || url == "http://127.0.0.1/page" {
                return Some(ListenerAnswer::Page("Fertig — ü 😀".into()));
            }
            if url.starts_with("/page?") {
                return Some(ListenerAnswer::Page(String::new()));
            }
            None
        }));
        for case in golden()["listener"].as_array().unwrap() {
            let (response, closed) = exchange(port, s(&case["request"])).await;
            assert_eq!(response, s(&case["response"]), "{:?}", case["request"]);
            assert_eq!(closed, case["closed"].as_bool().unwrap(), "{:?}", case["request"]);
        }
        listener.close();
    })
    .await;
}

fn mask(value: Value, port: u16) -> Value {
    serde_json::from_str(&value.to_string().replace(&format!(":{port}"), ":<port>")).unwrap()
}

async fn udp() -> Arc<UdpSocket> {
    Arc::new(UdpSocket::bind("127.0.0.1:0").await.unwrap())
}

/// One run_peer_ping against a stand-in rendezvous and peers, as the recorded scenario has it.
async fn ping_scenario(name: &'static str) -> Value {
    let (rendezvous, peer, silent) = (udp().await, udp().await, udp().await);
    let r_port = rendezvous.local_addr().unwrap().port();
    let p_port = peer.local_addr().unwrap().port();
    let request = PeerPingRequest {
        probe_id: "probe-1".into(),
        player_id: "me".into(),
        token: "tok\"\u{1}é".into(),
        secret: "sec".into(),
        rendezvous_addr: format!("127.0.0.1:{r_port}"),
    };
    let players = if name == "peers" {
        json!([
            {"player_id": "me", "endpoint": format!("127.0.0.1:{p_port}")},
            {"player_id": "x", "endpoint": format!("localhost:{p_port}")},
            {"player_id": "x", "endpoint": 5},
            "nope",
            {"player_id": "o", "endpoint": format!("127.0.0.1:{p_port}")},
            {"player_id": "p", "endpoint": format!("127.0.0.1:{p_port}")},
            {"player_id": "q", "endpoint": format!("127.0.0.1:{}", silent.local_addr().unwrap().port())},
            {"player_id": "r", "endpoint": "127.0.0.1:1"},
        ])
    } else {
        json!([{"player_id": "me", "endpoint": "127.0.0.1:1"}, {"player_id": "other", "endpoint": format!("127.0.0.1:{p_port}")}])
    };
    let registers: Arc<Mutex<Vec<Value>>> = Arc::default();
    let pings: Arc<Mutex<Vec<Value>>> = Arc::default();
    let answers: Arc<Mutex<Vec<Value>>> = Arc::default();
    let client_port = Arc::new(Mutex::new(0u16));
    let answer_manifest = !matches!(name, "manifest timeout" | "cancelled while registering");
    let r_task = {
        let (rendezvous, registers, client_port) = (rendezvous.clone(), registers.clone(), client_port.clone());
        tokio::spawn(async move {
            let mut buffer = vec![0u8; 65536];
            loop {
                let (n, source) = rendezvous.recv_from(&mut buffer).await.unwrap();
                *client_port.lock().unwrap() = source.port();
                registers.lock().unwrap().push(serde_json::from_slice(&buffer[..n]).unwrap());
                if !answer_manifest {
                    continue;
                }
                for packet in [
                    json!({"type": "manifest", "match_id": "other", "players": players}).to_string(),
                    json!({"type": "nothing"}).to_string(),
                    "not json".to_string(),
                    json!({"type": "manifest", "match_id": "probe-1", "players": players}).to_string(),
                ] {
                    rendezvous.send_to(packet.as_bytes(), source).await.unwrap();
                }
            }
        })
    };
    let p_task = {
        let (peer, pings, answers) = (peer.clone(), pings.clone(), answers.clone());
        tokio::spawn(async move {
            let mut buffer = vec![0u8; 65536];
            let mut greeted = false;
            loop {
                let (n, source) = peer.recv_from(&mut buffer).await.unwrap();
                let packet: Value = serde_json::from_slice(&buffer[..n]).unwrap();
                if packet["type"] == "pong" {
                    answers.lock().unwrap().push(packet);
                    continue;
                }
                pings.lock().unwrap().push(packet.clone());
                if !greeted {
                    greeted = true;
                    for raw in [
                        r#"{"type":"ping","probe_id":"probe-1","secret":"sec","nonce":5}"#,
                        r#"{"type":"ping","probe_id":"probe-1","secret":"nope","nonce":6}"#,
                        r#"{"type":"ping","probe_id":"probe-1","secret":"sec","nonce":1.5}"#,
                        r#"{"type":"ping","probe_id":"probe-1","secret":"sec","nonce":"7"}"#,
                        r#"{"type":"ping","probe_id":"probe-2","secret":"sec","nonce":8}"#,
                        r#"{"type":"ping","probe_id":"probe-1","secret":"sec","nonce":0}"#,
                        r#"{"type":"ping","probe_id":"probe-1","secret":"sec","nonce":1e+21}"#,
                        r#"{"type":"pong","probe_id":"probe-1","secret":"sec","nonce":99}"#,
                    ] {
                        peer.send_to(raw.as_bytes(), source).await.unwrap();
                    }
                }
                let nonce = packet["nonce"].as_f64().unwrap();
                if name == "no samples" || nonce == 3.0 || nonce == 7.0 {
                    continue;
                }
                let pong = format!(r#"{{"type":"pong","probe_id":"probe-1","secret":"sec","nonce":{nonce}}}"#);
                peer.send_to(pong.as_bytes(), source).await.unwrap();
            }
        })
    };
    let abort = AbortController::new();
    let abort_after = match name {
        "cancelled while registering" => Some(500),
        "cancelled while measuring" => Some(700),
        _ => None,
    };
    if let Some(ms) = abort_after {
        let abort = abort.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            abort.abort();
        });
    }
    let signal = abort.signal();
    let result = run_peer_ping(&request, Some(&signal)).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    r_task.abort();
    p_task.abort();
    let mut shown = serde_json::to_value(&result).unwrap();
    if shown["state"] == "complete" {
        shown["pingMs"] = json!("number");
        shown["jitterMs"] = json!("number");
        // A whole f64 is written "20.0" by serde_json, 20 by JSON.stringify: the same number.
        shown["lossPercent"] = json!(shown["lossPercent"].as_f64().unwrap() as i64);
    }
    let registers = registers.lock().unwrap().clone();
    let port = *client_port.lock().unwrap();
    mask(
        json!({
            "name": name,
            "firstRegister": registers.first().cloned().unwrap_or(Value::Null),
            "registers": if answer_manifest { json!(registers.len()) } else { json!("some") },
            "pings": pings.lock().unwrap().clone(),
            "answers": answers.lock().unwrap().clone(),
            "result": shown,
        }),
        port,
    )
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn peer_pings_as_recorded() {
    let g = golden();
    for case in g["pingFailures"].as_array().unwrap() {
        let request = PeerPingRequest {
            probe_id: "p".into(),
            player_id: "me".into(),
            token: "t".into(),
            secret: "s".into(),
            rendezvous_addr: s(&case["address"]).into(),
        };
        ppo_common::assert_json_eq!(serde_json::to_value(run_peer_ping(&request, None).await).unwrap(), case["result"], "{}", case["address"]);
    }
    let names = ["normal", "peers", "no samples", "manifest timeout", "cancelled while registering", "cancelled while measuring"];
    let mut runs = Vec::new();
    for name in names {
        runs.push(ping_scenario(name).await);
    }
    for (mut got, mut want) in runs.into_iter().zip(g["pings"].as_array().unwrap().iter().cloned()) {
        if got["name"] == "cancelled while measuring" {
            // How many pings went out before the cancel depends on the clock (Windows timers tick at 15.6 ms): within two.
            let (a, b) = (got["pings"].as_array().unwrap().len(), want["pings"].as_array().unwrap().len());
            assert!(a.abs_diff(b) <= 2, "{a} vs {b}");
            got["pings"] = Value::Null;
            want["pings"] = Value::Null;
        }
        ppo_common::assert_json_eq!(got, want);
    }
}
