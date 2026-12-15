//! pack.test.ts: "httpRangeFetch", against a local server through Node's fetch (ppo-http's undici).
//!
//! On Windows the server listens on a named pipe, not on a port of 127.0.0.1, and the fetch given to
//! `http_range_fetch` reaches it with undici's `connect: { socketPath }` (the crate's `NodeFetch`'s
//! steps and requests): connections of the PC these tests are developed on to itself stop getting
//! through for minutes at a time. Elsewhere on 127.0.0.1, through the crate's own `NodeFetch`.

use ppo_dolphin_games::abort::Controller;
use ppo_dolphin_games::pack::http_range_fetch;
use ppo_dolphin_games::GamesError;
use ppo_dolphin_install::fetch::Fetch;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

fn file() -> Vec<u8> {
    (0..64 * 1024usize).map(|i| ((i * 7) & 0xff) as u8).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Hang {
    Headers,
    Body,
}

async fn read_head(socket: &mut (impl AsyncRead + Unpin)) -> String {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = socket.read(&mut buf).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    String::from_utf8_lossy(&head).to_lowercase()
}

/// A local server: each connection is given to `answer`. Its address (the port only names it on
/// Windows) and the fetch that reaches it.
async fn listen<F, Fut>(answer: F) -> (String, Arc<dyn Fetch>)
where
    F: Fn(Conn) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ServerOptions;
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let pipe = format!(r"\\.\pipe\ppo-dolphin-games-pack-{}-{n}", std::process::id());
        // An instance takes a connection from the moment it is made: the first waits before this returns.
        let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
        let path = pipe.clone();
        tokio::spawn(async move {
            while waiting.connect().await.is_ok() {
                let next = ServerOptions::new().create(&path).unwrap();
                tokio::spawn(answer(std::mem::replace(&mut waiting, next)));
            }
        });
        (format!("http://127.0.0.1:{}", 42000 + n), Arc::new(pipe_fetch::PipeFetch(ppo_http::undici::Fetch::with_socket_path(pipe))))
    }
    #[cfg(not(windows))]
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(answer(socket));
            }
        });
        (format!("http://127.0.0.1:{port}"), Arc::new(ppo_dolphin_install::fetch::NodeFetch))
    }
}

#[cfg(windows)]
type Conn = tokio::net::windows::named_pipe::NamedPipeServer;
#[cfg(not(windows))]
type Conn = tokio::net::TcpStream;

/// The end of an answer: over TCP the socket's end, on a pipe the end of the connection.
async fn end(socket: Conn) {
    let mut socket = socket;
    let _ = socket.shutdown().await;
    drop(socket);
}

/// A server of FILE by byte ranges; `hang(n)` says how its n-th request (from 0) goes silent.
async fn serve(hang: impl Fn(usize) -> Option<Hang> + Send + Sync + 'static) -> (String, Arc<AtomicUsize>, Arc<dyn Fetch>) {
    let count = Arc::new(AtomicUsize::new(0));
    let c = count.clone();
    let hang = Arc::new(hang);
    let (base, fetch) = listen(move |mut socket: Conn| {
        let c = c.clone();
        let hang = hang.clone();
        async move {
            let head = read_head(&mut socket).await;
            let how = hang(c.fetch_add(1, Ordering::SeqCst));
            if how == Some(Hang::Headers) {
                tokio::time::sleep(Duration::from_secs(120)).await;
                return;
            }
            let range = head.split("range: bytes=").nth(1).unwrap().split("\r\n").next().unwrap().to_owned();
            let (first, last) = range.split_once('-').unwrap();
            let (first, last): (usize, usize) = (first.parse().unwrap(), last.parse().unwrap());
            let f = file();
            let data = &f[first..=last];
            let top = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {first}-{last}/{}\r\nConnection: close\r\n\r\n", data.len(), f.len());
            socket.write_all(top.as_bytes()).await.unwrap();
            if how == Some(Hang::Body) {
                socket.write_all(&data[..1000]).await.unwrap();
                tokio::time::sleep(Duration::from_secs(120)).await;
                return;
            }
            socket.write_all(data).await.unwrap();
            end(socket).await;
        }
    })
    .await;
    (format!("{base}/card.pack.000"), count, fetch)
}

#[tokio::test]
async fn asks_again_when_the_answer_stops_on_the_way_a_connection_that_died_under_it() {
    let (url, requests, fetch) = serve(|n| (n == 0).then_some(Hang::Body)).await;
    let data = http_range_fetch(Some(fetch), None, 200)(url, 100, 40_099, None).await.unwrap();
    assert_eq!(data, file()[100..40_100]);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn asks_again_when_no_answer_comes() {
    let (url, requests, fetch) = serve(|n| (n == 0).then_some(Hang::Headers)).await;
    let data = http_range_fetch(Some(fetch), None, 200)(url, 0, 999, None).await.unwrap();
    assert_eq!(data, file()[0..1000]);
    assert_eq!(requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn keeps_an_answer_that_is_slow_but_coming() {
    let (base, fetch) = listen(|mut socket: Conn| async move {
        read_head(&mut socket).await;
        socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Length: 4000\r\nConnection: close\r\n\r\n").await.unwrap();
        let f = file();
        for k in 0..4 {
            tokio::time::sleep(Duration::from_millis(120)).await;
            socket.write_all(&f[k * 1000..(k + 1) * 1000]).await.unwrap();
        }
        end(socket).await;
    })
    .await;
    // 480 ms in all, never 200 ms without a byte.
    let data = http_range_fetch(Some(fetch), None, 200)(format!("{base}/x"), 0, 3999, None).await.unwrap();
    assert_eq!(data, file()[0..4000]);
}

#[tokio::test]
async fn stops_at_once_on_a_cancel_a_stalled_request_too() {
    let (url, _, fetch) = serve(|_| Some(Hang::Body)).await;
    let abort = Controller::new();
    let signal = abort.signal();
    let run = http_range_fetch(Some(fetch), None, 60_000)(url, 0, 9999, Some(signal));
    let a = abort.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        a.abort(Some(GamesError::error("cancelled")));
    });
    let err = tokio::time::timeout(Duration::from_secs(60), run).await.expect("stopped").unwrap_err();
    assert!(err.message.contains("cancelled"), "{err}");
}

/// The crate's `NodeFetch` (ppo_dolphin_install::fetch: the same steps) on an undici of its own that
/// reaches the server through its pipe.
#[cfg(windows)]
mod pipe_fetch {
    use ppo_common::download::Body;
    use ppo_common::fetch_error::JsError;
    use ppo_dolphin_install::fetch::{abort_error, throw_if_aborted, AbortSignal, Fetch, Request, Response};
    use ppo_dolphin_install::{BoxFuture, InstallResult};
    use ppo_http::undici::{HeadersInit, RequestInit};

    pub struct PipeFetch(pub ppo_http::undici::Fetch);

    struct PipeBody(ppo_http::undici::Response);

    impl Body for PipeBody {
        fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
            Box::pin(async move { self.0.chunk().await.map_err(JsError::from) })
        }
    }

    /// A body whose reads end with the abort error once the signal is aborted (as NodeFetch's).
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

    impl Fetch for PipeFetch {
        fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
            Box::pin(async move {
                throw_if_aborted(request.signal)?;
                let headers: Vec<(String, String)> = request.headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
                let headers = if headers.is_empty() { HeadersInit::None } else { HeadersInit::List(headers) };
                let sent = self.0.fetch(request.url, RequestInit { headers, ..RequestInit::default() });
                let response = match request.signal {
                    None => sent.await.map_err(JsError::from)?,
                    Some(signal) => tokio::select! {
                        biased;
                        () = signal.cancelled() => return Err(abort_error()),
                        response = sent => response.map_err(JsError::from)?,
                    },
                };
                let (status, status_text, url, headers) = (response.status, response.status_text.clone(), response.url.clone(), response.headers.clone());
                let body = if response.has_body() { Some(Box::new(PipeBody(response)) as Box<dyn Body>) } else { None };
                let body = match (body, request.signal) {
                    (Some(inner), Some(signal)) => Some(Box::new(AbortableBody { inner, signal: signal.clone() }) as Box<dyn Body>),
                    (body, _) => body,
                };
                Ok(Response { status, status_text, url, headers, body })
            })
        }
    }
}
