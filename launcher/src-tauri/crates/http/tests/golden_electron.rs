//! tests/golden/electron_net.json: Electron 34's `net.fetch` (default session) and `net.request`
//! (electron-updater's session) against a raw server; here the same calls through ppo-http's NetSession.
//! The cases run in order on one pair of sessions, as in Electron (a cookie set in one is sent in the next).

mod common;

use common::*;
use ppo_http::electron_net::{Api, NetCall, NetSession};
use ppo_http::undici::Redirect;
use ppo_http::{Signal, Trust};
use serde_json::{json, Value};
use std::time::Duration;

async fn run(session: &NetSession, api: Api, call: &Value, base: u16, secure: bool) -> Value {
    let url = format!("{}://127.0.0.1:{}{}", if secure { "https" } else { "http" }, base + call["port"].as_u64().unwrap_or(0) as u16, call["path"].as_str().unwrap());
    let net_call = NetCall {
        method: call["method"].as_str().map(str::to_owned),
        headers: call["headers"].as_array().map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect()).unwrap_or_default(),
        body: call["body"].as_str().map(|b| if call["bodyKind"] == "bytes" { from_latin1(b) } else { b.as_bytes().to_vec() }),
        redirect: match call["redirect"].as_str() {
            Some("manual") => Redirect::Manual,
            Some("error") => Redirect::Error,
            _ => Redirect::Follow,
        },
        signal: call["timeoutMs"].as_u64().map(Signal::timeout),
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
    match (api, outcome) {
        (Api::Fetch, Err(err)) => json!({ "error": describe(&err) }),
        (Api::Request, Err(err)) => json!({ "error": describe(&err), "events": events }),
        (_, Ok(None)) => {
            let mut events = events;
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
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn golden_electron_net() {
    let golden: Value = serde_json::from_str(include_str!("golden/electron_net.json")).unwrap();
    let base = free_ports(19250, 3).await;
    let (cert, key) = test_certificate();
    let user_agent = golden["userAgent"].as_str().unwrap();
    let locale = golden["locale"].as_str().unwrap();
    let default_session = NetSession::new(user_agent, locale, Trust::System { extra: vec![cert.clone()] });
    let updater_session = NetSession::new(user_agent, locale, Trust::System { extra: vec![cert.clone()] });
    let mut failures = Vec::new();
    for case in golden["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let secure = case["tls"] == true;
        let server = RawServer::listen(&[base, base + 1], secure.then(|| (cert.clone(), key.clone_key()))).await;
        let answers = case["answers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                let mut a = Answer::from_json(a);
                a.raw = from_latin1(&latin1(&a.raw).replace("PORT0", &base.to_string()).replace("PORT1", &(base + 1).to_string()));
                a
            })
            .collect();
        server.start(answers);
        let mut results = Vec::new();
        for call in case["calls"].as_array().unwrap() {
            if let Some(ms) = call["waitMs"].as_u64() {
                tokio::time::sleep(Duration::from_millis(ms)).await;
            }
            let (api, session) = if call["api"] == "fetch" { (Api::Fetch, &default_session) } else { (Api::Request, &updater_session) };
            results.push(run(session, api, call, base, secure).await);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        let requests: Vec<Value> = server.recorded().iter().map(|(conn, port, bytes)| json!({ "conn": conn, "port": port, "bytes": latin1(bytes) })).collect();
        let alpn = server.alpn();
        server.close().await;
        let got: Value = serde_json::from_str(&masked(&json!({ "requests": requests, "results": results }).to_string(), base)).unwrap();
        if got["requests"] != case["requests"] {
            failures.push(format!("{name}: requests\n  got  {}\n  want {}", got["requests"], case["requests"]));
        }
        if got["results"] != case["results"] {
            failures.push(format!("{name}: results\n  got  {}\n  want {}", got["results"], case["results"]));
        }
        if secure {
            // Chromium offers h2 too; this client offers http/1.1 only (PORT_NOTES.md, "Deviations").
            let want: Vec<Value> = case["alpn"].as_array().unwrap().clone();
            assert!(want.iter().all(|a| *a == json!(["h2", "http/1.1"])), "{name}: {want:?}");
            assert!(alpn.iter().all(|a| a.as_deref() == Some(&["http/1.1".to_owned()][..])), "{name}: {alpn:?}");
        }
    }
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), golden["cases"].as_array().unwrap().len(), failures.join("\n"));
}
