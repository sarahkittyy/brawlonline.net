//! The tests' raw server: tests/golden/_raw_server.ts in Rust. It records every request's bytes as they
//! arrive (by connection and port) and the ALPN protocols offered over TLS, and answers with the scripted
//! bytes. The TLS certificate is made here, fresh for each run.
#![allow(dead_code)]

use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_ASN1_SIGNING};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::Value;

pub mod h2_server;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    let n = content.len();
    let mut out = vec![tag];
    if n < 0x80 {
        out.push(n as u8);
    } else if n < 0x100 {
        out.extend([0x81, n as u8]);
    } else {
        out.extend([0x82, (n >> 8) as u8, n as u8]);
    }
    out.extend_from_slice(content);
    out
}

fn seq(items: &[&[u8]]) -> Vec<u8> {
    der(0x30, &items.concat())
}

/// The day `days` after 1970-01-01 as an X.509 UTCTime at midnight (`YYMMDD000000Z`).
fn utc_time(days: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{:02}{month:02}{day:02}000000Z", year % 100)
}

/// A self-signed P-256 certificate for 127.0.0.1 and its key.
pub fn test_certificate() -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).unwrap();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, pkcs8.as_ref(), &rng).unwrap();
    // OIDs: ecdsa-with-SHA256, commonName, subjectAltName, id-ecPublicKey, prime256v1.
    let algorithm = seq(&[&der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02])]);
    let name = seq(&[&der(0x31, &seq(&[&der(0x06, &[0x55, 0x04, 0x03]), &der(0x0c, b"127.0.0.1")]))]);
    let san = seq(&[&der(0x06, &[0x55, 0x1d, 0x11]), &der(0x04, &seq(&[&der(0x87, &[127, 0, 0, 1])]))]);
    let mut bits = vec![0u8];
    bits.extend_from_slice(pair.public_key().as_ref());
    let spki = seq(&[
        &seq(&[&der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]), &der(0x06, &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07])]),
        &der(0x03, &bits),
    ]);
    // extKeyUsage serverAuth, and valid from a day ago for 800 days: macOS takes a TLS server's
    // certificate only with both (Apple's rules apply to a root the program adds too), and refused
    // the one of ten years without a key usage with ERR_CERT_AUTHORITY_INVALID.
    let eku = seq(&[&der(0x06, &[0x55, 0x1d, 0x25]), &der(0x04, &seq(&[&der(0x06, &[0x2b, 0x06, 0x01, 0x05, 0x05, 0x07, 0x03, 0x01])]))]);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 / 86_400;
    let tbs = seq(&[
        &der(0xa0, &der(0x02, &[2])),
        &der(0x02, &[1]),
        &algorithm,
        &name,
        &seq(&[&der(0x17, utc_time(now - 1).as_bytes()), &der(0x17, utc_time(now + 799).as_bytes())]),
        &name,
        &spki,
        &der(0xa3, &seq(&[&san, &eku])),
    ]);
    let signature = pair.sign(&rng, &tbs).unwrap();
    let mut sig_bits = vec![0u8];
    sig_bits.extend_from_slice(signature.as_ref());
    let cert = seq(&[&tbs, &algorithm, &der(0x03, &sig_bits)]);
    (CertificateDer::from(cert), PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(pkcs8.as_ref().to_vec())))
}

#[derive(Clone, Debug)]
pub struct Answer {
    pub raw: Vec<u8>,
    pub then: String,
    pub pause_ms: u64,
}

impl Answer {
    pub fn from_json(v: &Value) -> Answer {
        Answer {
            raw: v["raw"].as_str().unwrap_or("").chars().map(|c| c as u32 as u8).collect(),
            then: v["then"].as_str().unwrap_or("close").to_owned(),
            pause_ms: v["pauseMs"].as_u64().unwrap_or(0),
        }
    }
}

#[derive(Default)]
struct State {
    answers: VecDeque<Answer>,
    recorded: Vec<(usize, usize, Vec<u8>)>,
    alpn: Vec<Option<Vec<String>>>,
    conns: usize,
    /// Bytes read from the clients (a TLS ClientHello counts as one): 0 when nothing reached the server.
    seen: usize,
    tasks: Vec<JoinHandle<()>>,
}

pub struct RawServer {
    state: Arc<Mutex<State>>,
    listeners: Vec<JoinHandle<()>>,
}

fn request_end(buf: &[u8]) -> Option<usize> {
    let head_end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let lines: Vec<&str> = head.split("\r\n").skip(1).collect();
    let value = |name: &str| -> Vec<String> {
        lines.iter().filter(|l| l.to_ascii_lowercase().starts_with(&format!("{name}:"))).map(|l| l[name.len() + 1..].trim().to_owned()).collect()
    };
    let mut at = head_end + 4;
    if value("transfer-encoding").iter().any(|v| v.to_ascii_lowercase().contains("chunked")) {
        loop {
            let line_end = at + buf[at..].windows(2).position(|w| w == b"\r\n")?;
            let size = usize::from_str_radix(std::str::from_utf8(&buf[at..line_end]).ok()?.trim(), 16).ok()?;
            at = line_end + 2;
            if size == 0 {
                loop {
                    let end = at + buf[at..].windows(2).position(|w| w == b"\r\n")?;
                    let empty = end == at;
                    at = end + 2;
                    if empty {
                        return Some(at);
                    }
                }
            }
            at += size + 2;
            if at > buf.len() {
                return None;
            }
        }
    }
    let length: usize = value("content-length").first().and_then(|v| v.parse().ok()).unwrap_or(0);
    (buf.len() >= at + length).then_some(at + length)
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(mut socket: S, conn: usize, port: usize, state: Arc<Mutex<State>>) {
    let mut buf = Vec::new();
    let mut piece = [0u8; 16384];
    loop {
        let n = match socket.read(&mut piece).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        state.lock().unwrap().seen += n;
        buf.extend_from_slice(&piece[..n]);
        while let Some(end) = request_end(&buf) {
            let bytes: Vec<u8> = buf.drain(..end).collect();
            let answer = {
                let mut state = state.lock().unwrap();
                state.recorded.push((conn, port, bytes));
                state.answers.pop_front()
            };
            let answer = answer.unwrap_or(Answer { raw: b"HTTP/1.1 599 No Answer Scripted\r\nContent-Length: 0\r\n\r\n".to_vec(), then: "close".into(), pause_ms: 0 });
            match answer.then.as_str() {
                "hang" => continue,
                "destroy" => return,
                _ => {}
            }
            if answer.pause_ms > 0 {
                let cut = answer.raw.windows(4).position(|w| w == b"\r\n\r\n").map_or(answer.raw.len(), |at| at + 4);
                let _ = socket.write_all(&answer.raw[..cut]).await;
                let _ = socket.flush().await;
                tokio::time::sleep(Duration::from_millis(answer.pause_ms)).await;
                let _ = socket.write_all(&answer.raw[cut..]).await;
            } else {
                let _ = socket.write_all(&answer.raw).await;
            }
            let _ = socket.flush().await;
            if answer.then == "close" {
                let _ = socket.shutdown().await;
                // The other side reads to the end and closes.
                let _ = tokio::time::timeout(Duration::from_secs(5), async { while matches!(socket.read(&mut piece).await, Ok(n) if n > 0) {} }).await;
                return;
            }
        }
    }
}

/// The first port from `from` at which `count` ports in a row can be listened on.
pub async fn free_ports(from: u16, count: u16) -> u16 {
    let mut port = from;
    loop {
        let mut held = Vec::new();
        for i in 0..count {
            match TcpListener::bind(("127.0.0.1", port + i)).await {
                Ok(l) => held.push(l),
                Err(_) => break,
            }
        }
        if held.len() == count as usize {
            return port;
        }
        port += count;
        assert!(port < from + 200, "no free ports from {from}");
    }
}

impl RawServer {
    pub async fn listen(ports: &[u16], tls: Option<(CertificateDer<'static>, PrivateKeyDer<'static>)>) -> RawServer {
        Self::listen_alpn(ports, tls, true).await
    }

    /// `alpn`: false for a TLS server that answers no ALPN at all (and records none).
    pub async fn listen_alpn(ports: &[u16], tls: Option<(CertificateDer<'static>, PrivateKeyDer<'static>)>, alpn: bool) -> RawServer {
        let state = Arc::new(Mutex::new(State::default()));
        let mut listeners = Vec::new();
        let config = tls.map(|(cert, key)| {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let mut config = rustls::ServerConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert], key)
                .unwrap();
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            Arc::new(config)
        });
        for (index, port) in ports.iter().enumerate() {
            let mut listener = None;
            for _ in 0..50 {
                match TcpListener::bind(("127.0.0.1", *port)).await {
                    Ok(l) => {
                        listener = Some(l);
                        break;
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
            let listener = listener.expect("the test port");
            ppo_http::testing::warm(&listener).await;
            let state = state.clone();
            let config = config.clone();
            listeners.push(tokio::spawn(async move {
                loop {
                    let Ok((tcp, _)) = listener.accept().await else { return };
                    let state2 = state.clone();
                    let config = config.clone();
                    let task = tokio::spawn(async move {
                        match config {
                            None => {
                                let conn = {
                                    let mut s = state2.lock().unwrap();
                                    s.conns += 1;
                                    s.conns - 1
                                };
                                serve(tcp, conn, index, state2).await
                            }
                            Some(config) => {
                                let acceptor = tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp);
                                let Ok(start) = acceptor.await else { return };
                                state2.lock().unwrap().seen += 1;
                                let offered: Option<Vec<String>> = start.client_hello().alpn().map(|list| list.map(|p| String::from_utf8_lossy(p).into_owned()).collect());
                                let mut config = (*config).clone();
                                if !alpn || !offered.as_ref().is_some_and(|o| o.iter().any(|p| p == "http/1.1")) {
                                    config.alpn_protocols.clear();
                                }
                                let Ok(stream) = start.into_stream(Arc::new(config)).await else { return };
                                let conn = {
                                    let mut s = state2.lock().unwrap();
                                    if alpn {
                                        s.alpn.push(offered);
                                    }
                                    s.conns += 1;
                                    s.conns - 1
                                };
                                serve(stream, conn, index, state2).await
                            }
                        }
                    });
                    state.lock().unwrap().tasks.push(task);
                }
            }));
        }
        RawServer { state, listeners }
    }

    pub fn start(&self, answers: Vec<Answer>) {
        let mut state = self.state.lock().unwrap();
        state.answers = answers.into();
        state.recorded.clear();
        state.alpn.clear();
        state.conns = 0;
        state.seen = 0;
    }

    /// How many bytes reached the server since `start` (a TLS ClientHello counts as one).
    pub fn seen(&self) -> usize {
        self.state.lock().unwrap().seen
    }

    /// Each request: (connection, port index, bytes).
    pub fn recorded(&self) -> Vec<(usize, usize, Vec<u8>)> {
        self.state.lock().unwrap().recorded.clone()
    }

    pub fn alpn(&self) -> Vec<Option<Vec<String>>> {
        self.state.lock().unwrap().alpn.clone()
    }

    pub async fn end_all(&self) {
        for task in self.state.lock().unwrap().tasks.drain(..) {
            task.abort();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    pub async fn close(self) {
        self.end_all().await;
        for listener in &self.listeners {
            listener.abort();
        }
        for listener in self.listeners {
            let _ = listener.await;
        }
    }
}

pub fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

pub fn from_latin1(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u32 as u8).collect()
}

/// An error as the golden files describe it.
pub fn describe(err: &ppo_http::HttpError) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("name".into(), Value::from(err.name.clone()));
    out.insert("message".into(), Value::from(err.message.clone()));
    match &err.code {
        Some(ppo_http::Code::Text(code)) => {
            out.insert("code".into(), Value::from(code.clone()));
        }
        Some(ppo_http::Code::Number(n)) => {
            out.insert("code".into(), Value::from(*n));
        }
        None => {}
    }
    if let Some(cause) = &err.cause {
        out.insert("cause".into(), describe(cause));
    }
    Value::Object(out)
}

/// The errors a connection to 127.0.0.1 gets on this PC when the system holds it up (PORTING.md): for
/// stretches of seconds to minutes, every program's connections there time out or are reset (a Node
/// process with its own listener, run beside these tests, failed to connect at the same times).
const HELD_UP_CODES: &[&str] = &["ETIMEDOUT", "ECONNRESET", "UND_ERR_CONNECT_TIMEOUT"];
const HELD_UP_NET: &[&str] = &["net::ERR_CONNECTION_TIMED_OUT", "net::ERR_TIMED_OUT", "net::ERR_CONNECTION_RESET", "net::ERR_CONNECTION_CLOSED"];

/// Whether an error as `describe` writes it is, or is caused by, one of those.
fn held_up_error(err: &Value) -> bool {
    err["code"].as_str().is_some_and(|code| HELD_UP_CODES.contains(&code))
        || err["message"].as_str().is_some_and(|message| HELD_UP_NET.contains(&message))
        || (err.get("cause").is_some() && held_up_error(&err["cause"]))
}

/// Whether a case's run differs from its golden case only because its connections were held up: what reached
/// the servers is nothing at all (`seen` is 0) or exactly the first part of what the golden case recorded
/// (`record`, the requests or frames, a strict prefix of `want_record`: a later connection never got
/// through), and every result that differs is such an error (or a call that never ended, `{"hung": true}`).
/// Any other difference, or a record that differs in what did arrive, is a real one.
pub fn held_up(seen: usize, record: &Value, want_record: &Value, got: &Value, want: &Value) -> bool {
    let (Some(got), Some(want)) = (got.as_array(), want.as_array()) else {
        return false;
    };
    let prefix = match (record.as_array(), want_record.as_array()) {
        (Some(r), Some(w)) => r.len() < w.len() && w[..r.len()].iter().zip(r).all(|(a, b)| same_json(a, b)),
        _ => false,
    };
    let differs = |(g, w): (&Value, &Value)| !same_json(g, w);
    let explained = |(g, w): (&Value, &Value)| same_json(g, w) || g["hung"] == true || g.get("error").is_some_and(held_up_error);
    (seen == 0 || prefix) && got.len() == want.len() && got.iter().zip(want).any(differs) && got.iter().zip(want).all(explained)
}

/// The pauses before a held-up case is run again (the stretches seen lasted up to about four minutes).
pub const RETRY_PAUSES: [Duration; 5] = [Duration::from_secs(5), Duration::from_secs(15), Duration::from_secs(30), Duration::from_secs(60), Duration::from_secs(120)];

/// One run of a case: the bytes that reached its servers, its record (requests or frames) and results as
/// the golden file has them, and its differences from the golden case.
pub struct Attempt {
    pub seen: usize,
    pub record: Value,
    pub results: Value,
    pub failures: Vec<String>,
}

/// Waits (at most 5 s) until `count()` reaches `want`: what a client wrote last can reach the server a moment
/// after the call ended on a loaded PC. A record that never gets there is compared as it is.
pub async fn settle(want: usize, count: impl Fn() -> usize) {
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    while count() < want && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The cases that were run again, for the line each test prints.
#[derive(Default)]
pub struct Retried(Vec<String>);

impl Retried {
    /// Runs `attempt` until it has no differences, or its differences are not `held_up`, or the pauses are
    /// used up; gives the last attempt's differences.
    pub async fn run<F, Fut>(&mut self, name: &str, want_record: &Value, want_results: &Value, mut attempt: F) -> Vec<String>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Attempt>,
    {
        let mut tries = 0;
        loop {
            let Attempt { seen, record, results, failures } = attempt().await;
            if failures.is_empty() || tries == RETRY_PAUSES.len() || !held_up(seen, &record, want_record, &results, want_results) {
                if tries > 0 {
                    self.0.push(format!("{name} ({tries} {})", if tries == 1 { "time" } else { "times" }));
                }
                return failures;
            }
            println!("{name}: its connections were held up before reaching the server; running it again in {:?}", RETRY_PAUSES[tries]);
            tokio::time::sleep(RETRY_PAUSES[tries]).await;
            tries += 1;
        }
    }

    /// The line the test prints: how many cases were run again, and which.
    pub fn report(&self, test: &str) -> String {
        let warmed = match ppo_http::testing::warm_retries() {
            0 => String::new(),
            n => format!("; {n} first connections to a new listener did not get through and were made again"),
        };
        match self.0.len() {
            0 => format!("{test}: no case was run again{warmed}"),
            n => format!("{test}: {n} {} run again because connections to 127.0.0.1 were held up: {}{warmed}", if n == 1 { "case was" } else { "cases were" }, self.0.join(", ")),
        }
    }
}

/// `text` with each of the ports written as `<pN>`.
pub fn masked(text: &str, base: u16) -> String {
    let mut out = text.to_owned();
    for i in 0..3u16 {
        out = out.replace(&(base + i).to_string(), &format!("<p{i}>"));
    }
    out
}

/// Equal as JSON values with every object's keys in the same order, at every depth (serde_json's
/// `==` compares objects without their order, which the page and the servers see). A copy of
/// `ppo_common::testing::same_json`, which this crate cannot use (ppo-common is built on it).
pub fn same_json(got: &Value, want: &Value) -> bool {
    match (got, want) {
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().zip(b).all(|((ka, va), (kb, vb))| ka == kb && same_json(va, vb)),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same_json(x, y)),
        (Value::Number(a), Value::Number(b)) => a == b && a.to_string() == b.to_string(),
        _ => got == want,
    }
}
