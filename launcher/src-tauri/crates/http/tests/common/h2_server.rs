//! tests/golden/_h2_server.ts in Rust: a TLS server on 127.0.0.1 that picks h2 through ALPN and records every
//! frame a client sends, decoded the same way (its own HPACK decoder, with what each field's representation
//! was), and answers each request (a stream whose END_STREAM has come) with the case's next scripted answer. A
//! connection on which h2 was not picked is served as HTTP/1.1 from the same answers (`raw`).

use super::request_end;
use ppo_http::huffman::CODES;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const STATIC: [(&str, &str); 61] = [
    (":authority", ""), (":method", "GET"), (":method", "POST"), (":path", "/"), (":path", "/index.html"),
    (":scheme", "http"), (":scheme", "https"), (":status", "200"), (":status", "204"), (":status", "206"),
    (":status", "304"), (":status", "400"), (":status", "404"), (":status", "500"), ("accept-charset", ""),
    ("accept-encoding", "gzip, deflate"), ("accept-language", ""), ("accept-ranges", ""), ("accept", ""),
    ("access-control-allow-origin", ""), ("age", ""), ("allow", ""), ("authorization", ""), ("cache-control", ""),
    ("content-disposition", ""), ("content-encoding", ""), ("content-language", ""), ("content-length", ""),
    ("content-location", ""), ("content-range", ""), ("content-type", ""), ("cookie", ""), ("date", ""),
    ("etag", ""), ("expect", ""), ("expires", ""), ("from", ""), ("host", ""), ("if-match", ""),
    ("if-modified-since", ""), ("if-none-match", ""), ("if-range", ""), ("if-unmodified-since", ""),
    ("last-modified", ""), ("link", ""), ("location", ""), ("max-forwards", ""), ("proxy-authenticate", ""),
    ("proxy-authorization", ""), ("range", ""), ("referer", ""), ("refresh", ""), ("retry-after", ""),
    ("server", ""), ("set-cookie", ""), ("strict-transport-security", ""), ("transfer-encoding", ""),
    ("user-agent", ""), ("vary", ""), ("via", ""), ("www-authenticate", ""),
];

const TYPES: [&str; 10] = ["DATA", "HEADERS", "PRIORITY", "RST_STREAM", "SETTINGS", "PUSH_PROMISE", "PING", "GOAWAY", "WINDOW_UPDATE", "CONTINUATION"];
pub const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn huffman_decode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let (mut code, mut bits) = (0u32, 0u8);
    for byte in bytes {
        for i in (0..8).rev() {
            code = (code << 1) | ((byte >> i) & 1) as u32;
            bits += 1;
            if let Some(symbol) = CODES.iter().position(|&(b, c)| b == bits && c == code) {
                assert!(symbol != 256, "EOS in a Huffman string");
                out.push(symbol as u8);
                code = 0;
                bits = 0;
            }
        }
    }
    assert!(bits <= 7 && code == (1u32 << bits) - 1, "bad Huffman padding");
    out
}

/// An HPACK decoder that also says how each field was sent.
struct Hpack {
    dynamic: VecDeque<(String, String)>,
    size: usize,
    max: usize,
}

impl Hpack {
    fn entry(&self, index: usize) -> (String, String) {
        if (1..=61).contains(&index) {
            let (n, v) = STATIC[index - 1];
            return (n.to_owned(), v.to_owned());
        }
        self.dynamic[index - 62].clone()
    }

    fn evict(&mut self) {
        while self.size > self.max {
            let (n, v) = self.dynamic.pop_back().unwrap();
            self.size -= n.len() + v.len() + 32;
        }
    }

    fn decode(&mut self, block: &[u8]) -> (Vec<(String, String)>, Vec<String>) {
        let mut out = Vec::new();
        let mut kinds = Vec::new();
        let mut at = 0;
        let integer = |at: &mut usize, prefix: u32| -> usize {
            let mask = (1usize << prefix) - 1;
            let mut value = block[*at] as usize & mask;
            *at += 1;
            if value < mask {
                return value;
            }
            let mut shift = 0;
            loop {
                let byte = block[*at];
                *at += 1;
                value += ((byte & 0x7f) as usize) << shift;
                shift += 7;
                if byte & 0x80 == 0 {
                    return value;
                }
            }
        };
        let string = |at: &mut usize| -> String {
            let huffman = block[*at] & 0x80 != 0;
            let length = integer(at, 7);
            let raw = &block[*at..*at + length];
            *at += length;
            latin1(&if huffman { huffman_decode(raw) } else { raw.to_vec() })
        };
        while at < block.len() {
            let first = block[at];
            if first & 0x80 != 0 {
                let index = integer(&mut at, 7);
                out.push(self.entry(index));
                kinds.push("indexed".to_owned());
            } else if first & 0x40 != 0 {
                let index = integer(&mut at, 6);
                let name = if index == 0 { string(&mut at) } else { self.entry(index).0 };
                let value = string(&mut at);
                self.size += name.len() + value.len() + 32;
                self.dynamic.push_front((name.clone(), value.clone()));
                self.evict();
                out.push((name, value));
                kinds.push("literal-indexed".to_owned());
            } else if first & 0x20 != 0 {
                self.max = integer(&mut at, 5);
                self.evict();
                kinds.push(format!("table-size {}", self.max));
            } else {
                let never = first & 0x10 != 0;
                let index = integer(&mut at, 4);
                let name = if index == 0 { string(&mut at) } else { self.entry(index).0 };
                let value = string(&mut at);
                out.push((name, value));
                kinds.push(if never { "never" } else { "literal" }.to_owned());
            }
        }
        (out, kinds)
    }
}

fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let n = payload.len();
    let mut out = vec![(n >> 16) as u8, (n >> 8) as u8, n as u8, kind, flags];
    out.extend_from_slice(&stream.to_be_bytes());
    out.extend_from_slice(payload);
    out
}

fn hpack_string(out: &mut Vec<u8>, text: &str) {
    let bytes: Vec<u8> = text.chars().map(|c| c as u32 as u8).collect();
    hpack_integer(out, bytes.len(), 7, 0);
    out.extend_from_slice(&bytes);
}

fn hpack_integer(out: &mut Vec<u8>, value: usize, prefix: u32, high: u8) {
    let mask = (1usize << prefix) - 1;
    if value < mask {
        out.push(high | value as u8);
        return;
    }
    out.push(high | mask as u8);
    let mut rest = value - mask;
    while rest >= 128 {
        out.push((rest % 128) as u8 | 0x80);
        rest /= 128;
    }
    out.push(rest as u8);
}

/// The server's header blocks: literal fields without indexing, no Huffman (`:status` by its name's index).
fn encode_headers(fields: &[(String, String)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, value) in fields {
        if name == ":status" {
            out.push(0x08);
        } else {
            out.push(0x00);
            hpack_string(&mut out, name);
        }
        hpack_string(&mut out, value);
    }
    out
}

#[derive(Default)]
struct State {
    answers: VecDeque<Value>,
    frames: Vec<Value>,
    alpn: Vec<Vec<String>>,
    conns: usize,
    /// ClientHellos received: 0 when nothing reached the server (every frame comes after one).
    seen: usize,
    tasks: Vec<JoinHandle<()>>,
}

pub struct H2Server {
    state: Arc<Mutex<State>>,
    listeners: Vec<JoinHandle<()>>,
}

fn pairs(value: &Value) -> Vec<(String, String)> {
    value.as_array().map(|a| a.iter().map(|p| (p[0].as_str().unwrap().to_owned(), p[1].as_str().unwrap().to_owned())).collect()).unwrap_or_default()
}

fn bytes_of(value: &Value) -> Vec<u8> {
    value.as_str().unwrap_or("").chars().map(|c| c as u32 as u8).collect()
}

/// What the answer to `stream` writes; None: the connection is to be destroyed.
fn answer_bytes(answer: &Value, stream: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    if answer["hang"] == true {
        return Some(out);
    }
    if answer["destroy"] == true {
        return None;
    }
    if answer["raw"].is_string() {
        return Some(bytes_of(&answer["raw"]));
    }
    if let Some(code) = answer["rst"].as_u64() {
        return Some(frame(3, 0, stream, &(code as u32).to_be_bytes()));
    }
    if answer["goaway"].is_object() {
        let last = if answer["goaway"]["last"] == "this" { stream } else { stream.saturating_sub(2) };
        let mut payload = last.to_be_bytes().to_vec();
        payload.extend_from_slice(&(answer["goaway"]["code"].as_u64().unwrap() as u32).to_be_bytes());
        return Some(frame(7, 0, 0, &payload));
    }
    if let Some(status) = answer["informational"].as_u64() {
        out.extend(frame(1, 0x4, stream, &encode_headers(&[(":status".into(), status.to_string())])));
    }
    let body = bytes_of(&answer["body"]);
    let pieces: Vec<Vec<u8>> = match answer["pieces"].as_array() {
        Some(list) => list.iter().map(bytes_of).collect(),
        None => body.chunks(16384).map(|c| c.to_vec()).collect(),
    };
    let mut fields = vec![(":status".to_owned(), answer["status"].as_u64().unwrap_or(200).to_string())];
    fields.extend(pairs(&answer["headers"]));
    let block = encode_headers(&fields);
    let rst_after = answer["rstAfterHead"].as_u64();
    let hang_after = answer["hangAfterHead"] == true;
    let trailers = answer["trailers"].is_array();
    let end_after_head = pieces.is_empty() && !trailers && rst_after.is_none() && !hang_after;
    let head_flags = if end_after_head { 0x1 } else { 0 };
    if answer["continuation"] == true && block.len() > 1 {
        let cut = block.len() / 2;
        out.extend(frame(1, head_flags, stream, &block[..cut]));
        out.extend(frame(9, 0x4, stream, &block[cut..]));
    } else {
        out.extend(frame(1, head_flags | 0x4, stream, &block));
    }
    if rst_after.is_some() || hang_after {
        if let Some(first) = pieces.first() {
            out.extend(frame(0, 0, stream, first));
        }
        if let Some(code) = rst_after {
            out.extend(frame(3, 0, stream, &(code as u32).to_be_bytes()));
        }
        return Some(out);
    }
    for (i, piece) in pieces.iter().enumerate() {
        let last = i == pieces.len() - 1 && !trailers;
        out.extend(frame(0, if last { 0x1 } else { 0 }, stream, piece));
    }
    if trailers {
        out.extend(frame(1, 0x5, stream, &encode_headers(&pairs(&answer["trailers"]))));
    }
    if let Some(code) = answer["goawayAfter"].as_u64() {
        let mut payload = stream.to_be_bytes().to_vec();
        payload.extend_from_slice(&(code as u32).to_be_bytes());
        out.extend(frame(7, 0, 0, &payload));
    }
    Some(out)
}

async fn serve_h2<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut socket: S, conn: usize, port: usize, state: Arc<Mutex<State>>) {
    let record = |entry: Map<String, Value>| {
        // `{ conn, port, ...entry }`, as _h2_server.ts records it.
        let mut out = Map::new();
        out.insert("conn".into(), json!(conn));
        out.insert("port".into(), json!(port));
        out.extend(entry);
        state.lock().unwrap().frames.push(Value::Object(out));
    };
    let mut hpack = Hpack { dynamic: VecDeque::new(), size: 0, max: 4096 };
    let settings = frame(4, 0, 0, &[0, 3, 0, 0, 0, 100]);
    if socket.write_all(&settings).await.is_err() {
        return;
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut preface_seen = false;
    // A header block in pieces: the stream, the fragments, END_STREAM.
    let mut open: HashMap<u32, (Vec<u8>, bool)> = HashMap::new();
    let mut piece = [0u8; 65536];
    // When the connection is to be dropped: what comes until then is still read and recorded.
    let mut drop_at: Option<tokio::time::Instant> = None;
    loop {
        let read = match drop_at {
            None => socket.read(&mut piece).await,
            Some(at) => match tokio::time::timeout_at(at, socket.read(&mut piece)).await {
                Ok(read) => read,
                Err(_) => return,
            },
        };
        let n = match read {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        buf.extend_from_slice(&piece[..n]);
        if !preface_seen {
            if buf.len() < PREFACE.len() {
                continue;
            }
            let mut entry = Map::new();
            entry.insert("preface".into(), json!(latin1(&buf[..PREFACE.len()])));
            record(entry);
            buf.drain(..PREFACE.len());
            preface_seen = true;
        }
        let mut out: Vec<u8> = Vec::new();
        let mut destroy = false;
        while buf.len() >= 9 {
            let length = (buf[0] as usize) << 16 | (buf[1] as usize) << 8 | buf[2] as usize;
            if buf.len() < 9 + length {
                break;
            }
            let (kind, flags) = (buf[3], buf[4]);
            let stream = u32::from_be_bytes([buf[5], buf[6], buf[7], buf[8]]) & 0x7fff_ffff;
            let payload: Vec<u8> = buf[9..9 + length].to_vec();
            buf.drain(..9 + length);
            let mut entry = Map::new();
            entry.insert("type".into(), TYPES.get(kind as usize).map_or(json!(kind), |t| json!(t)));
            entry.insert("flags".into(), json!(flags));
            entry.insert("stream".into(), json!(stream));
            let (mut at, mut end) = (0, payload.len());
            if (kind == 0 || kind == 1) && flags & 0x8 != 0 {
                entry.insert("padding".into(), json!(payload[0]));
                end -= payload[0] as usize;
                at = 1;
            }
            let mut answer_now = false;
            match kind {
                0 => {
                    let data = &payload[at..end];
                    entry.insert("length".into(), json!(data.len()));
                    entry.insert("data".into(), json!(if data.len() <= 256 { latin1(data) } else { format!("<{} bytes>", data.len()) }));
                    if !data.is_empty() {
                        let inc = (payload.len() as u32).to_be_bytes();
                        out.extend(frame(8, 0, 0, &inc));
                        out.extend(frame(8, 0, stream, &inc));
                    }
                    answer_now = flags & 0x1 != 0;
                }
                1 | 9 => {
                    if kind == 1 && flags & 0x20 != 0 {
                        let dep = u32::from_be_bytes([payload[at], payload[at + 1], payload[at + 2], payload[at + 3]]);
                        entry.insert("priority".into(), json!({ "exclusive": dep >> 31 == 1, "dependency": dep & 0x7fff_ffff, "weight": payload[at + 4] as u32 + 1 }));
                        at += 5;
                    }
                    let fragment = &payload[at..end];
                    let state_entry = if kind == 1 { Some((Vec::new(), flags & 0x1 != 0)) } else { open.remove(&stream) };
                    let Some((mut block, end_stream)) = state_entry else {
                        entry.insert("error".into(), json!("CONTINUATION without HEADERS"));
                        record(entry);
                        continue;
                    };
                    block.extend_from_slice(fragment);
                    if flags & 0x4 != 0 {
                        let (headers, kinds) = hpack.decode(&block);
                        entry.insert("headers".into(), json!(headers.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>()));
                        entry.insert("kinds".into(), json!(kinds));
                        entry.insert("block".into(), json!(hex(&block)));
                        answer_now = end_stream;
                    } else {
                        entry.insert("fragment".into(), json!(hex(fragment)));
                        open.insert(stream, (block, end_stream));
                    }
                }
                2 => {
                    let dep = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]);
                    entry.insert("priority".into(), json!({ "exclusive": dep >> 31 == 1, "dependency": dep & 0x7fff_ffff, "weight": payload[4] as u32 + 1 }));
                }
                3 => {
                    entry.insert("code".into(), json!(u32::from_be_bytes(payload[..4].try_into().unwrap())));
                }
                4 => {
                    let list: Vec<Value> = payload.chunks_exact(6).map(|p| json!([u16::from_be_bytes([p[0], p[1]]), u32::from_be_bytes([p[2], p[3], p[4], p[5]])])).collect();
                    entry.insert("settings".into(), json!(list));
                    if flags & 0x1 == 0 {
                        out.extend(frame(4, 1, 0, &[]));
                    }
                }
                6 => {
                    entry.insert("data".into(), json!(hex(&payload)));
                    if flags & 0x1 == 0 {
                        out.extend(frame(6, 1, 0, &payload));
                    }
                }
                7 => {
                    entry.insert("last".into(), json!(u32::from_be_bytes(payload[..4].try_into().unwrap()) & 0x7fff_ffff));
                    entry.insert("code".into(), json!(u32::from_be_bytes(payload[4..8].try_into().unwrap())));
                    entry.insert("debug".into(), json!(latin1(&payload[8..])));
                }
                8 => {
                    entry.insert("increment".into(), json!(u32::from_be_bytes(payload[..4].try_into().unwrap()) & 0x7fff_ffff));
                }
                _ => {
                    entry.insert("payload".into(), json!(hex(&payload)));
                }
            }
            record(entry);
            if answer_now {
                let answer = state.lock().unwrap().answers.pop_front().unwrap_or(json!({ "status": 599 }));
                if let Some(ms) = answer["delayMs"].as_u64() {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                }
                match answer_bytes(&answer, stream) {
                    Some(bytes) => out.extend(bytes),
                    None => {
                        destroy = true;
                        break;
                    }
                }
            }
        }
        if !out.is_empty() && socket.write_all(&out).await.is_err() {
            return;
        }
        let _ = socket.flush().await;
        if destroy && drop_at.is_none() {
            // As the script's server: what comes in the next 200 ms is read, then the connection is dropped.
            drop_at = Some(tokio::time::Instant::now() + Duration::from_millis(200));
        }
    }
}

/// A connection on which h2 was not picked: HTTP/1.1, the request recorded, answered with `raw`, closed.
async fn serve_http1<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut socket: S, conn: usize, port: usize, state: Arc<Mutex<State>>) {
    let mut buf = Vec::new();
    let mut piece = [0u8; 16384];
    loop {
        let n = match socket.read(&mut piece).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        buf.extend_from_slice(&piece[..n]);
        if let Some(end) = request_end(&buf) {
            let answer = {
                let mut state = state.lock().unwrap();
                state.frames.push(json!({ "conn": conn, "port": port, "http1": latin1(&buf[..end]) }));
                state.answers.pop_front()
            };
            let raw = answer.map(|a| bytes_of(&a["raw"])).filter(|r| !r.is_empty()).unwrap_or_else(|| b"HTTP/1.1 599 No Answer Scripted\r\nContent-Length: 0\r\n\r\n".to_vec());
            let _ = socket.write_all(&raw).await;
            let _ = socket.shutdown().await;
            let _ = tokio::time::timeout(Duration::from_secs(5), async { while matches!(socket.read(&mut piece).await, Ok(n) if n > 0) {} }).await;
            return;
        }
    }
}

impl H2Server {
    /// `h2_only`: no http/1.1 for a client that does not offer h2.
    pub async fn listen(ports: &[u16], cert: CertificateDer<'static>, key: PrivateKeyDer<'static>, h2_only: bool) -> H2Server {
        let state = Arc::new(Mutex::new(State::default()));
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = Arc::new(
            rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert], key).unwrap(),
        );
        let mut listeners = Vec::new();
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
                        let acceptor = tokio_rustls::LazyConfigAcceptor::new(rustls::server::Acceptor::default(), tcp);
                        let Ok(start) = acceptor.await else { return };
                        state2.lock().unwrap().seen += 1;
                        let offered: Vec<String> = start.client_hello().alpn().map(|list| list.map(|p| String::from_utf8_lossy(p).into_owned()).collect()).unwrap_or_default();
                        let mut config = (*config).clone();
                        let picked = if offered.iter().any(|p| p == "h2") {
                            Some("h2")
                        } else if !h2_only && offered.iter().any(|p| p == "http/1.1") {
                            Some("http/1.1")
                        } else {
                            None
                        };
                        config.alpn_protocols = picked.map(|p| vec![p.as_bytes().to_vec()]).unwrap_or_default();
                        state2.lock().unwrap().alpn.push(offered);
                        let Ok(stream) = start.into_stream(Arc::new(config)).await else { return };
                        let conn = {
                            let mut s = state2.lock().unwrap();
                            s.conns += 1;
                            s.conns - 1
                        };
                        if picked == Some("h2") {
                            serve_h2(stream, conn, index, state2).await
                        } else {
                            serve_http1(stream, conn, index, state2).await
                        }
                    });
                    state.lock().unwrap().tasks.push(task);
                }
            }));
        }
        H2Server { state, listeners }
    }

    pub fn start(&self, answers: Vec<Value>) {
        let mut state = self.state.lock().unwrap();
        state.answers = answers.into();
        state.frames.clear();
        state.alpn.clear();
        state.conns = 0;
        state.seen = 0;
    }

    /// ClientHellos received since `start`.
    pub fn seen(&self) -> usize {
        self.state.lock().unwrap().seen
    }

    pub fn frames(&self) -> Vec<Value> {
        self.state.lock().unwrap().frames.clone()
    }

    pub fn alpn(&self) -> Vec<Vec<String>> {
        self.state.lock().unwrap().alpn.clone()
    }

    pub async fn close(self) {
        for task in self.state.lock().unwrap().tasks.drain(..) {
            task.abort();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        for listener in &self.listeners {
            listener.abort();
        }
        for listener in self.listeners {
            let _ = listener.await;
        }
    }
}
