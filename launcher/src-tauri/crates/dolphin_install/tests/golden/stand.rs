//! The stand-in servers of the small_files and pplus_versions goldens: on Windows behind a named
//! pipe, reached by Node's fetch with undici's `connect: { socketPath }` (the same request bytes),
//! as the release golden's. Connections to 127.0.0.1 on this PC are at times held up for seconds
//! under load, or their packets lost, and these goldens then hung or failed. Elsewhere on
//! 127.0.0.1, on the first free port from 18765 (the recording's). Each stand-in runs on a thread and
//! runtime of its own, so a test that blocks its own runtime does not hold its server up.

use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_dolphin_install::fetch::{AbortSignal, Fetch, Request, Response};
use ppo_dolphin_install::{BoxFuture, InstallResult};
use ppo_http::undici::{HeadersInit, RequestInit};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

/// One connection to a stand-in.
#[cfg(windows)]
pub type Conn = tokio::net::windows::named_pipe::NamedPipeServer;
#[cfg(not(windows))]
pub type Conn = tokio::net::TcpStream;

/// A stand-in that listens.
pub struct Stand {
    /// The port in the stand-in's address: on Windows nothing listens on it (the pipe does), it
    /// only names the server in the requests' `Host`, as the recording's port did (masked as `<port>`).
    pub port: u16,
    /// Node's fetch to the stand-in (`ppo_common::node_fetch`'s requests, made by the same undici
    /// on a dispatcher of its own).
    pub fetch: Arc<StandFetch>,
}

/// Serves each connection with `answer` (`name` names the pipe; `windows_port` is the port the
/// addresses name on Windows).
pub fn serve<F, Fut>(name: &str, windows_port: u16, answer: F) -> Stand
where
    F: Fn(Conn) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (ready, started) = std::sync::mpsc::channel();
    #[cfg(windows)]
    let (port, fetch) = {
        let pipe = format!(r"\\.\pipe\ppo-dolphin-install-{name}-{}", std::process::id());
        let path = pipe.clone();
        std::thread::spawn(move || {
            use tokio::net::windows::named_pipe::ServerOptions;
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            runtime.block_on(async move {
                let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&path).unwrap();
                ready.send(()).unwrap();
                let answer = Arc::new(answer);
                while waiting.connect().await.is_ok() {
                    let next = ServerOptions::new().create(&path).unwrap();
                    let conn = std::mem::replace(&mut waiting, next);
                    let answer = answer.clone();
                    tokio::spawn(async move { answer(conn).await });
                }
            });
        });
        (windows_port, ppo_http::undici::Fetch::with_socket_path(pipe))
    };
    #[cfg(not(windows))]
    let (port, fetch) = {
        let _ = (name, windows_port);
        let listener = (18765u16..).find_map(|port| std::net::TcpListener::bind(("127.0.0.1", port)).ok()).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                ready.send(()).unwrap();
                let answer = Arc::new(answer);
                while let Ok((conn, _)) = listener.accept().await {
                    let answer = answer.clone();
                    tokio::spawn(async move { answer(conn).await });
                }
            });
        });
        (port, ppo_http::undici::Fetch::default())
    };
    started.recv().unwrap();
    Stand { port, fetch: Arc::new(StandFetch(fetch)) }
}

/// The request's head, up to its blank line (not included), or None when the client went first.
pub async fn head(conn: &mut (impl AsyncRead + Unpin)) -> Option<Vec<u8>> {
    let mut got = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = conn.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        got.extend_from_slice(&buf[..n]);
        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            got.truncate(end);
            return Some(got);
        }
    }
}

/// Until the client has read what was written (on Windows FlushFileBuffers on the pipe waits for
/// that), so that each write reaches it alone, as the recording's did with time between them,
/// however busy the PC is. Over TCP nothing to wait for.
pub async fn delivered(conn: &Conn) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let handle = conn.as_raw_handle() as usize;
        let flushed = tokio::task::spawn_blocking(move || {
            // SAFETY: the pipe's handle stays open until this returns (the caller awaits it before dropping the pipe).
            unsafe { windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(handle as windows_sys::Win32::Foundation::HANDLE) };
        });
        let _ = tokio::time::timeout(Duration::from_secs(60), flushed).await;
    }
    #[cfg(not(windows))]
    let _ = conn;
}

/// `socket.end()`: the end of the answer (on a pipe the end of the connection), then 50 ms before
/// the connection is let go, as the recording's.
pub async fn end(conn: Conn) {
    #[cfg(windows)]
    drop(conn);
    #[cfg(not(windows))]
    {
        use tokio::io::AsyncWriteExt;
        let mut conn = conn;
        let _ = conn.shutdown().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Node's fetch to a stand-in.
pub struct StandFetch(ppo_http::undici::Fetch);

impl StandFetch {
    async fn get(&self, url: &str, headers: &[(&'static str, String)]) -> Result<ppo_http::undici::Response, JsError> {
        let headers: Vec<(String, String)> = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
        let headers = if headers.is_empty() { HeadersInit::None } else { HeadersInit::List(headers) };
        Ok(self.0.fetch(url, RequestInit { headers, ..RequestInit::default() }).await?)
    }
}

struct StandBody(ppo_http::undici::Response);

impl Body for StandBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { self.0.chunk().await.map_err(JsError::from) })
    }
}

/// `download`'s transport (utils/download).
impl Transport for StandFetch {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let response = self.get(url, headers).await?;
            Ok(FetchResponse {
                status: response.status,
                status_text: response.status_text.clone(),
                headers: response.headers.clone(),
                body: if response.has_body() { Some(Box::new(StandBody(response)) as Box<dyn Body>) } else { None },
            })
        })
    }
}

/// A body whose reads end with the abort error once the signal is aborted (as the crate's NodeFetch's).
struct AbortableBody {
    inner: Box<dyn Body>,
    signal: AbortSignal,
}

impl Body for AbortableBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            tokio::select! {
                biased;
                () = self.signal.cancelled() => Err(JsError::error("This operation was aborted")),
                piece = self.inner.chunk() => piece,
            }
        })
    }
}

/// The crate's `fetch` (`ppo_dolphin_install::fetch::NodeFetch`, the same steps) to the stand-in.
impl Fetch for StandFetch {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            ppo_dolphin_install::fetch::throw_if_aborted(request.signal)?;
            let sent = self.get(request.url, request.headers);
            let response = match request.signal {
                None => sent.await?,
                Some(signal) => tokio::select! {
                    biased;
                    () = signal.cancelled() => return Err(ppo_dolphin_install::fetch::abort_error()),
                    response = sent => response?,
                },
            };
            let (status, status_text, url, headers) = (response.status, response.status_text.clone(), response.url.clone(), response.headers.clone());
            let body = if response.has_body() { Some(Box::new(StandBody(response)) as Box<dyn Body>) } else { None };
            let body = match (body, request.signal) {
                (Some(inner), Some(signal)) => Some(Box::new(AbortableBody { inner, signal: signal.clone() }) as Box<dyn Body>),
                (body, _) => body,
            };
            Ok(Response { status, status_text, url, headers, body })
        })
    }
}
