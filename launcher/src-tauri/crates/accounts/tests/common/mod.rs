//! The tests' stand-ins: an accounts server as a real HTTP/1.1 server on this computer, a
//! reversible cipher, and scratch folders.
//!
//! On Windows the server listens on a named pipe, not on a port of 127.0.0.1, and `Server::client` is
//! the accounts client whose fetch (Node's, ppo-http's undici) reaches it with `connect: { socketPath }`
//! (the same requests): connections of the PC these tests are developed on to itself stop getting
//! through for minutes at a time. Elsewhere it listens on 127.0.0.1.
//!
//! The server runs on a thread of its own with a one-thread runtime: its connections' tasks are run
//! in the order their bytes arrive, so
//! the calls are recorded in the order the requests reached it. On the test's multi-thread runtime a
//! task woken later could run first (a worker runs the task it woke last first), and prefetch_order.rs
//! saw the second connection's request recorded before the first's, whose bytes had been written
//! before the second connection was even made.

#![allow(dead_code)]

use ppo_accounts::session_store::Cipher;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;

pub const UID: &str = "0b6f2a5e-0000-4000-8000-000000000001";

/// An account's record as the server answers `me`, with `overrides` on top.
pub fn me(overrides: Value) -> Value {
    let mut value = json!({
        "uid": UID,
        "email": "alice@example.test",
        "emailVerified": true,
        "emailVerificationRequired": true,
        "displayName": "alice",
        "connectCode": "ALIC#1",
        "playKey": "pk",
        "latestVersion": "0.1.0",
        "role": "user",
        "userJson": { "uid": UID, "playKey": "pk", "connectCode": "ALIC#1", "displayName": "alice", "latestVersion": "0.1.0" },
    });
    if let Value::Object(overrides) = overrides {
        for (key, v) in overrides {
            value[key] = v;
        }
    }
    value
}

/// A request as the server got it.
#[derive(Debug, Clone)]
pub struct Call {
    pub method: String,
    /// The path with its query, as on the request's first line.
    pub target: String,
    /// By name, in lower case.
    pub headers: HashMap<String, String>,
    pub raw_body: Vec<u8>,
    /// The connection it came on, counted from 0 in the order the server accepted them (the order
    /// the client made them).
    pub connection: usize,
}

impl Call {
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap_or("")
    }

    /// The body as JSON (`null` without one).
    pub fn body(&self) -> Value {
        serde_json::from_slice(&self.raw_body).unwrap_or(Value::Null)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

pub enum Reply {
    /// A status with a JSON body, or none.
    Json(u16, Option<Value>, Vec<(&'static str, String)>),
    Bytes(u16, Vec<u8>, &'static str),
    /// The connection is closed without an answer: `fetch` fails.
    Fail,
}

impl Reply {
    pub fn json(status: u16, body: Value) -> Reply {
        Reply::Json(status, Some(body), Vec::new())
    }

    pub fn status(status: u16) -> Reply {
        Reply::Json(status, None, Vec::new())
    }

    pub fn error(status: u16, code: &str, message: &str) -> Reply {
        Reply::json(status, json!({ "error": { "code": code, "message": message } }))
    }

    pub fn unauthorized() -> Reply {
        Reply::error(401, "unauthorized", "Not logged in")
    }

    pub fn not_found() -> Reply {
        Reply::error(404, "not_found", "Not found")
    }
}

type Handler = Arc<dyn Fn(&Call) -> Reply + Send + Sync>;

#[derive(Clone)]
pub struct Server {
    /// The port in the server's address. On Windows nothing listens on it (the pipe does): it only
    /// names the server in the requests' `Host`.
    pub port: u16,
    calls: Arc<Mutex<Vec<Call>>>,
    #[cfg(windows)]
    pipe: String,
    /// Dropped with the last clone: the server's thread then ends.
    _stop: Arc<tokio::sync::oneshot::Sender<()>>,
}

static NEXT_SERVER: AtomicU32 = AtomicU32::new(0);

/// A connection a [`Listener`] took.
pub trait Socket: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Socket for T {}

/// A raw stand-in server's listener at `http://127.0.0.1:<port>`, for any fetch of this process (the shared one of
/// `ppo_accounts::setup` too). On Windows it is a named pipe that ppo-http takes the port for
/// (`conn::test_ports`): over TCP, one stretch in which the PC held connections to itself up left half-open
/// connections on the test's listener, and every later request to it waited for its connect timeout, until
/// nextest stopped the test at 10 minutes (2026-12-23, five tests at once).
pub struct Listener {
    pub port: u16,
    #[cfg(windows)]
    pipe: String,
    #[cfg(windows)]
    waiting: tokio::net::windows::named_pipe::NamedPipeServer,
    #[cfg(not(windows))]
    listener: TcpListener,
}

impl Listener {
    #[cfg(windows)]
    pub async fn new() -> Listener {
        let n = NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-accounts-test-{}-{n}", std::process::id());
        let waiting = tokio::net::windows::named_pipe::ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        let port = 41000 + n as u16;
        ppo_http::conn::test_ports::set(port, Some(pipe.clone()));
        Listener { port, pipe, waiting }
    }

    #[cfg(not(windows))]
    pub async fn new() -> Listener {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        Listener { port: listener.local_addr().unwrap().port(), listener }
    }

    pub async fn accept(&mut self) -> std::io::Result<Box<dyn Socket>> {
        #[cfg(windows)]
        {
            self.waiting.connect().await?;
            let next = tokio::net::windows::named_pipe::ServerOptions::new().create(&self.pipe)?;
            Ok(Box::new(std::mem::replace(&mut self.waiting, next)))
        }
        #[cfg(not(windows))]
        {
            Ok(Box::new(self.listener.accept().await?.0))
        }
    }
}

/// A port of 127.0.0.1 that refuses connections (on Windows without TCP, as [`Listener`]).
pub async fn closed_port() -> u16 {
    #[cfg(windows)]
    {
        let port = 41000 + NEXT_SERVER.fetch_add(1, Ordering::SeqCst) as u16;
        ppo_http::conn::test_ports::set(port, None);
        port
    }
    #[cfg(not(windows))]
    {
        TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port()
    }
}

impl Server {
    /// Answers every request with what `handler` says.
    #[cfg(windows)]
    pub async fn start(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) -> Server {
        use tokio::net::windows::named_pipe::ServerOptions;
        let n = NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-accounts-test-{}-{n}", std::process::id());
        let path = pipe.clone();
        let (calls, stop) = on_own_thread(handler, move |handler, recorded, listening| async move {
            // An instance takes a connection from the moment it is made: the first is made before
            // start returns (a client that finds every instance busy waits for one, as Node's does).
            let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&path).unwrap();
            let _ = listening.send(());
            for connection in 0.. {
                if waiting.connect().await.is_err() {
                    break;
                }
                let next = ServerOptions::new().create(&path).unwrap();
                tokio::spawn(serve(std::mem::replace(&mut waiting, next), connection, handler.clone(), recorded.clone()));
            }
        })
        .await;
        Server { port: 41000 + n as u16, calls, pipe, _stop: stop }
    }

    #[cfg(not(windows))]
    pub async fn start(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) -> Server {
        NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (calls, stop) = on_own_thread(handler, move |handler, recorded, listening| async move {
            let listener = TcpListener::from_std(listener).unwrap();
            let _ = listening.send(());
            for connection in 0.. {
                let Ok((socket, _)) = listener.accept().await else { break };
                tokio::spawn(serve(socket, connection, handler.clone(), recorded.clone()));
            }
        })
        .await;
        Server { port, calls, _stop: stop }
    }

    /// The accounts client of the tests (`new AccountsHttpClient(baseUrl, userAgent, fetchImpl)`): its
    /// requests go to this server (on Windows through its pipe).
    pub fn client(&self, user_agent: &str) -> ppo_accounts::client::AccountsHttpClient {
        #[cfg(windows)]
        let fetch = ppo_accounts::fetch::Fetch::with_socket_path(self.pipe.clone());
        #[cfg(not(windows))]
        let fetch = ppo_accounts::fetch::Fetch::default();
        ppo_accounts::client::AccountsHttpClient::with_http(self.url(), user_agent, Arc::new(fetch))
    }

    /// `fakeFetch(routes)`: an answer by `"<METHOD> <path>"`, a 404 for any other request.
    pub async fn routes(routes: Vec<(&'static str, Box<dyn Fn(&Call) -> Reply + Send + Sync>)>) -> Server {
        Server::start(move |call| {
            let key = format!("{} {}", call.method, call.path());
            match routes.iter().find(|(route, _)| *route == key) {
                Some((_, route)) => route(call),
                None => Reply::not_found(),
            }
        })
        .await
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }
}

/// A base URL nothing answers at: every `fetch` fails.
pub async fn unreachable_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    format!("http://127.0.0.1:{port}")
}

/// Runs `accept` (the server's accepting loop, which says when it listens) on a thread of its own with
/// a one-thread runtime, until the returned sender is dropped.
async fn on_own_thread<F, Fut>(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static, accept: F) -> (Arc<Mutex<Vec<Call>>>, Arc<tokio::sync::oneshot::Sender<()>>)
where
    F: FnOnce(Handler, Arc<Mutex<Vec<Call>>>, tokio::sync::oneshot::Sender<()>) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()>,
{
    let calls = Arc::new(Mutex::new(Vec::new()));
    let handler: Handler = Arc::new(handler);
    let recorded = calls.clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (listening, listens) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("stand-in server".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            runtime.block_on(async move {
                tokio::select! {
                    _ = accept(handler, recorded, listening) => {}
                    _ = stopped => {}
                }
            });
        })
        .unwrap();
    listens.await.expect("the stand-in server listens");
    (calls, Arc::new(stop))
}

async fn serve(mut socket: impl AsyncRead + AsyncWrite + Unpin, connection: usize, handler: Handler, calls: Arc<Mutex<Vec<Call>>>) {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let (head_end, length) = loop {
            if let Some(end) = find(&buf, b"\r\n\r\n") {
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let length = head
                    .split("\r\n")
                    .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                    .unwrap_or(0);
                if buf.len() >= end + 4 + length {
                    break (end, length);
                }
            }
            let mut chunk = [0u8; 16384];
            match socket.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
        let raw_body = buf[head_end + 4..head_end + 4 + length].to_vec();
        buf.drain(..head_end + 4 + length);
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or("").split(' ');
        let method = first.next().unwrap_or("").to_owned();
        let target = first.next().unwrap_or("").to_owned();
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        let call = Call { method, target, headers, raw_body, connection };
        calls.lock().unwrap().push(call.clone());
        let out = match handler(&call) {
            Reply::Fail => return,
            Reply::Json(status, body, headers) => {
                let body = body.map(|body| body.to_string().into_bytes());
                let mut head = format!("HTTP/1.1 {status} Status\r\n");
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                if body.is_some() {
                    head.push_str("content-type: text/plain;charset=UTF-8\r\n");
                }
                if body.is_some() || status != 204 {
                    head.push_str(&format!("content-length: {}\r\n", body.as_ref().map_or(0, Vec::len)));
                }
                [format!("{head}\r\n").into_bytes(), body.unwrap_or_default()].concat()
            }
            Reply::Bytes(status, body, content_type) => {
                [format!("HTTP/1.1 {status} Status\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n\r\n", body.len()).into_bytes(), body].concat()
            }
        };
        if socket.write_all(&out).await.is_err() {
            return;
        }
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// Reversible stand-in for the safeStorage cipher.
pub struct FakeCipher;

impl Cipher for FakeCipher {
    fn is_encryption_available(&self) -> bool {
        true
    }

    fn encrypt_string(&self, plain: &str) -> Result<Vec<u8>, String> {
        Ok(plain.chars().rev().collect::<String>().into_bytes())
    }

    fn decrypt_string(&self, encrypted: &[u8]) -> Result<String, String> {
        Ok(String::from_utf8_lossy(encrypted).chars().rev().collect())
    }
}

pub fn fake_cipher() -> Option<Arc<dyn Cipher>> {
    Some(Arc::new(FakeCipher))
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A scratch folder of a test, removed when the value is dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new() -> TempDir {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join("ppo-accounts")
            .join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
