//! tests/golden/wire.json, recorded reference data: server_api.rs and ws_client.rs over many inputs.

use ppo_common::testing::loopback::checked_again_when_held_up;
use ppo_brawlback::server_api::*;
use ppo_brawlback::ws_client::*;
use ppo_settings::js_value::JsValue;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn golden() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/wire.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn attempt<T: Into<Value>>(r: Result<T, ServerApiError>) -> Value {
    match r {
        Ok(v) => json!({"ok": v.into()}),
        Err(e) => json!({"error": e.message()}),
    }
}

fn account_json(a: &ppo_brawlback::types::BrawlbackAccount) -> Value {
    json!({"id": a.id, "username": a.username, "displayName": a.display_name, "avatarUrl": a.avatar_url})
}

#[test]
fn addresses_and_accounts_as_recorded() {
    let g = golden();
    for case in g["httpBase"].as_array().unwrap() {
        let url = case["url"].as_str().unwrap();
        ppo_common::assert_json_eq!(attempt(http_base(url)), case["base"], "{url}");
        ppo_common::assert_json_eq!(attempt(is_local_server(url)), case["local"], "{url}");
    }
    for case in g["accounts"].as_array().unwrap() {
        let value = JsValue::from_wire(&case["value"]);
        let got = match account_from(&value) {
            Ok(a) => json!({"ok": account_json(&a)}),
            Err(e) => json!({"error": e.message()}),
        };
        ppo_common::assert_json_eq!(got, case["account"], "{}", case["value"]);
    }
}

#[test]
fn frames_as_recorded() {
    let g = golden();
    for case in g["encode"].as_array().unwrap() {
        let n = case["length"].as_u64().unwrap() as usize;
        let frame = encode_frame(case["opcode"].as_u64().unwrap() as u8, &vec![0x62; n], false);
        let head = if n < 126 { 2 } else if n < 65536 { 4 } else { 10 };
        assert_eq!(hex::encode(&frame[..head]), case["head"].as_str().unwrap());
        assert_eq!(frame.len(), head + n);
    }
    for case in g["decode"].as_array().unwrap() {
        let bytes = hex::decode(case["hex"].as_str().unwrap()).unwrap();
        let got = match decode_frames(&bytes, case["max"].as_u64().unwrap() as usize) {
            Ok((frames, rest)) => json!({
                "frames": frames.iter().map(|f| json!({"fin": f.fin, "opcode": f.opcode, "payload": hex::encode(&f.payload)})).collect::<Vec<_>>(),
                "rest": rest,
                "error": null,
            }),
            Err(e) => json!({"frames": null, "rest": null, "error": e}),
        };
        let mut wanted = case.clone();
        wanted.as_object_mut().unwrap().shift_remove("hex");
        wanted.as_object_mut().unwrap().shift_remove("max");
        ppo_common::assert_json_eq!(got, wanted, "{}", case["hex"]);
    }
}

/// A stand-in fetch answering one scripted answer and noting the requests.
struct StandIn {
    answer: Value,
    requests: Mutex<Vec<Value>>,
}

impl HttpFetch for StandIn {
    fn fetch(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, String>> {
        self.requests.lock().unwrap().push(json!({
            "url": request.url,
            "method": request.method,
            "headers": request.headers.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>(),
            "body": request.body,
            "timeout": request.timeout_ms.is_some(),
        }));
        let answer = self.answer.clone();
        Box::pin(async move {
            if let Some(thrown) = answer["throws"].as_str() {
                return Err(thrown.to_owned());
            }
            let status = answer["status"].as_u64().unwrap() as u16;
            if answer["bodyThrows"] == true {
                return Ok(HttpResponse { status, body: Err("terminated".into()) });
            }
            Ok(HttpResponse { status, body: Ok(answer["body"].as_str().unwrap_or("").as_bytes().to_vec()) })
        })
    }
}

fn error_json(e: &ServerApiError) -> Value {
    let (class, why) = match e {
        ServerApiError::Error(_) => ("Error", Value::Null),
        ServerApiError::SignedOut(_) => ("BrawlbackSignedOut", Value::Null),
        ServerApiError::NoAnswer { why } => ("BrawlbackNoAnswer", json!(why)),
        ServerApiError::Fetch(_) => ("TypeError", Value::Null),
    };
    json!({"error": e.message(), "class": class, "why": why})
}

#[tokio::test]
async fn server_calls_as_recorded() {
    for case in golden()["server"].as_array().unwrap() {
        let server = case["server"].as_str().unwrap();
        let fetch = StandIn { answer: case["answer"].clone(), requests: Mutex::new(Vec::new()) };
        let api = BrawlbackServerApi::new(server, &fetch, server.contains("9000").then_some("UA/1")).unwrap();
        let session = |s: BrawlbackSession| json!({"ok": {"token": s.token, "account": account_json(&s.account)}});
        let result = match case["call"].as_str().unwrap() {
            "createSession" => api.create_session("co\"de\u{2028}", "verifier").await.map(session),
            "createTestSession" => api.create_test_session(2.0, None).await.map(session),
            "createTestSessionNamed" => api.create_test_session(1.5, Some("N\u{e4}me")).await.map(session),
            "createTestSessionEmptyName" => api.create_test_session(3.0, Some("")).await.map(session),
            "profile" => api.profile("tok").await.map(|a| json!({"ok": account_json(&a)})),
            "deleteSession" => api.delete_session("tok").await.map(|()| json!({"ok": "undefined"})),
            "socketUrl" => api.socket_url("tok").await.map(|u| json!({"ok": u})),
            other => panic!("{other}"),
        };
        let result = result.unwrap_or_else(|e| error_json(&e));
        let label = format!("{server} {} {}", case["call"], case["answer"]);
        ppo_common::assert_json_eq!(Value::Array(fetch.requests.into_inner().unwrap()), case["requests"], "{label}");
        ppo_common::assert_json_eq!(result, case["result"], "{label}");
    }
}

/// The stand-in WebSocket server of the recorded scenarios, for one scenario.
async fn ws_run(s: &Value) -> Value {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Arc::new(Mutex::new(Vec::<Value>::new()));
    let request = Arc::new(Mutex::new(String::new()));
    let ended = Arc::new(Mutex::new(false));
    let scenario = s.clone();
    let (g, r, e) = (got.clone(), request.clone(), ended.clone());
    let server = tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else { return };
        let mut buffer = Vec::new();
        let mut upgraded = false;
        let mut piece = vec![0u8; 65536];
        loop {
            let n = match socket.read(&mut piece).await {
                Ok(0) | Err(_) => {
                    *e.lock().unwrap() = upgraded && scenario["answer"] == "upgrade" && scenario["thenDrop"] != true;
                    let _ = socket.shutdown().await;
                    return;
                }
                Ok(n) => n,
            };
            buffer.extend_from_slice(&piece[..n]);
            if !upgraded {
                let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
                let text: String = buffer[..end + 4].iter().map(|b| *b as char).collect();
                buffer.drain(..end + 4);
                upgraded = true;
                let key = text.split("Sec-WebSocket-Key: ").nth(1).and_then(|t| t.split("\r\n").next()).unwrap_or("").to_owned();
                *r.lock().unwrap() = text.replacen(&key, "<key>", 1).replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>");
                use base64::Engine;
                use sha1::Digest;
                let accept = base64::engine::general_purpose::STANDARD.encode(sha1::Sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes()));
                match scenario["answer"].as_str().unwrap() {
                    "silent" => continue,
                    "none" => return,
                    "404" => {
                        socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await.unwrap();
                        continue;
                    }
                    answer => {
                        let accept = if answer == "bad-accept" { format!("x{accept}") } else { accept };
                        let mut head = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").into_bytes();
                        head.extend(hex::decode(scenario["head"].as_str().unwrap_or("")).unwrap());
                        let _ = socket.write_all(&head).await;
                    }
                }
            }
            let (frames, rest) = decode_frames(&buffer, MAX_MESSAGE_BYTES).unwrap();
            buffer.drain(..buffer.len() - rest);
            for frame in frames {
                g.lock().unwrap().push(json!({"fin": frame.fin, "opcode": frame.opcode, "payload": hex::encode(&frame.payload)}));
                if frame.opcode == 1 && frame.payload == b"hello" {
                    if let Some(after) = scenario["afterHello"].as_str() {
                        let _ = socket.write_all(&hex::decode(after).unwrap()).await;
                    }
                    if scenario["thenDrop"] == true {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        return;
                    }
                }
            }
        }
    });
    let mut url = s["url"].as_str().map_or_else(|| format!("ws://127.0.0.1:{port}{}", s["path"].as_str().unwrap_or("/v1/ws")), str::to_owned);
    if url.contains("<port>") {
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let free_port = free.local_addr().unwrap().port();
        drop(free);
        url = url.replace("<port>", &free_port.to_string());
    }
    let messages = Arc::new(Mutex::new(Vec::<String>::new()));
    let closes = Arc::new(Mutex::new(Vec::<String>::new()));
    let (m, c) = (messages.clone(), closes.clone());
    let handlers = WsHandlers {
        on_message: Arc::new(move |text| m.lock().unwrap().push(text)),
        on_close: Arc::new(move |reason| c.lock().unwrap().push(reason)),
    };
    let opened = match open_web_socket(&url, handlers, s["timeoutMs"].as_u64()).await {
        Ok(ws) => {
            let sent = ws.send("hello");
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            if closes.lock().unwrap().is_empty() {
                ws.close();
            }
            let after = ws.send("late");
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            json!({"ok": true, "sent": sent, "sendAfter": after})
        }
        Err(err) => {
            let re = regex_lite_port(&err);
            json!({"error": re})
        }
    };
    server.abort();
    let request = request.lock().unwrap().clone();
    let got = got.lock().unwrap().clone();
    let ended = *ended.lock().unwrap();
    let messages = messages.lock().unwrap().clone();
    let closes = closes.lock().unwrap().clone();
    json!({"name": s["name"], "opened": opened, "request": request, "got": got, "ended": ended, "messages": messages, "closes": closes})
}

/// `.replace(/127\.0\.0\.1:\d+/, "127.0.0.1:<port>")`.
fn regex_lite_port(text: &str) -> String {
    let Some(at) = text.find("127.0.0.1:") else { return text.to_owned() };
    let digits_from = at + "127.0.0.1:".len();
    let digits = text[digits_from..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return text.to_owned();
    }
    format!("{}127.0.0.1:<port>{}", &text[..at], &text[digits_from + digits..])
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn web_socket_as_recorded() {
    for case in golden()["ws"].as_array().unwrap() {
        let mut wanted = case.clone();
        let scenario = wanted.as_object_mut().unwrap().shift_remove("scenario").unwrap();
        // Over TCP, as the WebSocket client (Node's http) connects: a scenario is run again only
        // when connections to 127.0.0.1 did not get through while it ran.
        let what = format!("web_socket_as_recorded: {}", case["name"]);
        let got = checked_again_when_held_up(&what, || ws_run(&scenario), |got| ppo_common::testing::json_difference(got, &wanted)).await;
        ppo_common::assert_json_eq!(got, wanted, "{}", case["name"]);
    }
}
