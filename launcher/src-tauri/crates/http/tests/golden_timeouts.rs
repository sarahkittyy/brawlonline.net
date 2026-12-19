//! tests/golden/timeouts.json: undici's time limits as Node's fetch meets them (`headersTimeout` and `bodyTimeout`
//! 300 s, `keepAliveMaxTimeout` 600 s), and Node's http and Chromium's net against the same stalled servers (no
//! limit in the 640 s of the run), every case at once. Here the same calls through ppo-http against the same servers
//! in Rust: the same results, requests and closes, the seconds within a tolerance.
//!
//! `timeouts_scaled` (every run) gives undici's Fetch limits 50 times shorter (`with_limits_for_tests`, the
//! `testing` feature) and scales the servers' times and the run alike, so it takes 13 s; its seconds are compared
//! after scaling back, within 6 (below). `timeouts_real` (ignored: 11 minutes) runs it with the real limits, fast
//! timer and times, the seconds within 1: `cargo test -p ppo-http --test golden_timeouts -- --ignored --nocapture`.

mod common;

use common::{describe, free_ports, latin1, same_json, test_certificate};
use ppo_http::chromium_net::{Api, NetCall, NetSession};
use ppo_http::node_http::{Agent, NodeHttp, Options, Outcome};
use ppo_http::undici::{Fetch, Limits, RequestInit};
use ppo_http::Trust;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::Instant;

const RUN: f64 = 640.0;
const LATE: f64 = 120.0;
const CAP_BEFORE: f64 = 580.0;
const CAP_AFTER: f64 = 620.0;

/// The run's clock: its start and how many real seconds one second of the golden file is.
#[derive(Clone, Copy)]
struct Clock {
    started: Instant,
    factor: f64,
}

impl Clock {
    fn at(&self, seconds: f64) -> Instant {
        self.started + Duration::from_secs_f64(seconds * self.factor)
    }
    /// Seconds of the golden file since `from`, rounded.
    fn since(&self, from: Instant) -> u64 {
        (from.elapsed().as_secs_f64() / self.factor).round() as u64
    }
}

#[derive(Default)]
struct Record {
    /// Each case's requests: (connection, step).
    requests: HashMap<String, Vec<(usize, String)>>,
    /// Each case's connections, by the server's own number.
    conns: HashMap<String, Vec<usize>>,
    /// The second each case's connection was seen closed.
    closed: HashMap<String, Vec<Option<u64>>>,
}

async fn answer<S: AsyncWrite + Unpin>(socket: &mut S, clock: Clock, behaviour: &str, key: &str, step: &str) -> bool {
    let write = |bytes: &'static str| bytes.as_bytes();
    let _ = match behaviour {
        "silent" => return true,
        "partial-head" => {
            let _ = socket.write_all(write("HTTP/1.1 200 OK\r\n")).await;
            tokio::time::sleep_until(clock.at(LATE)).await;
            socket.write_all(write("X-Late: 1\r\n")).await
        }
        "half" => socket.write_all(write("HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhalf")).await,
        "trickle" => {
            let _ = socket.write_all(write("HTTP/1.1 200 OK\r\nContent-Length: 12\r\n\r\nhalf")).await;
            tokio::time::sleep_until(clock.at(LATE)).await;
            socket.write_all(write("more")).await
        }
        "redirect-stall" if step == "from" => {
            socket.write_all(format!("HTTP/1.1 302 Found\r\nLocation: /{behaviour}/{key}/to\r\nContent-Length: 10\r\n\r\nhalf").as_bytes()).await
        }
        "redirect-stall" => {
            let _ = socket.write_all(write("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")).await;
            let _ = socket.shutdown().await;
            return false;
        }
        "cap-before" | "cap-after" if step == "1" => socket.write_all(write("HTTP/1.1 200 OK\r\nKeep-Alive: timeout=3600\r\nContent-Length: 3\r\n\r\none")).await,
        "cap-before" | "cap-after" => {
            let _ = socket.write_all(write("HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\ntwo")).await;
            let _ = socket.shutdown().await;
            return false;
        }
        _ => socket.write_all(write("HTTP/1.1 599 No Such Behaviour\r\nContent-Length: 0\r\n\r\n")).await,
    };
    true
}

/// One connection of the servers (the recording's `onSocket`): each request recorded under its case, answered
/// as its behaviour says; the close recorded when the client ends the connection.
async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut socket: S, id: usize, clock: Clock, record: Arc<Mutex<Record>>) {
    let mut got: Vec<u8> = Vec::new();
    let mut piece = [0u8; 4096];
    let mut keys: Vec<(String, usize)> = Vec::new();
    let mut writing = true;
    loop {
        let n = socket.read(&mut piece).await.unwrap_or(0);
        if n == 0 {
            let mut record = record.lock().unwrap();
            for (key, index) in keys {
                let list = record.closed.entry(key).or_default();
                if list.len() <= index {
                    list.resize(index + 1, None);
                }
                list[index] = Some(clock.since(clock.started));
            }
            return;
        }
        got.extend_from_slice(&piece[..n]);
        while let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = latin1(&got[..end]);
            got.drain(..end + 4);
            let target = head.split(' ').nth(1).unwrap_or("").to_owned();
            let parts: Vec<&str> = target.split('/').collect();
            let (behaviour, key, step) = (parts.get(1).copied().unwrap_or(""), parts.get(2).copied().unwrap_or(""), parts.get(3).copied().unwrap_or(""));
            {
                let mut record = record.lock().unwrap();
                let conns = record.conns.entry(key.to_owned()).or_default();
                if !conns.contains(&id) {
                    conns.push(id);
                    keys.push((key.to_owned(), conns.len() - 1));
                }
                let conn = conns.iter().position(|c| *c == id).unwrap();
                record.requests.entry(key.to_owned()).or_default().push((conn, step.to_owned()));
            }
            if writing {
                writing = answer(&mut socket, clock, behaviour, key, step).await;
            }
        }
    }
}

/// The servers' accept loop on a listener (bound and warmed before the run's clock starts).
fn accept_on(listener: TcpListener, tls: Option<Arc<rustls::ServerConfig>>, clock: Clock, record: Arc<Mutex<Record>>, ids: Arc<Mutex<usize>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let id = {
                let mut ids = ids.lock().unwrap();
                *ids += 1;
                *ids
            };
            let record = record.clone();
            let tls = tls.clone();
            tokio::spawn(async move {
                match tls {
                    None => serve(tcp, id, clock, record).await,
                    Some(config) => {
                        if let Ok(stream) = tokio_rustls::TlsAcceptor::from(config).accept(tcp).await {
                            serve(stream, id, clock, record).await
                        }
                    }
                }
            });
        }
    })
}

/// A fetch's result as the script writes it (its seconds from the case's start).
async fn fetch_one(fetch: &Fetch, url: &str, clock: Clock, start: Instant) -> Value {
    let mut response = match fetch.fetch(url, RequestInit::default()).await {
        Ok(response) => response,
        Err(err) => return json!({ "error": describe(&err), "seconds": clock.since(start) }),
    };
    let mut out = json!({ "status": response.status, "url": response.url.rsplit('/').next().unwrap_or("") });
    match response.text().await {
        Ok(text) => out["body"] = json!(text),
        Err(err) => out["bodyError"] = describe(&err),
    }
    out["seconds"] = json!(clock.since(start));
    out
}

async fn run_case(case: Value, base: u16, clock: Clock, fetch: Arc<Fetch>, http: Arc<NodeHttp>, net_fetch: Arc<NetSession>, net_request: Arc<NetSession>) -> Value {
    let behaviour = case["behaviour"].as_str().unwrap().to_owned();
    let key = key_of(case["name"].as_str().unwrap());
    let port = base + case["port"].as_u64().unwrap() as u16;
    let url = |step: &str| format!("{}://127.0.0.1:{port}/{behaviour}/{key}/{step}", case["scheme"].as_str().unwrap());
    let start = Instant::now();
    match case["stack"].as_str().unwrap() {
        "fetch" if behaviour.starts_with("cap") => {
            let first = fetch_one(&fetch, &url("1"), clock, start).await;
            tokio::time::sleep_until(clock.at(if behaviour == "cap-before" { CAP_BEFORE } else { CAP_AFTER })).await;
            json!({ "first": first, "second": fetch_one(&fetch, &url("2"), clock, start).await })
        }
        "fetch" => fetch_one(&fetch, &url(if behaviour == "redirect-stall" { "from" } else { "1" }), clock, start).await,
        "http" => {
            let options = Options { host: "127.0.0.1".into(), port: Some(port), path: format!("/{behaviour}/{key}/1"), agent: Agent::None, ..Options::default() };
            match http.request(&options).await {
                Ok(Outcome::Response { status, .. }) => json!({ "statusCode": status, "seconds": clock.since(start) }),
                Ok(_) => json!({ "unexpected": true }),
                Err(err) => json!({ "error": describe(&err), "seconds": clock.since(start) }),
            }
        }
        stack => {
            let (api, session) = if stack == "net.fetch" { (Api::Fetch, &net_fetch) } else { (Api::Request, &net_request) };
            let mut redirects = Vec::new();
            match session.call(api, &url("1"), NetCall::default(), &mut redirects).await {
                Err(err) => json!({ "error": describe(&err), "seconds": clock.since(start) }),
                Ok(None) => json!({ "aborted": true }),
                Ok(Some(mut response)) => {
                    let body = response.bytes().await;
                    match (api, body) {
                        (Api::Fetch, Ok(bytes)) => json!({ "status": response.status, "body": latin1(&bytes), "seconds": clock.since(start) }),
                        (Api::Fetch, Err(err)) => json!({ "status": response.status, "bodyError": describe(&err), "seconds": clock.since(start) }),
                        (Api::Request, Ok(_)) => json!({ "statusCode": response.status, "seconds": clock.since(start) }),
                        (Api::Request, Err(err)) => json!({ "bodyError": describe(&err), "seconds": clock.since(start) }),
                    }
                }
            }
        }
    }
}

/// The script's case key: the name's runs of other characters than letters and digits made one "-", lower case.
fn key_of(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if !dash {
            out.push('-');
            dash = true;
        }
    }
    out
}

/// One run of every case at once: the file's cases with what this run got.
async fn run_all(golden: &Value, factor: f64, real_limits: bool) -> Vec<Value> {
    let base = free_ports(20440, 4).await;
    let (cert, key) = test_certificate();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let server_tls = Arc::new(rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert.clone()], key).unwrap());
    let record: Arc<Mutex<Record>> = Arc::default();
    let ids: Arc<Mutex<usize>> = Arc::default();
    // Each listener is bound and warmed (a first connection made and closed: ppo_http::testing::warm) first.
    let mut listeners = Vec::new();
    for (i, tls) in [None, Some(server_tls), None, None].into_iter().enumerate() {
        let listener = TcpListener::bind(("127.0.0.1", base + i as u16)).await.expect("the test port");
        ppo_http::testing::warm(&listener).await;
        listeners.push((listener, tls));
    }
    // The clock starts as the calls are made (the script's `started`): the servers' times are from it.
    let clock = Clock { started: Instant::now(), factor };
    let mut tasks: Vec<_> = listeners.into_iter().map(|(listener, tls)| accept_on(listener, tls, clock, record.clone(), ids.clone())).collect();
    let mut fetch = Fetch::new(Trust::Mozilla { extra: vec![cert.clone()] });
    if !real_limits {
        let scaled = |s: f64| Duration::from_secs_f64(s * factor);
        fetch = fetch.with_limits_for_tests(Limits { headers: scaled(300.0), body: scaled(300.0), keep_alive_max: scaled(600.0), fast_tick: None });
    }
    let fetch = Arc::new(fetch);
    let http = Arc::new(NodeHttp::default());
    let net_fetch = Arc::new(NetSession::new("ua", "en-US", Trust::System { extra: vec![] }));
    let net_request = Arc::new(NetSession::new("ua", "en-US", Trust::System { extra: vec![] }));
    let results: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
    for case in golden["cases"].as_array().unwrap().clone() {
        let (fetch, http, net_fetch, net_request, results) = (fetch.clone(), http.clone(), net_fetch.clone(), net_request.clone(), results.clone());
        tasks.push(tokio::spawn(async move {
            let name = case["name"].as_str().unwrap().to_owned();
            let result = run_case(case, base, clock, fetch, http, net_fetch, net_request).await;
            results.lock().unwrap().insert(name, result);
        }));
    }
    tokio::time::sleep_until(clock.at(RUN)).await;
    let results = results.lock().unwrap().clone();
    let record = record.lock().unwrap();
    let out = golden["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let name = case["name"].as_str().unwrap();
            let key = key_of(name);
            let mut got = json!({
                "name": name, "stack": case["stack"], "behaviour": case["behaviour"], "port": case["port"], "scheme": case["scheme"],
                "result": results.get(name).cloned().unwrap_or(json!({ "pending": true })),
                "requests": record.requests.get(&key).map(|list| list.iter().map(|(conn, step)| json!({ "conn": conn, "step": step })).collect::<Vec<_>>()).unwrap_or_default(),
            });
            if case.get("closed").is_some() {
                got["closed"] = json!(record.closed.get(&key).cloned().unwrap_or_default());
            }
            got
        })
        .collect();
    for task in tasks {
        task.abort();
    }
    out
}

/// Equal as `same_json`, but each number under a "seconds" key or in "closed" within `tolerance`.
fn close_enough(got: &Value, want: &Value, tolerance: u64, timed: bool) -> bool {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && close_enough(va, vb, tolerance, timed || ka == "seconds" || ka == "closed"))
        }
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| close_enough(x, y, tolerance, timed)),
        (Value::Number(a), Value::Number(b)) if timed => a.as_u64().zip(b.as_u64()).is_some_and(|(a, b)| a.abs_diff(b) <= tolerance),
        _ => same_json(got, want),
    }
}

/// A case whose connection this PC held up (README.md): its call failed to connect to 127.0.0.1 and no request
/// of it reached the servers.
fn held_up(got: &Value) -> bool {
    let text = got["result"].to_string();
    got["requests"].as_array().is_some_and(Vec::is_empty)
        && ["ETIMEDOUT", "ECONNRESET", "UND_ERR_CONNECT_TIMEOUT", "ERR_CONNECTION_TIMED_OUT", "ERR_CONNECTION_RESET"].iter().any(|code| text.contains(code))
}

async fn compare(factor: f64, real_limits: bool, tolerance: u64) {
    let golden: Value = serde_json::from_str(include_str!("golden/timeouts.json")).unwrap();
    let mut again = 0;
    loop {
        let got = run_all(&golden, factor, real_limits).await;
        let mut failures = Vec::new();
        let mut all_held_up = true;
        for (got, want) in got.iter().zip(golden["cases"].as_array().unwrap()) {
            let name = want["name"].as_str().unwrap();
            println!("{name}: {}", got["result"]);
            if !close_enough(got, want, tolerance, false) {
                all_held_up &= held_up(got);
                failures.push(format!("{name}\n   got: {got}\n  want: {want}"));
            }
        }
        // Run again only when every difference is a connection that never got through, at most three times.
        if !failures.is_empty() && all_held_up && again < 3 {
            again += 1;
            println!("golden_timeouts: connections to 127.0.0.1 were held up ({} cases); every case again in 15 s", failures.len());
            tokio::time::sleep(Duration::from_secs(15)).await;
            continue;
        }
        println!("golden_timeouts: {again} runs again because connections to 127.0.0.1 were held up");
        assert!(failures.is_empty(), "{} of {} differ:\n{}", failures.len(), golden["cases"].as_array().unwrap().len(), failures.join("\n"));
        return;
    }
}

/// Every limit and time 50 times shorter (13 s). undici's fast timers are plain timers here: their clock's ticks
/// wake late by a share of the system's timer tick each (on Windows the 300 s limits end at 304 s), which does not
/// scale with the rest; so the seconds are compared within 6 (the cases are 120 s and more apart).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn timeouts_scaled() {
    compare(0.02, false, 6).await;
}

/// The real limits and times (11 minutes).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
async fn timeouts_real() {
    compare(1.0, true, 1).await;
}
