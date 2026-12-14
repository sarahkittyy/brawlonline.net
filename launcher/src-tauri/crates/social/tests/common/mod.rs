//! The fake accounts server of social_client.test.ts, as a real HTTP/1.1 server on this computer:
//! the stream is pushed by the test, the other requests are recorded and answered by `routes`.
//!
//! On Windows it listens on a named pipe, not on a port of 127.0.0.1 (`Server::http` is the client
//! that reaches it): on the PC these tests are developed on, connections to 127.0.0.1 are at times
//! held up for seconds, for every program at once (their first packet goes unanswered and is sent
//! again after 1, 3, 7 and 15 s, or the connection is given up after 21 s). The client's requests
//! give up after 10 s, as the TypeScript's, so no wait in a test can be long enough for that. The
//! requests are the same over a pipe: the bytes are the HTTP library's either way (PORT_NOTES.md).

#![allow(dead_code)]

use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

/// How long a wait takes before it is a failure: a busy PC is slow, and only a hang is this slow.
/// (The TypeScript's `until` gives up after 3 s.)
pub const PATIENCE: Duration = Duration::from_secs(60);

/// The pipe's instances kept waiting for a connection. A connection to a pipe with none waiting is
/// refused, and the one just taken is replaced when its task next runs: far more wait than the
/// client ever connects at once.
#[cfg(windows)]
const WAITING: usize = 64;

static NEXT_SERVER: AtomicU64 = AtomicU64::new(0);

pub const ME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
pub const BOB: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
pub const CAROL: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
pub const DAVE: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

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
    pub path: String,
    /// `None`: the request had no body.
    pub body: Option<Value>,
}

/// An answer by `"<METHOD> <path>"`. `{ "__reply": { status, body } }` answers with another status.
pub type Route = Arc<dyn Fn(&Value) -> Value + Send + Sync>;

#[derive(Default)]
struct ServerState {
    push: Option<mpsc::UnboundedSender<Option<Vec<u8>>>>,
    /// Which request for the stream `push` belongs to.
    stream: u64,
    /// Answers for the next requests for the stream, in place of one: a status, headers and a body.
    refusals: VecDeque<(u16, Vec<(String, String)>, String)>,
    posts: Vec<Call>,
    calls: Vec<Call>,
    routes: HashMap<String, Route>,
    stream_headers: HashMap<String, String>,
    post_status: u16,
    requests: Vec<RawRequest>,
}

#[derive(Clone)]
pub struct Server {
    /// The port in the server's address. On Windows nothing listens on it (the pipe does): it only
    /// names the server in the requests' `Host`.
    pub port: u16,
    #[cfg(windows)]
    pipe: String,
    state: Arc<Mutex<ServerState>>,
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn answer(status: u16, body: Option<String>) -> Vec<u8> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        404 => "Not Found",
        _ => "Status",
    };
    match body {
        None => format!("HTTP/1.1 {status} {reason}\r\n\r\n").into_bytes(),
        Some(body) => {
            format!("HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}", body.len())
                .into_bytes()
        }
    }
}

impl Server {
    #[cfg(windows)]
    pub async fn start() -> Server {
        use tokio::net::windows::named_pipe::ServerOptions;
        let n = NEXT_SERVER.fetch_add(1, Ordering::SeqCst) + 1;
        let pipe = format!(r"\\.\pipe\ppo-social-test-{}-{n}", std::process::id());
        let state = Arc::new(Mutex::new(ServerState { post_status: 204, ..Default::default() }));
        let server = Server { port: 40000 + n as u16, pipe: pipe.clone(), state };
        // An instance takes a connection from the moment it is made: all of them wait before this returns.
        for i in 0..WAITING {
            let mut waiting = ServerOptions::new().first_pipe_instance(i == 0).create(&pipe).unwrap();
            let (serving, pipe) = (server.clone(), pipe.clone());
            tokio::spawn(async move {
                while waiting.connect().await.is_ok() {
                    let next = ServerOptions::new().create(&pipe).unwrap();
                    tokio::spawn(serving.clone().serve(std::mem::replace(&mut waiting, next)));
                }
            });
        }
        server
    }

    #[cfg(not(windows))]
    pub async fn start() -> Server {
        NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(ServerState { post_status: 204, ..Default::default() }));
        let server = Server { port, state };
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

    /// The fetch that reaches this server: Node's, on Windows through the server's pipe (undici's
    /// `connect: { socketPath }`), elsewhere its own pool over 127.0.0.1.
    pub fn http(&self) -> Arc<ppo_http::undici::Fetch> {
        #[cfg(windows)]
        let fetch = ppo_http::undici::Fetch::with_socket_path(self.pipe.clone());
        #[cfg(not(windows))]
        let fetch = ppo_http::undici::Fetch::default();
        Arc::new(fetch)
    }

    async fn serve(self, mut socket: impl AsyncRead + AsyncWrite + Unpin + Send + 'static) {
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
            self.state.lock().unwrap().requests.push(RawRequest { line: line.clone(), headers: headers.clone(), body: body.clone() });

            if path == "/v1/social/stream" {
                let refusal = self.state.lock().unwrap().refusals.pop_front();
                if let Some((status, more, body)) = refusal {
                    let more: String = more.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
                    let reply = format!("HTTP/1.1 {status} Status\r\n{more}content-length: {}\r\n\r\n{body}", body.len());
                    if socket.write_all(reply.as_bytes()).await.is_err() {
                        return;
                    }
                    continue;
                }
                let (tx, mut rx) = mpsc::unbounded_channel();
                let stream = {
                    let mut st = self.state.lock().unwrap();
                    st.stream_headers = headers
                        .iter()
                        .filter_map(|h| h.split_once(':'))
                        .map(|(name, v)| (name.to_ascii_lowercase(), v.trim().to_owned()))
                        .collect();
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
                                let _ = socket.flush().await;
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

            let json = (!body.is_empty()).then(|| serde_json::from_str::<Value>(&body).unwrap());
            let call = Call { method: method.clone(), path: path.clone(), body: json.clone() };
            let (route, post_status) = {
                let mut st = self.state.lock().unwrap();
                st.calls.push(call.clone());
                (st.routes.get(&format!("{method} {path}")).cloned(), st.post_status)
            };
            let reply = if let Some(route) = route {
                let out = route(json.as_ref().unwrap_or(&Value::Null));
                match out.get("__reply") {
                    Some(reply) => answer(reply["status"].as_u64().unwrap() as u16, Some(reply["body"].to_string())),
                    None => answer(200, Some(out.to_string())),
                }
            } else if method != "POST" {
                answer(404, Some(json!({ "error": { "code": "not_found", "message": "Not found" } }).to_string()))
            } else {
                self.state.lock().unwrap().posts.push(call);
                if post_status >= 400 {
                    answer(post_status, Some(json!({ "error": { "code": "x", "message": "That player is offline." } }).to_string()))
                } else if path == "/v1/social/invite" {
                    answer(200, Some(json!({ "kind": "direct" }).to_string()))
                } else {
                    answer(204, None)
                }
            };
            if socket.write_all(&reply).await.is_err() {
                return;
            }
        }
    }

    pub fn route(&self, key: &str, route: impl Fn(&Value) -> Value + Send + Sync + 'static) {
        self.state.lock().unwrap().routes.insert(key.to_owned(), Arc::new(route));
    }

    pub fn posts(&self) -> Vec<Call> {
        self.state.lock().unwrap().posts.clone()
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn requests(&self) -> Vec<RawRequest> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn set_post_status(&self, status: u16) {
        self.state.lock().unwrap().post_status = status;
    }

    pub fn has_stream(&self) -> bool {
        self.state.lock().unwrap().push.is_some()
    }

    /// How many streams the client has been given so far.
    pub fn streams(&self) -> u64 {
        self.state.lock().unwrap().stream
    }

    /// The next request for the stream is answered with this, not with a stream.
    pub fn refuse_stream(&self, status: u16, headers: Vec<(String, String)>, body: &str) {
        self.state.lock().unwrap().refusals.push_back((status, headers, body.to_owned()));
    }

    /// Pushes to the stream as it is; a stream that is still being asked for is waited for.
    pub async fn raw(&self, s: &str) {
        self.raw_bytes(s.as_bytes()).await
    }

    pub async fn raw_bytes(&self, bytes: &[u8]) {
        let started = Instant::now();
        while !self.has_stream() && started.elapsed() < PATIENCE {
            tick().await;
        }
        let push = self.state.lock().unwrap().push.clone().expect("a stream");
        let _ = push.send(Some(bytes.to_vec()));
    }

    /// How many of each of the three requests a welcome sets off have come: for the friends lists,
    /// for the account's ignore list, for the feeds.
    pub fn welcome_calls(&self) -> [usize; 3] {
        let st = self.state.lock().unwrap();
        let count = |method: &str, path: &str| st.calls.iter().filter(|c| c.method == method && c.path == path).count();
        [count("GET", "/v1/friends"), count("GET", "/v1/me/ignores"), count("POST", "/v1/social/feeds")]
    }

    /// Sends a welcome and waits for the three requests it sets off (`welcome_calls`), so that none
    /// of them comes in among the requests the test makes next. The welcomes before it must have
    /// been sent this way too; the stream must be one that takes it (not one waiting to be refused).
    pub async fn welcome(&self, welcome: Value) {
        let before = self.welcome_calls();
        self.send(welcome).await;
        until(|| self.welcome_calls().iter().zip(before).all(|(now, before)| *now > before)).await;
    }

    /// Pushes to the stream if there is one (the client may have let go of it).
    pub fn raw_bytes_now(&self, bytes: &[u8]) {
        if let Some(push) = self.state.lock().unwrap().push.clone() {
            let _ = push.send(Some(bytes.to_vec()));
        }
    }

    /// Pushes to the stream without waiting for one (inside a route).
    pub fn send_now(&self, ev: &Value) {
        let push = self.state.lock().unwrap().push.clone().expect("a stream");
        push.send(Some(format!("data: {ev}\n\n").into_bytes())).unwrap();
    }

    pub async fn send(&self, ev: Value) {
        self.raw(&format!("data: {ev}\n\n")).await
    }

    pub fn close(&self) {
        if let Some(push) = self.state.lock().unwrap().push.take() {
            let _ = push.send(None);
        }
    }

    fn stream_header(&self, name: &str) -> String {
        self.state.lock().unwrap().stream_headers.get(name).cloned().unwrap_or_else(|| panic!("the stream's {name}"))
    }

    pub fn my_kx(&self) -> Vec<u8> {
        ppo_social::crypto::from_hex(&self.stream_header("x-chat-kx"), Some(32)).unwrap()
    }

    pub fn my_id_key(&self) -> Vec<u8> {
        ppo_social::crypto::from_hex(&self.stream_header("x-chat-key"), Some(32)).unwrap()
    }
}

pub async fn tick() {
    tokio::time::sleep(Duration::from_millis(15)).await;
}

pub async fn until(pred: impl Fn() -> bool) {
    let started = Instant::now();
    while !pred() && started.elapsed() < PATIENCE {
        tick().await;
    }
    assert!(pred());
}

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// `mkdtemp(path.join(os.tmpdir(), prefix))`
pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let name = format!("{prefix}{}-{}-{nanos}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::SeqCst));
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
