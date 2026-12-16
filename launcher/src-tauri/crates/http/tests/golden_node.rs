//! tests/golden/node_stacks.json: Node's own fetch and http/https against a raw server; here the same calls
//! through ppo-http against the same kind of server. Every request's bytes (by connection), the ALPN offered,
//! and what each call gave must be the same.

mod common;

use common::*;
use ppo_http::node_http::{Agent, NodeHttp, Options, Outcome};
use ppo_http::undici::{Body, Cache, Fetch, HeadersInit, Redirect, RequestInit};
use ppo_http::{AbortController, Signal, Trust};
use serde_json::{json, Value};
use std::time::Duration;

fn pairs(v: &Value) -> Vec<(String, String)> {
    v.as_array().map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect()).unwrap_or_default()
}

async fn run_fetch(fetch: &Fetch, call: &Value, base: u16, secure: bool) -> Value {
    let port = call["at"].as_u64().map_or(base + call["port"].as_u64().unwrap_or(0) as u16, |at| at as u16);
    let url = format!("{}://127.0.0.1:{port}{}", if secure { "https" } else { "http" }, call["path"].as_str().unwrap());
    let mut init = RequestInit { method: call["method"].as_str().map(str::to_owned), ..Default::default() };
    if call.get("headers").is_some() {
        init.headers = match call["headersAs"].as_str() {
            Some("headers") => HeadersInit::Headers(pairs(&call["headers"])),
            _ => HeadersInit::List(pairs(&call["headers"])),
        };
    }
    if let Some(body) = call.get("body") {
        init.body = Some(match body["kind"].as_str().unwrap() {
            "text" => Body::Text(body["data"].as_str().unwrap().to_owned()),
            "bytes" => Body::Bytes(from_latin1(body["data"].as_str().unwrap())),
            _ => Body::Stream(body["chunks"].as_array().unwrap().iter().map(|c| from_latin1(c.as_str().unwrap())).collect()),
        });
    }
    init.redirect = match call["redirect"].as_str() {
        Some("manual") => Redirect::Manual,
        Some("error") => Redirect::Error,
        _ => Redirect::Follow,
    };
    init.cache = match call["cache"].as_str() {
        Some("no-store") => Cache::NoStore,
        Some("no-cache") => Cache::NoCache,
        Some("reload") => Cache::Reload,
        Some("force-cache") => Cache::ForceCache,
        Some("only-if-cached") => Cache::OnlyIfCached,
        _ => Cache::Default,
    };
    let controller = AbortController::new();
    if let Some(ms) = call["timeoutMs"].as_u64() {
        init.signal = Some(Signal::timeout(ms));
    }
    let abort_task = call["abortMs"].as_u64().map(|ms| {
        init.signal = Some(controller.signal());
        ms
    });
    let abort = async {
        if let Some(ms) = abort_task {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            controller.abort();
        }
        std::future::pending::<()>().await
    };
    let work = async {
        let asked = std::time::Instant::now();
        let when = || if asked.elapsed() < Duration::from_millis(500) { "at once" } else { "later" };
        let mut response = match fetch.fetch(&url, init).await {
            Ok(response) => response,
            Err(err) if call["timed"] == true => return json!({ "error": describe(&err), "answered": when() }),
            Err(err) => return json!({ "error": describe(&err) }),
        };
        let answered = when();
        let cookies: Vec<&str> = response.headers.iter().filter(|(n, _)| n == "set-cookie").map(|(_, v)| v.as_str()).collect();
        let mut out = json!({
            "status": response.status,
            "statusText": response.status_text,
            "url": response.url,
            "redirected": response.redirected,
            "type": response.kind,
            "headers": response.headers.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>(),
            "getSetCookie": cookies,
        });
        if call["timed"] == true {
            out["answered"] = json!(answered);
        }
        if call["nullCheck"] == true {
            out["bodyIsNull"] = json!(!response.has_body());
        }
        if call["read"] == "none" {
            return out;
        }
        match response.bytes().await {
            Ok(bytes) => out["body"] = json!(latin1(&bytes)),
            Err(err) => out["bodyError"] = describe(&err),
        }
        out
    };
    tokio::select! {
        out = work => out,
        _ = abort => unreachable!(),
    }
}

async fn run_http(http: &NodeHttp, call: &Value, base: u16) -> Value {
    let options = Options {
        secure: call["module"] == "https",
        host: "127.0.0.1".into(),
        port: Some(base + call["port"].as_u64().unwrap_or(0) as u16),
        method: call["method"].as_str().map(str::to_owned),
        path: call["path"].as_str().unwrap().to_owned(),
        headers: call["headers"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| {
                        let values = match &p[1] {
                            Value::Array(items) => items.iter().map(|i| i.as_str().unwrap().to_owned()).collect(),
                            other => vec![other.as_str().unwrap().to_owned()],
                        };
                        (p[0].as_str().unwrap().to_owned(), values)
                    })
                    .collect()
            })
            .unwrap_or_default(),
        agent: if call["agent"] == "none" { Agent::None } else { Agent::Global },
        timeout: call["timeout"].as_u64().map(Duration::from_millis),
        body: call["body"].as_str().map(from_latin1),
        head_only: false,
    };
    let flat = |headers: &[(String, String)]| headers.iter().flat_map(|(n, v)| [n.clone(), v.clone()]).collect::<Vec<_>>();
    match http.request(&options).await {
        Ok(Outcome::Response { status, status_message, http_version, raw_headers, body }) => json!({
            "statusCode": status, "statusMessage": status_message, "httpVersion": http_version,
            "rawHeaders": flat(&raw_headers), "body": latin1(&body), "events": [],
        }),
        Ok(Outcome::Upgrade { status, status_message, raw_headers, head, .. }) => json!({
            "upgrade": { "statusCode": status, "statusMessage": status_message, "rawHeaders": flat(&raw_headers), "head": latin1(&head) },
            "events": [],
        }),
        Ok(Outcome::Timeout) => json!({ "error": { "name": "Error", "message": "timed out" }, "events": ["timeout"] }),
        Err(err) => json!({ "error": describe(&err), "events": [] }),
    }
}

/// The rule for running a case again: only a run in which no byte reached the server and every result that
/// differs is a connection held up by the system.
#[test]
fn only_a_held_up_connection_is_run_again() {
    let ok = json!({ "status": 200, "body": "ok" });
    let timed_out =
        json!({ "error": { "name": "TypeError", "message": "fetch failed", "cause": { "name": "ConnectTimeoutError", "message": "Connect Timeout Error", "code": "UND_ERR_CONNECT_TIMEOUT" } } });
    let reset = json!({ "error": { "name": "TypeError", "message": "fetch failed", "cause": { "name": "Error", "message": "read ECONNRESET", "code": "ECONNRESET" } } });
    let refused = json!({ "error": { "name": "TypeError", "message": "fetch failed", "cause": { "name": "Error", "message": "connect ECONNREFUSED 127.0.0.1:<p2>", "code": "ECONNREFUSED" } } });
    let none = Value::Null;
    let net_timed_out = json!({ "error": { "name": "Error", "message": "net::ERR_CONNECTION_TIMED_OUT" }, "events": [] });
    assert!(held_up(0, &none, &none, &json!([timed_out]), &json!([ok])));
    assert!(held_up(0, &none, &none, &json!([ok, reset]), &json!([ok, ok])));
    assert!(held_up(0, &none, &none, &json!([json!({ "hung": true })]), &json!([ok])));
    assert!(held_up(0, &none, &none, &json!([net_timed_out]), &json!([ok])));
    // "nothing listens": refused is what the golden case wants, a time-out is the system's.
    assert!(held_up(0, &none, &none, &json!([timed_out]), &json!([refused])));
    // A byte reached the server: a real difference.
    assert!(!held_up(1, &none, &none, &json!([timed_out]), &json!([ok])));
    // Another error, or another answer: real differences.
    assert!(!held_up(0, &none, &none, &json!([refused]), &json!([ok])));
    assert!(!held_up(0, &none, &none, &json!([{ "status": 404, "body": "" }]), &json!([ok])));
    assert!(!held_up(0, &none, &none, &json!([timed_out, { "status": 500 }]), &json!([ok, ok])));
    // What arrived is the first part of the golden record: a later connection was held up.
    let (first, second) = (json!({ "conn": 0, "bytes": "GET /from" }), json!({ "conn": 1, "bytes": "GET /to" }));
    assert!(held_up(9, &json!([first]), &json!([first, second]), &json!([timed_out]), &json!([ok])));
    // What arrived differs from the golden record, or is all of it: real differences.
    assert!(!held_up(9, &json!([second]), &json!([first, second]), &json!([timed_out]), &json!([ok])));
    assert!(!held_up(9, &json!([first, second]), &json!([first, second]), &json!([timed_out]), &json!([ok])));
    // The same results: nothing to run again.
    assert!(!held_up(0, &none, &none, &json!([ok]), &json!([ok])));
    assert!(!held_up(0, &none, &none, &json!([timed_out]), &json!([ok, ok])));
}

#[ignore = "slow (1-3 min): run by hand after a change to the requests, connections or time limits (README, Tests)"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn golden_node_stacks() {
    let golden: Value = serde_json::from_str(include_str!("golden/node_stacks.json")).unwrap();
    let base = free_ports(19240, 3).await;
    let (cert, key) = test_certificate();
    let fetch = Fetch::new(Trust::Mozilla { extra: vec![cert.clone()] });
    let http = NodeHttp::new(Trust::Mozilla { extra: vec![cert.clone()] });
    let mut failures = Vec::new();
    let mut retried = Retried::default();
    let only = std::env::var("PPO_HTTP_CASE").ok();
    for case in golden["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if only.as_deref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        let secure = case["tls"] == true;
        let attempt = || async {
            let tls = secure.then(|| (cert.clone(), key.clone_key()));
            let server = RawServer::listen(&[base, base + 1], tls).await;
            let answers = case["answers"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| {
                    let mut a = Answer::from_json(a);
                    let raw = latin1(&a.raw).replace("PORT0", &base.to_string()).replace("PORT1", &(base + 1).to_string());
                    a.raw = from_latin1(&raw);
                    a
                })
                .collect();
            server.start(answers);
            let mut results = Vec::new();
            for call in case["calls"].as_array().unwrap() {
                if let Some(ms) = call["waitMs"].as_u64() {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
                let result = if case["stack"] == "fetch" { run_fetch(&fetch, call, base, secure).await } else { run_http(&http, call, base).await };
                results.push(result);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            settle(case["requests"].as_array().map_or(0, Vec::len), || server.recorded().len()).await;
            let requests: Vec<Value> = server.recorded().iter().map(|(conn, port, bytes)| json!({ "conn": conn, "port": port, "bytes": latin1(bytes) })).collect();
            let alpn = server.alpn();
            let seen = server.seen();
            server.close().await;
            let got: Value = serde_json::from_str(&masked(&json!({ "requests": requests, "results": results }).to_string(), base)).unwrap();
            let mut failures = Vec::new();
            if !common::same_json(&got["requests"], &case["requests"]) {
                failures.push(format!("{name}: requests\n  got  {}\n  want {}", got["requests"], case["requests"]));
            }
            if !common::same_json(&got["results"], &case["results"]) {
                failures.push(format!("{name}: results\n  got  {}\n  want {}", got["results"], case["results"]));
            }
            if secure {
                let alpn: Value = alpn.iter().map(|a| a.clone().map_or(Value::Null, |l| json!(l))).collect();
                // (Node's server called its ALPN callback only for a client that offered ALPN)
                let want: Vec<Value> = case["alpn"].as_array().unwrap().clone();
                let got_alpn: Vec<Value> = alpn.as_array().unwrap().iter().filter(|a| !a.is_null()).cloned().collect();
                if got_alpn != want {
                    failures.push(format!("{name}: alpn got {got_alpn:?} want {want:?}"));
                }
            }
            Attempt { seen, record: got["requests"].clone(), results: got["results"].clone(), failures }
        };
        failures.extend(retried.run(name, &case["requests"], &case["results"], attempt).await);
    }
    println!("{}", retried.report("golden_node_stacks"));
    assert!(failures.is_empty(), "{} of {} cases differ ({}):\n{}", failures.len(), golden["cases"].as_array().unwrap().len(), retried.report("golden_node_stacks"), failures.join("\n"));
}
