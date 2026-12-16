//! tests/golden/chromium_h2.json: Chromium 132's `net.fetch` (default session) and `net.request` (the
//! updater's session), recorded against a raw HTTP/2 server that records every frame decoded; here the same
//! calls through ppo-http's NetSession against the same server in Rust (tests/common/h2_server.rs). Compared:
//! every frame the client sent (type, flags, stream, SETTINGS pairs, WINDOW_UPDATE increments, HEADERS as
//! decoded fields, how HPACK sent each field and the header block's raw bytes, priorities, DATA lengths and
//! bytes, RST_STREAM and GOAWAY), the ALPN offered, the HTTP/1.1 requests of the fallback cases byte for byte,
//! and the answers and errors. The client's SETTINGS ACK is compared by count per connection only: Chromium
//! writes it when the server's SETTINGS arrive, before or after the first HEADERS (both happen in its runs).

mod common;

use common::h2_server::H2Server;
use common::*;
use ppo_http::chromium_net::{Api, NetCall, NetSession};
use ppo_http::undici::Redirect;
use ppo_http::{AbortController, Signal, Trust};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

async fn run(session: Arc<NetSession>, api: Api, call: Value, base: u16) -> Value {
    let scheme = call["scheme"].as_str().unwrap_or("https");
    let url = format!("{scheme}://127.0.0.1:{}{}", base + call["port"].as_u64().unwrap_or(0) as u16, call["path"].as_str().unwrap());
    let body = match (call["bodySize"].as_u64(), call["body"].as_str()) {
        (Some(n), _) => Some((0..n).map(|i| 97 + (i % 26) as u8).collect()),
        (None, Some(b)) if call["bodyKind"] == "bytes" => Some(from_latin1(b)),
        (None, Some(b)) => Some(b.as_bytes().to_vec()),
        _ => None,
    };
    let controller = AbortController::new();
    let signal = match (call["timeoutMs"].as_u64(), call["abortMs"].as_u64()) {
        (Some(ms), _) => Some(Signal::timeout(ms)),
        (None, Some(ms)) => {
            let signal = controller.signal();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                controller.abort();
            });
            Some(signal)
        }
        _ => None,
    };
    let net_call = NetCall {
        method: call["method"].as_str().map(str::to_owned),
        headers: call["headers"].as_array().map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect()).unwrap_or_default(),
        text: call["body"].is_string() && call["bodyKind"] != "bytes",
        body,
        redirect: match call["redirect"].as_str() {
            Some("manual") => Redirect::Manual,
            Some("error") => Redirect::Error,
            _ => Redirect::Follow,
        },
        signal,
    };
    let mut redirects = Vec::new();
    let outcome = session.call(api, &url, net_call, &mut redirects).await;
    let events: Vec<Value> = redirects
        .iter()
        .map(|r| {
            let headers: serde_json::Map<String, Value> = r.response_headers.iter().map(|(n, v)| (n.clone(), json!(v))).collect();
            json!({ "redirect": { "statusCode": r.status_code, "method": r.method, "redirectUrl": r.redirect_url, "responseHeaders": headers } })
        })
        .collect();
    let result = match (api, outcome) {
        (Api::Fetch, Err(err)) => json!({ "error": describe(&err) }),
        (Api::Request, Err(err)) => json!({ "error": describe(&err), "events": events }),
        (_, Ok(None)) => {
            let mut events = events.clone();
            events.push(json!("abort"));
            json!({ "events": events })
        }
        (Api::Fetch, Ok(Some(mut response))) => {
            let mut out = json!({
                "status": response.status, "statusText": response.status_text, "url": "", "redirected": false, "type": "default",
                "headers": response.headers.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>(),
            });
            match response.bytes().await {
                Ok(bytes) => out["body"] = json!(latin1(&bytes)),
                Err(err) => out["bodyError"] = describe(&err),
            }
            out
        }
        (Api::Request, Ok(Some(mut response))) => match response.bytes().await {
            Ok(bytes) => json!({
                "statusCode": response.status, "statusMessage": response.status_text, "httpVersion": response.http_version,
                "rawHeaders": response.raw_headers.iter().flat_map(|(n, v)| [n.clone(), v.clone()]).collect::<Vec<_>>(),
                "body": latin1(&bytes), "events": events,
            }),
            Err(err) => json!({ "error": describe(&err), "events": events }),
        },
    };
    // net.request's abort() ends the request with its `abort` event whatever had come (the script's runner
    // records only that event).
    if api == Api::Request && call["abortMs"].is_u64() {
        let mut events = events;
        events.push(json!("abort"));
        return json!({ "events": events });
    }
    result
}

/// Runs the futures together, each polled in turn in the given order, and gives their values in that order.
async fn join_in_order(runs: Vec<Pin<Box<dyn Future<Output = Value> + Send>>>) -> Vec<Value> {
    let mut runs: Vec<Option<Pin<Box<dyn Future<Output = Value> + Send>>>> = runs.into_iter().map(Some).collect();
    let mut out: Vec<Option<Value>> = vec![None; runs.len()];
    std::future::poll_fn(|cx| {
        for (run, slot) in runs.iter_mut().zip(out.iter_mut()) {
            if let Some(future) = run {
                if let Poll::Ready(value) = future.as_mut().poll(cx) {
                    *slot = Some(value);
                    *run = None;
                }
            }
        }
        if runs.iter().all(Option::is_none) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    out.into_iter().map(Option::unwrap).collect()
}

/// The frames without the client's SETTINGS ACKs, and the number of those per connection.
fn split_acks(frames: &Value) -> (Vec<Value>, Vec<(u64, usize)>) {
    let mut kept = Vec::new();
    let mut acks: Vec<(u64, usize)> = Vec::new();
    for frame in frames.as_array().cloned().unwrap_or_default() {
        if frame["type"] == "SETTINGS" && frame["flags"] == 1 {
            let conn = frame["conn"].as_u64().unwrap();
            match acks.iter_mut().find(|(c, _)| *c == conn) {
                Some(entry) => entry.1 += 1,
                None => acks.push((conn, 1)),
            }
            continue;
        }
        kept.push(frame);
    }
    acks.sort();
    (kept, acks)
}

#[ignore = "slow (1-3 min): run by hand after a change to the requests, connections or time limits (README, Tests)"]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn golden_chromium_h2() {
    let golden: Value = serde_json::from_str(include_str!("golden/chromium_h2.json")).unwrap();
    let base = free_ports(19400, 3).await;
    // The raw header blocks hold the port in `:authority`: they are compared when the port is the recording's.
    let same_port = base == 19400;
    let (cert, key) = test_certificate();
    let user_agent = golden["userAgent"].as_str().unwrap();
    let locale = golden["locale"].as_str().unwrap();
    let default_session = Arc::new(NetSession::new(user_agent, locale, Trust::System { extra: vec![cert.clone()] }));
    let updater_session = Arc::new(NetSession::new(user_agent, locale, Trust::System { extra: vec![cert.clone()] }));
    let only = std::env::var("PPO_HTTP_CASE").ok();
    let mut failures = Vec::new();
    let mut retried = Retried::default();
    let mut ran = 0;
    for case in golden["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        if only.as_deref().is_some_and(|o| !name.contains(o)) {
            continue;
        }
        ran += 1;
        // The frames a run's record is a first part of, for `held_up` (as compared below).
        let mut want_record = split_acks(&case["frames"]).0;
        if !same_port {
            for frame in want_record.iter_mut() {
                if let Some(object) = frame.as_object_mut() {
                    object.shift_remove("block");
                }
            }
        }
        let want_record = json!(want_record);
        let attempt = || async {
            let mut seen = 0;
            let mut failures = Vec::new();
            let fill = |text: &str| text.replace("PORT0", &base.to_string()).replace("PORT1", &(base + 1).to_string()).replace("PORT2", &(base + 2).to_string());
            let server_kind = case["server"].as_str().unwrap();
            let (mut h2, mut h1) = (None, None);
            if server_kind.starts_with("h2") {
                let server = H2Server::listen(&[base, base + 1], cert.clone(), key.clone_key(), server_kind == "h2-only").await;
                let answers: Vec<Value> = case["answers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| {
                        let mut a = a.clone();
                        if let Some(headers) = a["headers"].as_array().cloned() {
                            a["headers"] = json!(headers.iter().map(|p| json!([p[0], fill(p[1].as_str().unwrap())])).collect::<Vec<_>>());
                        }
                        a
                    })
                    .collect();
                server.start(answers);
                h2 = Some(server);
            } else {
                let server = RawServer::listen_alpn(&[base, base + 1], Some((cert.clone(), key.clone_key())), server_kind != "none").await;
                server.start(case["answers"].as_array().unwrap().iter().map(Answer::from_json).collect());
                h1 = Some(server);
            }
            let plain = match case["plain"].as_array() {
                Some(answers) => {
                    let server = RawServer::listen(&[base + 2], None).await;
                    server.start(answers.iter().map(Answer::from_json).collect());
                    Some(server)
                }
                None => None,
            };
            let mut results = Vec::new();
            // Calls in groups: a call and those after it marked `together`, started in one turn in order.
            let mut groups: Vec<Vec<Value>> = Vec::new();
            for call in case["calls"].as_array().unwrap() {
                match groups.last_mut() {
                    Some(group) if call["together"] == true => group.push(call.clone()),
                    _ => groups.push(vec![call.clone()]),
                }
            }
            for group in groups {
                if let Some(ms) = group[0]["waitMs"].as_u64() {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
                let runs: Vec<Pin<Box<dyn Future<Output = Value> + Send>>> = group
                    .into_iter()
                    .map(|call| {
                        let (api, session) = if call["api"] == "fetch" { (Api::Fetch, default_session.clone()) } else { (Api::Request, updater_session.clone()) };
                        Box::pin(async move {
                            match tokio::time::timeout(Duration::from_secs(15), run(session, api, call, base)).await {
                                Ok(result) => result,
                                Err(_) => json!({ "hung": true }),
                            }
                        }) as Pin<Box<dyn Future<Output = Value> + Send>>
                    })
                    .collect();
                results.extend(join_in_order(runs).await);
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            let want_count = |key: &str| case[key].as_array().map_or(0, Vec::len);
            if let Some(server) = &h2 {
                settle(want_count("frames"), || server.frames().len()).await;
            }
            if let Some(server) = &h1 {
                settle(want_count("requests"), || server.recorded().len()).await;
            }
            if let Some(server) = &plain {
                settle(want_count("plainRequests"), || server.recorded().len()).await;
            }
            let mut got = serde_json::Map::new();
            if let Some(server) = h2.take() {
                got.insert("frames".into(), json!(server.frames()));
                got.insert("alpn".into(), json!(server.alpn()));
                seen += server.seen();
                server.close().await;
            }
            if let Some(server) = h1.take() {
                let requests: Vec<Value> = server.recorded().iter().map(|(conn, port, bytes)| json!({ "conn": conn, "port": port, "bytes": latin1(bytes) })).collect();
                got.insert("requests".into(), json!(requests));
                got.insert("alpn".into(), json!(server.alpn()));
                seen += server.seen();
                server.close().await;
            }
            if let Some(server) = plain {
                let requests: Vec<Value> = server.recorded().iter().map(|(conn, port, bytes)| json!({ "conn": conn, "port": port, "bytes": latin1(bytes) })).collect();
                got.insert("plainRequests".into(), json!(requests));
                seen += server.seen();
                server.close().await;
            }
            got.insert("results".into(), json!(results));
            let got: Value = serde_json::from_str(&masked(&Value::Object(got).to_string(), base)).unwrap();
            let (mut got_frames, got_acks) = split_acks(&got["frames"]);
            let (mut want_frames, want_acks) = split_acks(&case["frames"]);
            if !same_port {
                for frame in got_frames.iter_mut().chain(want_frames.iter_mut()) {
                    if let Some(object) = frame.as_object_mut() {
                        object.shift_remove("block");
                    }
                }
            }
            if !common::same_json(&json!(got_frames), &json!(want_frames)) {
                let first = got_frames.iter().zip(&want_frames).position(|(g, w)| !common::same_json(g, w)).unwrap_or(got_frames.len().min(want_frames.len()));
                failures.push(format!(
                    "{name}: frames ({} got, {} want), first difference at {first}\n  got  {}\n  want {}",
                    got_frames.len(),
                    want_frames.len(),
                    got_frames.get(first).map_or("-".into(), |f| f.to_string()),
                    want_frames.get(first).map_or("-".into(), |f| f.to_string())
                ));
            }
            if got_acks != want_acks {
                failures.push(format!("{name}: SETTINGS ACKs per connection: got {got_acks:?}, want {want_acks:?}"));
            }
            for key in ["requests", "plainRequests", "alpn", "results"] {
                if !common::same_json(&got[key], &case[key]) && !(got[key].is_null() && case[key].is_null()) {
                    failures.push(format!("{name}: {key}\n  got  {}\n  want {}", got[key], case[key]));
                }
            }
            Attempt { seen, record: json!(got_frames), results: got["results"].clone(), failures }
        };
        failures.extend(retried.run(name, &want_record, &case["results"], attempt).await);
    }
    println!("{}", retried.report("golden_chromium_h2"));
    assert!(failures.is_empty(), "{} differences in {ran} cases ({}):\n{}", failures.len(), retried.report("golden_chromium_h2"), failures.join("\n"));
}
