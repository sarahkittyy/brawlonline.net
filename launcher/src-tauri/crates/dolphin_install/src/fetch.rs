//! The `fetch` this crate's files are given (`opts.fetch ?? fetch`): a request with its own
//! headers and an abort signal, and the answer as far as they read it (`status`, `url`, headers,
//! the body piece by piece). Not a file of the TypeScript.
//!
//! - [`NodeFetch`]: Node's fetch (`ppo_common::node_fetch`: ppo-http's undici, byte for byte).
//! - [`WithLocalFiles`]: brawlback/local_fetch.ts, which tests and staging use to read release
//!   zips from this computer: `file:` addresses answered as a web server would, byte ranges
//!   included.

use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::BoxFuture;
pub use ppo_common::download::Body;
use ppo_common::fetch_error::JsError;
pub use ppo_dolphin_base::abort::{AbortController, AbortSignal};
use std::io::{Read, Seek, SeekFrom};

/// `fetch(url, { headers, signal })`.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub url: &'a str,
    /// The request's own headers (`Range`), or none.
    pub headers: &'a [(&'static str, String)],
    pub signal: Option<&'a AbortSignal>,
}

/// What `fetch` answers.
pub struct Response {
    pub status: u16,
    /// `response.statusText`.
    pub status_text: String,
    /// `response.url`: the address the answer came from, after redirects; "" where there is none
    /// (a `new Response(...)` of a stand-in).
    pub url: String,
    /// The headers, names in lowercase.
    pub headers: Vec<(String, String)>,
    /// `response.body`.
    pub body: Option<Box<dyn Body>>,
}

impl Response {
    /// `response.headers.get(name)` (`name` in lowercase).
    pub fn header(&self, name: &str) -> Option<String> {
        let values: Vec<&str> = self.headers.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect();
        if values.is_empty() {
            None
        } else {
            Some(values.join(", "))
        }
    }

    /// `response.ok`.
    pub fn ok(&self) -> bool {
        (200..=299).contains(&self.status)
    }

    /// `Buffer.from(await response.arrayBuffer())`.
    pub async fn array_buffer(mut self) -> InstallResult<Vec<u8>> {
        let mut all = Vec::new();
        if let Some(body) = self.body.as_mut() {
            while let Some(piece) = body.chunk().await? {
                all.extend_from_slice(&piece);
            }
        }
        Ok(all)
    }

    /// `await response.text()`.
    pub async fn text(self) -> InstallResult<String> {
        let bytes = self.array_buffer().await?;
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// `typeof fetch`.
pub trait Fetch: Send + Sync {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>>;

    /// `fetch(url, { redirect: "manual" })` (brawlback/install.ts's look at GitHub's release page):
    /// a 3xx is the answer itself, with its `location`, not where it sends to. By default the
    /// request as `fetch` makes it, as a stand-in `fetchFn` that reads no `redirect` answers it;
    /// [`NodeFetch`] sends it with Node's `redirect: "manual"`.
    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        self.fetch(Request { url, headers: &[], signal: None })
    }
}

/// What an aborted signal throws (`signal.throwIfAborted()`, a fetch that was aborted):
/// `DOMException [AbortError]: This operation was aborted`.
pub fn abort_error() -> InstallError {
    InstallError::of(ErrorKind::Abort, "This operation was aborted")
}

/// `signal?.throwIfAborted()`.
pub fn throw_if_aborted(signal: Option<&AbortSignal>) -> InstallResult<()> {
    match signal {
        Some(signal) if signal.aborted() => Err(abort_error()),
        _ => Ok(()),
    }
}

/// A body whose reads end with the abort error once the signal is aborted.
struct AbortableBody {
    inner: Box<dyn Body>,
    signal: AbortSignal,
}

impl Body for AbortableBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            tokio::select! {
                biased;
                () = self.signal.cancelled() => Err(JsError::error("This operation was aborted")),
                piece = self.inner.chunk() => piece,
            }
        })
    }
}

/// Node's `fetch`.
pub struct NodeFetch;

impl Fetch for NodeFetch {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            throw_if_aborted(request.signal)?;
            let headers = request.headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
            let sent = ppo_common::node_fetch::NodeFetch.get_with(request.url, headers);
            let response = match request.signal {
                None => sent.await?,
                Some(signal) => tokio::select! {
                    biased;
                    () = signal.cancelled() => return Err(abort_error()),
                    response = sent => response?,
                },
            };
            let body = match (response.body, request.signal) {
                (Some(inner), Some(signal)) => Some(Box::new(AbortableBody { inner, signal: signal.clone() }) as Box<dyn Body>),
                (body, _) => body,
            };
            Ok(Response {
                status: response.status,
                status_text: response.status_text,
                url: response.url,
                headers: response.headers,
                body,
            })
        })
    }

    /// Node's fetch with `redirect: "manual"` (`ppo_common::node_fetch`, ppo-http's undici: the 3xx
    /// handed on with its `location`, the request and its errors as Node's).
    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            use ppo_common::node_fetch::{Redirect, RequestInit};
            let answer = ppo_common::node_fetch::NodeFetch.request(url, RequestInit { redirect: Redirect::Manual, ..RequestInit::default() }).await?;
            Ok(Response { status: answer.status, status_text: answer.status_text, url: answer.url, headers: answer.headers, body: answer.body })
        })
    }
}

/// A file's bytes from `start` to `end` (both included), read in the pieces `fs.createReadStream` reads.
struct FileBody {
    file: std::fs::File,
    left: u64,
    signal: Option<AbortSignal>,
}

/// `fs.createReadStream`'s `highWaterMark`.
pub(crate) const READ_STREAM_BYTES: usize = 64 * 1024;

impl Body for FileBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move {
            if self.signal.as_ref().is_some_and(AbortSignal::aborted) {
                // (the stream destroyed under the answer)
                return Err(JsError::error("This operation was aborted"));
            }
            if self.left == 0 {
                return Ok(None);
            }
            let mut piece = vec![0u8; READ_STREAM_BYTES.min(self.left as usize)];
            let n = self.file.read(&mut piece).map_err(|err| JsError::error(err.to_string()))?;
            if n == 0 {
                return Ok(None);
            }
            piece.truncate(n);
            self.left -= n as u64;
            Ok(Some(piece))
        })
    }
}

/// A body of bytes at hand.
struct BytesBody(Option<Vec<u8>>);

impl Body for BytesBody {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { Ok(self.0.take()) })
    }
}

/// `withLocalFiles(inner)`: `inner` for everything but `file:` addresses.
pub struct WithLocalFiles<'f>(pub &'f dyn Fetch);

/// `/^bytes=(\d*)-(\d*)$/.exec(range)`.
fn parse_range(range: &str) -> Option<(&str, &str)> {
    let (start, end) = range.strip_prefix("bytes=")?.split_once('-')?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (digits(start) && digits(end)).then_some((start, end))
}

impl Fetch for WithLocalFiles<'_> {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        Box::pin(async move {
            if !request.url.starts_with("file:") {
                return self.0.fetch(request).await;
            }
            let file = url::Url::parse(request.url)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .ok_or_else(|| InstallError::of(ErrorKind::Type, "The URL must be of scheme file").with_code("ERR_INVALID_URL_SCHEME"))?;
            let meta = std::fs::metadata(&file).map_err(|err| InstallError::io(&err, "stat", &file))?;
            let size = meta.len();
            let answer = |status: u16, headers: Vec<(String, String)>, body: Option<Box<dyn Body>>| Response {
                status,
                status_text: String::new(),
                url: String::new(),
                headers,
                body,
            };
            let range = request.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("range")).map_or("", |(_, value)| value.as_str());
            let open = || std::fs::File::open(&file).map_err(|err| InstallError::io(&err, "open", &file));
            let Some((first, last)) = parse_range(range) else {
                let body = FileBody { file: open()?, left: size, signal: None };
                return Ok(answer(200, vec![("content-length".into(), size.to_string())], Some(Box::new(body))));
            };
            if first.is_empty() {
                // "The last N bytes": refused, as GitHub's release downloads refuse it.
                return Ok(answer(501, Vec::new(), Some(Box::new(BytesBody(Some(b"Unsupported client range".to_vec()))))));
            }
            let start: u64 = first.parse().unwrap_or(u64::MAX);
            let end: u64 = if last.is_empty() { size.saturating_sub(1) } else { last.parse().unwrap_or(u64::MAX).min(size.saturating_sub(1)) };
            if start >= size || start > end {
                return Ok(answer(416, vec![("content-range".into(), format!("bytes */{size}"))], None));
            }
            let mut handle = open()?;
            handle.seek(SeekFrom::Start(start)).map_err(|err| InstallError::io_call(&err, "read"))?;
            // (a signal that is aborted already has no "abort" event to come: the answer is then read whole)
            let body = FileBody { file: handle, left: end - start + 1, signal: request.signal.filter(|signal| !signal.aborted()).cloned() };
            Ok(answer(
                206,
                vec![("content-range".into(), format!("bytes {start}-{end}/{size}")), ("content-length".into(), (end - start + 1).to_string())],
                Some(Box::new(body)),
            ))
        })
    }

    /// `inner(input, init)` with `init` `{ redirect: "manual" }`; a `file:` address is answered as
    /// above (local_fetch.ts reads no `redirect`).
    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        if url.starts_with("file:") {
            self.fetch(Request { url, headers: &[], signal: None })
        } else {
            self.0.fetch_manual(url)
        }
    }
}
