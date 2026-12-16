//! tests/golden/stalls.json: Node's fetch with the games catalog's init (`AbortSignal.timeout`, `cache:
//! "no-store"`) against servers that stall: one that accepts and never writes (over https the TLS handshake
//! never ends, which undici counts in its 10 s connect timeout; over http no answer comes), one that writes the
//! head and part of the body and then nothing; with a timeout shorter (5 s) and longer (15 s) than the connect
//! timeout. Here the same calls through ppo-http's undici: the same error, cause and seconds (rounded).

use ppo_http::undici::{Cache, Fetch, RequestInit};
use ppo_http::{Code, HttpError, Signal};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const PORT: u16 = 20410;

/// This PC sometimes holds up connections to 127.0.0.1 (README.md, "Connections this PC holds up"): the
/// connect fails at once with ETIMEDOUT or ECONNRESET, in Node as here. Such a case is run again after a pause.
const HELD_UP_PAUSES: [u64; 4] = [5, 15, 30, 60];

fn held_up(got: &Value) -> bool {
    let code = got["error"]["cause"]["code"].as_str();
    got["error"]["message"] == "fetch failed" && matches!(code, Some("ETIMEDOUT" | "ECONNRESET")) && got["seconds"].as_u64() < Some(2)
}

fn describe(err: &HttpError) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("name".into(), json!(err.name));
    out.insert("message".into(), json!(err.message));
    match &err.code {
        Some(Code::Text(code)) => {
            out.insert("code".into(), json!(code));
        }
        Some(Code::Number(n)) => {
            out.insert("code".into(), json!(n));
        }
        None => {}
    }
    if let Some(cause) = &err.cause {
        out.insert("cause".into(), describe(cause));
    }
    Value::Object(out)
}

/// A server on `port` that reads each request's head and then writes `answer` (nothing when empty) and keeps the
/// connection open; the connections are kept in `held` until the case ends.
fn serve(port: u16, answer: &'static [u8], held: Arc<Mutex<Vec<TcpStream>>>) {
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    // (a first connection made and closed: this PC at times drops the first connection to a new listener)
    ppo_http::testing::warm_std(&listener);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            held.lock().unwrap().push(stream.try_clone().unwrap());
            std::thread::spawn(move || {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while let Ok(n) = stream.read(&mut buf) {
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                    if got.windows(4).any(|w| w == b"\r\n\r\n") {
                        got.clear();
                        if !answer.is_empty() {
                            let _ = stream.write_all(answer);
                        }
                    }
                }
            });
        }
    });
}

async fn run(fetch: &Fetch, case: &Value) -> Value {
    let started = Instant::now();
    let seconds = || (started.elapsed().as_secs_f64()).round() as u64;
    let port = PORT + case["port"].as_u64().unwrap() as u16;
    let url = format!("{}://127.0.0.1:{port}/catalog.json", case["scheme"].as_str().unwrap());
    let init = RequestInit { signal: Some(Signal::timeout(case["timeoutMs"].as_u64().unwrap())), cache: Cache::NoStore, ..Default::default() };
    let mut response = match fetch.fetch(&url, init).await {
        Ok(response) => response,
        Err(err) => return json!({ "error": describe(&err), "seconds": seconds() }),
    };
    loop {
        match response.chunk().await {
            Ok(Some(_)) => {}
            Ok(None) => return json!({ "status": response.status, "seconds": seconds() }),
            Err(err) => return json!({ "status": response.status, "bodyError": describe(&err), "seconds": seconds() }),
        }
    }
}

#[ignore = "slow (1-3 min): run by hand after a change to the requests, connections or time limits (README, Tests)"]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalls_end_as_in_node() {
    let golden: Value = serde_json::from_str(include_str!("golden/stalls.json")).unwrap();
    let held: Arc<Mutex<Vec<TcpStream>>> = Arc::default();
    serve(PORT, b"", held.clone());
    serve(PORT + 1, b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf", held.clone());
    let fetch = Fetch::default();
    let mut failures = Vec::new();
    let mut retried = 0;
    for case in golden["cases"].as_array().unwrap() {
        let mut pauses = HELD_UP_PAUSES.iter();
        let got = loop {
            let got = run(&fetch, case).await;
            for stream in held.lock().unwrap().drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
            let mut text = got.to_string();
            for i in [0u16, 1] {
                text = text.replace(&(PORT + i).to_string(), &format!("<p{i}>"));
            }
            let got: Value = serde_json::from_str(&text).unwrap();
            match pauses.next() {
                Some(&pause) if !same_json(&got, &case["result"]) && held_up(&got) => {
                    println!("{}: held up ({got}), again in {pause} s", case["name"].as_str().unwrap());
                    retried += 1;
                    tokio::time::sleep(std::time::Duration::from_secs(pause)).await;
                }
                _ => break got,
            }
        };
        println!("{}: {got}", case["name"].as_str().unwrap());
        if !same_json(&got, &case["result"]) {
            failures.push(format!("{}\n   got: {got}\n  want: {}", case["name"].as_str().unwrap(), case["result"]));
        }
    }
    println!("golden_stalls: {retried} runs again for a held-up connection; {} first connections to a new listener made again", ppo_http::testing::warm_retries());
    assert!(failures.is_empty(), "{} of {} differ:\n{}", failures.len(), golden["cases"].as_array().unwrap().len(), failures.join("\n"));
}

/// Equal as JSON values, every object's keys in the same order (serde_json's `==` leaves order out).
fn same_json(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && same_json(va, vb)),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_json(x, y)),
        (Value::Number(a), Value::Number(b)) => a == b && a.to_string() == b.to_string(),
        _ => got == want,
    }
}
