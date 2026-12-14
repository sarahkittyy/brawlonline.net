//! What the tests share: the values of the TypeScript's test files, and a folder of their own.

#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub const ME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
pub const BOB: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
pub const STREAM: &str = "3fa9c0d1e2b4";
pub const UID: &str = "00112233445566778899aabbccddeeff";

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// `mkdtemp(path.join(os.tmpdir(), prefix))`
pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let name = format!("{prefix}{}-{}-{nanos}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::SeqCst));
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A chunk as the replay writer stores it (ReplayFile EncodeChunk).
pub fn chunk(kind: &str, raw: &[u8], deflate: bool) -> Vec<u8> {
    let stored = if deflate {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(raw).unwrap();
        encoder.finish().unwrap()
    } else {
        raw.to_vec()
    };
    let mut out = Vec::with_capacity(20 + stored.len());
    out.extend_from_slice(kind.as_bytes());
    out.extend_from_slice(&u32::from(deflate).to_le_bytes());
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&stored).to_le_bytes());
    out.extend_from_slice(&stored);
    out
}

/// An FRMS chunk's raw bytes: first frame and count (the rest doesn't matter here).
pub fn frms(first: u32, count: u16) -> Vec<u8> {
    let mut raw = [0u8; 16];
    raw[..4].copy_from_slice(&first.to_le_bytes());
    raw[4..6].copy_from_slice(&count.to_le_bytes());
    chunk("FRMS", &raw, true)
}

pub fn entry(id: &str, started_at: &str) -> Value {
    json!({
        "id": id,
        "mode": "direct",
        "room": null,
        "isTeams": false,
        "startedAt": started_at,
        "spectators": 0,
        "game": { "number": 1, "place": 1, "startedAt": started_at, "stageId": 3, "state": "playing" },
        "players": [
            { "uid": "p1", "displayName": "ann", "connectCode": "ANN#1", "characterId": 2, "costume": 0, "teamId": null, "wins": 0 },
            { "uid": "p2", "displayName": "bob", "connectCode": "BOB#2", "characterId": 9, "costume": 0, "teamId": null, "wins": 0 },
        ],
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
}

pub fn golden(name: &str) -> Value {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

// ---------------------------------------------------------------- a fake accounts server

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

/// A request as it arrived: its first line, its header lines in order, its body.
#[derive(Debug, Clone)]
pub struct RawRequest {
    pub line: String,
    pub headers: Vec<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: String,
    /// The path with its query.
    pub target: String,
    /// `None`: the request had no body.
    pub body: Option<Value>,
}

pub struct Reply {
    pub status: u16,
    /// `None`: no body at all.
    pub body: Option<String>,
}

impl Reply {
    pub fn json(status: u16, body: Value) -> Reply {
        Reply { status, body: Some(body.to_string()) }
    }
}

pub type Handler = Arc<dyn Fn(&Call) -> Reply + Send + Sync>;

#[derive(Default)]
struct ServerState {
    push: Option<mpsc::UnboundedSender<Option<Vec<u8>>>>,
    /// Which request for a watch stream `push` belongs to.
    stream: u64,
    /// Answers for the next requests for a watch stream, in place of one: a status and a body.
    refusals: VecDeque<(u16, String)>,
    watch_urls: Vec<String>,
    calls: Vec<Call>,
    handler: Option<Handler>,
    list: Value,
    requests: Vec<RawRequest>,
}

/// The fake accounts server of the TypeScript's tests, as a real HTTP/1.1 server on this computer:
/// `/v1/live?builds=1` answers with `list`, a watch stream's events are pushed by the test, the
/// other requests are recorded and answered by the test's handler.
#[derive(Clone)]
pub struct Server {
    pub port: u16,
    state: Arc<Mutex<ServerState>>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn answer(reply: Reply) -> Vec<u8> {
    let status = reply.status;
    match reply.body {
        None if status == 204 => format!("HTTP/1.1 {status} Status\r\n\r\n").into_bytes(),
        None => format!("HTTP/1.1 {status} Status\r\ncontent-length: 0\r\n\r\n").into_bytes(),
        Some(body) => {
            format!("HTTP/1.1 {status} Status\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len())
                .into_bytes()
        }
    }
}

impl Server {
    pub async fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let list = json!({ "games": [entry(STREAM, "2026-10-14T01:00:00Z")] });
        let server = Server { port, state: Arc::new(Mutex::new(ServerState { list, ..Default::default() })) };
        let accepting = server.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(accepting.clone().serve(socket));
            }
        });
        server
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    async fn serve(self, mut socket: TcpStream) {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let (head_end, length) = loop {
                if let Some(end) = find(&buf, b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..end]);
                    let length = head
                        .split("\r\n")
                        .filter_map(|h| h.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .map(|(_, v)| v.trim().parse::<usize>().unwrap())
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + length {
                        break (end, length);
                    }
                }
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let body = String::from_utf8(buf[head_end + 4..head_end + 4 + length].to_vec()).unwrap();
            buf.drain(..head_end + 4 + length);
            let mut lines = head.split("\r\n").map(str::to_owned);
            let line = lines.next().unwrap();
            let headers: Vec<String> = lines.collect();
            let mut words = line.split(' ');
            let (method, target) = (words.next().unwrap().to_owned(), words.next().unwrap().to_owned());
            let path = target.split('?').next().unwrap().to_owned();
            self.state.lock().unwrap().requests.push(RawRequest { line: line.clone(), headers, body: body.clone() });

            if path == "/v1/live" {
                let list = self.state.lock().unwrap().list.clone();
                if socket.write_all(&answer(Reply::json(200, list))).await.is_err() {
                    return;
                }
                continue;
            }
            if path.starts_with("/v1/live/") && path.ends_with("/watch") {
                let refusal = self.state.lock().unwrap().refusals.pop_front();
                if let Some((status, body)) = refusal {
                    let reply = format!("HTTP/1.1 {status} Status\r\ncontent-length: {}\r\n\r\n{body}", body.len());
                    if socket.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                    continue;
                }
                let (tx, mut rx) = mpsc::unbounded_channel();
                let stream = {
                    let mut st = self.state.lock().unwrap();
                    st.watch_urls.push(target.clone());
                    st.push = Some(tx);
                    st.stream += 1;
                    st.stream
                };
                // The client let go (an abort): nothing more can be pushed to this stream.
                let gone = || {
                    let mut st = self.state.lock().unwrap();
                    if st.stream == stream {
                        st.push = None;
                    }
                };
                let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n";
                if socket.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                loop {
                    tokio::select! {
                        msg = rx.recv() => match msg {
                            Some(Some(bytes)) => {
                                let piece = [format!("{:x}\r\n", bytes.len()).as_bytes(), &bytes, b"\r\n"].concat();
                                if socket.write_all(&piece).await.is_err() {
                                    gone();
                                    return;
                                }
                            }
                            // Closed by the test (or another stream took its place): the body ends.
                            Some(None) | None => {
                                let _ = socket.write_all(b"0\r\n\r\n").await;
                                let _ = socket.shutdown().await;
                                return;
                            }
                        },
                        read = socket.read(&mut chunk) => if matches!(read, Ok(0) | Err(_)) {
                            gone();
                            return;
                        },
                    }
                }
            }

            let json = (!body.is_empty()).then(|| serde_json::from_str::<Value>(&body).unwrap_or(Value::Null));
            let call = Call { method, target, body: json };
            let handler = {
                let mut st = self.state.lock().unwrap();
                st.calls.push(call.clone());
                st.handler.clone()
            };
            let reply = match handler {
                Some(handler) => handler(&call),
                None => Reply::json(404, json!({ "error": { "code": "not_found", "message": "Not found" } })),
            };
            // Status 0: the server lets go of the connection without an answer.
            if reply.status == 0 || socket.write_all(&answer(reply)).await.is_err() {
                return;
            }
        }
    }

    /// What answers the requests that are neither the list nor a watch stream.
    pub fn handle(&self, handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) {
        self.state.lock().unwrap().handler = Some(Arc::new(handler));
    }

    pub fn list(&self) -> Value {
        self.state.lock().unwrap().list.clone()
    }

    pub fn set_list(&self, list: Value) {
        self.state.lock().unwrap().list = list;
    }

    /// The watch streams asked for so far: each one's path and query.
    pub fn watch_urls(&self) -> Vec<String> {
        self.state.lock().unwrap().watch_urls.clone()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn requests(&self) -> Vec<RawRequest> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn has_stream(&self) -> bool {
        self.state.lock().unwrap().push.is_some()
    }

    /// The next request for a watch stream is answered with this, not with a stream.
    pub fn refuse_stream(&self, status: u16, body: &str) {
        self.state.lock().unwrap().refusals.push_back((status, body.to_owned()));
    }

    /// Pushes to the newest watch stream as it is.
    pub fn raw_bytes(&self, bytes: &[u8]) {
        let push = self.state.lock().unwrap().push.clone().expect("a stream");
        let _ = push.send(Some(bytes.to_vec()));
    }

    /// Pushes to the stream if there is one (the client may have let go of it).
    pub fn raw_bytes_now(&self, bytes: &[u8]) {
        if let Some(push) = self.state.lock().unwrap().push.clone() {
            let _ = push.send(Some(bytes.to_vec()));
        }
    }

    pub fn send(&self, ev: Value) {
        self.raw_bytes(format!("data: {ev}\n\n").as_bytes())
    }

    /// The server ends the newest watch stream.
    pub fn end(&self) {
        if let Some(push) = self.state.lock().unwrap().push.take() {
            let _ = push.send(None);
        }
    }
}

pub async fn tick() {
    tokio::time::sleep(Duration::from_millis(15)).await;
}

/// `vi.waitFor(() => expect(pred()).toBe(true), { timeout })`
pub async fn wait_for(what: &str, timeout_ms: u64, pred: impl Fn() -> bool) {
    let started = std::time::Instant::now();
    while !pred() {
        if started.elapsed() > Duration::from_millis(timeout_ms) {
            panic!("waited {timeout_ms} ms for: {what}");
        }
        tick().await;
    }
}
