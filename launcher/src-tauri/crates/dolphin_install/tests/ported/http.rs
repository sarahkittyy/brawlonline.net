//! The tests' local HTTP server (pplus_release.test.ts's `http.createServer`): it stands in for
//! GitHub's release download, answers `Range: bytes=N-`, and can drop a connection after some bytes.
//!
//! On Windows it listens on a named pipe, not on a port of 127.0.0.1, and the install's downloads reach
//! it through Node's fetch with undici's `connect: { socketPath }` (`Server::download`, the same
//! requests): connections of this PC to itself stop getting through for minutes at a time, and these
//! tests then failed or hung (and the start's probe skipped them). Elsewhere on 127.0.0.1, reached by
//! the same fetch over TCP.
#![allow(dead_code)]

use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_dolphin_install::pplus_release::{http_download_with, DownloadRequest, Downloader};
use ppo_dolphin_install::{BoxFuture, InstallResult};
use ppo_http::undici::{HeadersInit, RequestInit};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The port in the server's address on Windows: nothing listens on it (the pipe does), it only names
/// the server in the requests' `Host`.
#[cfg(windows)]
const PORT: u16 = 24201;

#[derive(Default)]
pub struct State {
    pub served: HashMap<String, Vec<u8>>,
    pub requests: Vec<String>,
    /// Each request's Range header ("" without one).
    pub ranges: Vec<String>,
    /// Like a server without range support: always the whole file.
    pub ignore_range: bool,
    /// The next responses send this many bytes of the body and then drop the connection.
    pub break_off_after: VecDeque<usize>,
}

pub struct Server {
    pub base_url: String,
    pub state: Arc<Mutex<State>>,
    task: tokio::task::JoinHandle<()>,
    /// Node's fetch to this server (on Windows through its pipe), as the downloads' transport (leaked: a
    /// download borrows its transport for as long as its request, which the downloader's type names).
    fetch: &'static PipeFetch,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

static NEXT_SERVER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

impl Server {
    /// Starts it (on Windows behind a named pipe of its own), or `None` off Windows where this PC
    /// refuses connections to itself (then the test has nothing to run).
    #[cfg(windows)]
    pub async fn start() -> Option<Server> {
        use tokio::net::windows::named_pipe::ServerOptions;
        let n = NEXT_SERVER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-dolphin-install-ported-http-{}-{n}", std::process::id());
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = state.clone();
        // An instance takes a connection from the moment it is made: the first waits before this returns
        // (a client that finds every instance busy waits for one, as Node's does).
        let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        let path = pipe.clone();
        let task = tokio::spawn(async move {
            while waiting.connect().await.is_ok() {
                let next = ServerOptions::new().create(&path).unwrap();
                tokio::spawn(connection(std::mem::replace(&mut waiting, next), shared.clone()));
            }
        });
        let fetch: &'static PipeFetch = Box::leak(Box::new(PipeFetch(ppo_http::undici::Fetch::with_socket_path(pipe))));
        Some(Server { base_url: format!("http://127.0.0.1:{PORT}"), state, task, fetch })
    }

    #[cfg(not(windows))]
    pub async fn start() -> Option<Server> {
        use tokio::net::{TcpListener, TcpStream};
        let listener = TcpListener::bind("127.0.0.1:0").await.ok()?;
        let address = listener.local_addr().ok()?;
        let probe = tokio::time::timeout(Duration::from_secs(3), TcpStream::connect(address)).await;
        if !matches!(probe, Ok(Ok(_))) {
            eprintln!("SKIPPED: no connection to 127.0.0.1 can be made here");
            return None;
        }
        let _ = listener.accept().await;
        let state: Arc<Mutex<State>> = Arc::default();
        let shared = state.clone();
        let task = tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(connection(socket, shared.clone()));
            }
        });
        let fetch: &'static PipeFetch = Box::leak(Box::new(PipeFetch(ppo_http::undici::Fetch::default())));
        Some(Server { base_url: format!("http://{address}"), state, task, fetch })
    }

    /// The install's `downloadFile`: utils/download's `download` (`http_download_with`), its requests
    /// made by Node's fetch to this server.
    pub fn download(&self) -> Box<Downloader<'static>> {
        let fetch = self.fetch;
        Box::new(move |request: DownloadRequest<'_>| -> BoxFuture<'_, InstallResult<()>> { http_download_with(fetch, request) })
    }

    pub fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }

    pub fn ranges(&self) -> Vec<String> {
        self.state.lock().unwrap().ranges.clone()
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap();
        state.requests.clear();
        state.ranges.clear();
    }
}

async fn connection(mut socket: impl AsyncRead + AsyncWrite + Unpin, state: Arc<Mutex<State>>) {
    let mut pending: Vec<u8> = Vec::new();
    loop {
        // One request's head.
        let head_end = loop {
            if let Some(at) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut buffer = [0u8; 4096];
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(n) => pending.extend_from_slice(&buffer[..n]),
            }
        };
        let head = String::from_utf8_lossy(&pending[..head_end]).into_owned();
        pending.drain(..head_end);
        let mut lines = head.split("\r\n");
        let url = lines.next().and_then(|line| line.split(' ').nth(1)).unwrap_or("").to_owned();
        let range = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.eq_ignore_ascii_case("range"))
            .map_or(String::new(), |(_, value)| value.trim().to_owned());
        // What to answer.
        let (head, part, cut) = {
            let mut state = state.lock().unwrap();
            state.requests.push(url.clone());
            state.ranges.push(range.clone());
            match state.served.get(&url).cloned() {
                None => ("HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\n\r\n".to_owned(), b"not found".to_vec(), None),
                Some(body) => {
                    // /^bytes=(\d+)-$/
                    let from = range
                        .strip_prefix("bytes=")
                        .and_then(|rest| rest.strip_suffix('-'))
                        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                        .and_then(|digits| digits.parse::<usize>().ok())
                        .filter(|_| !state.ignore_range);
                    match from {
                        Some(from) if from >= body.len() => {
                            (format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\n\r\n", body.len()), Vec::new(), None)
                        }
                        Some(from) => {
                            let part = body[from..].to_vec();
                            let head = format!(
                                "HTTP/1.1 206 Partial Content\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\n\r\n",
                                part.len(),
                                body.len() - 1,
                                body.len()
                            );
                            (head, part, state.break_off_after.pop_front())
                        }
                        None => (
                            format!("HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\n\r\n", body.len()),
                            body,
                            state.break_off_after.pop_front(),
                        ),
                    }
                }
            }
        };
        if socket.write_all(head.as_bytes()).await.is_err() {
            return;
        }
        if let Some(cut) = cut {
            let _ = socket.write_all(&part[..cut.min(part.len())]).await;
            let _ = socket.flush().await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            return;
        }
        if socket.write_all(&part).await.is_err() {
            return;
        }
    }
}

/// Node's fetch (ppo-http's undici) as utils/download's transport.
struct PipeFetch(ppo_http::undici::Fetch);

struct PipeBody(ppo_http::undici::Response);

impl Body for PipeBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { self.0.chunk().await.map_err(JsError::from) })
    }
}

impl Transport for PipeFetch {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let headers: Vec<(String, String)> = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
            let headers = if headers.is_empty() { HeadersInit::None } else { HeadersInit::List(headers) };
            let response = self.0.fetch(url, RequestInit { headers, ..RequestInit::default() }).await?;
            Ok(FetchResponse {
                status: response.status,
                status_text: response.status_text.clone(),
                headers: response.headers.clone(),
                body: if response.has_body() { Some(Box::new(PipeBody(response)) as Box<dyn Body>) } else { None },
            })
        })
    }
}
