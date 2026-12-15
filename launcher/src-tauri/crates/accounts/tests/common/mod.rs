//! The tests' stand-ins: the fake `fetch` of accounts.test.ts as a real HTTP/1.1 server on this
//! computer, its reversible cipher, and scratch folders.
//!
//! On Windows the server listens on a named pipe, not on a port of 127.0.0.1, and `Server::client` is
//! the accounts client whose fetch (Node's, ppo-http's undici) reaches it with `connect: { socketPath }`
//! (the same requests): connections of the PC these tests are developed on to itself stop getting
//! through for minutes at a time. Elsewhere it listens on 127.0.0.1.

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

/// `me(overrides)` of accounts.test.ts.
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
}

static NEXT_SERVER: AtomicU32 = AtomicU32::new(0);

impl Server {
    /// Answers every request with what `handler` says.
    #[cfg(windows)]
    pub async fn start(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) -> Server {
        use tokio::net::windows::named_pipe::ServerOptions;
        let n = NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-accounts-test-{}-{n}", std::process::id());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let recorded = calls.clone();
        // An instance takes a connection from the moment it is made: the first waits before this
        // returns (a client that finds every instance busy waits for one, as Node's does).
        let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        let path = pipe.clone();
        tokio::spawn(async move {
            while waiting.connect().await.is_ok() {
                let next = ServerOptions::new().create(&path).unwrap();
                tokio::spawn(serve(std::mem::replace(&mut waiting, next), handler.clone(), recorded.clone()));
            }
        });
        Server { port: 41000 + n as u16, calls, pipe }
    }

    #[cfg(not(windows))]
    pub async fn start(handler: impl Fn(&Call) -> Reply + Send + Sync + 'static) -> Server {
        NEXT_SERVER.fetch_add(1, Ordering::SeqCst);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let handler: Handler = Arc::new(handler);
        let recorded = calls.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, handler.clone(), recorded.clone()));
            }
        });
        Server { port, calls }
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

async fn serve(mut socket: impl AsyncRead + AsyncWrite + Unpin, handler: Handler, calls: Arc<Mutex<Vec<Call>>>) {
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
        let call = Call { method, target, headers, raw_body };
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

/// Reversible stand-in for Electron's safeStorage.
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
