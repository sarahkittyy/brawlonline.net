//! Node's global `fetch` (undici 6, Node 20.19.1 in Electron 34) as a server sees it and as a caller reads it.
//!
//! The request (tests/golden/node_stacks.json): `host`, `connection: keep-alive` (`close` for HEAD or when the
//! caller says so), the caller's headers in their order with the case of the first of each name and repeats
//! joined with ", " (a `Headers` object the same), `content-type: text/plain;charset=UTF-8` for a
//! text body without one, then each that the caller did not set: `accept: */*`, `accept-language: *`;
//! `sec-fetch-mode: cors` always (in the caller's place if it set one), `user-agent: node`, `pragma` and
//! `cache-control` for some cache modes, `accept-encoding` (`identity` with a Range, else `gzip, deflate`, or
//! `br, gzip, deflate` over https), and `content-length` (or `transfer-encoding: chunked`) last. The caller's
//! `host` and `content-length` are dropped; `connection` other than close/keep-alive, `transfer-encoding`,
//! `keep-alive`, `upgrade` and `expect` are refused. HTTP/1.1 only; ALPN `http/1.1` over TLS.

use crate::conn::{tls_config, ConnectError, Pool, Trust};
use crate::decode::{Codings, Decoders};
use crate::error::HttpError;
use crate::exchange::{send, Dialer, Origin, RawBody, SendError, Wire};
use crate::parse::{BodyError, Head, ReadError, Reader};
use crate::signal::{aborted, Signal};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// undici's connect timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// undici's `keepAliveTimeout` (when the answer names none) and the threshold taken off a server's.
const KEEP_ALIVE: Duration = Duration::from_secs(4);
const KEEP_ALIVE_THRESHOLD: Duration = Duration::from_secs(1);
const MAX_REDIRECTS: usize = 20;
/// The Fetch standard's bad ports, as undici 6 in Node 20.19.1 has them (`badPorts`): a request to one fails
/// with `TypeError: fetch failed`, cause `Error: bad port`, before it connects (tests/golden/node_stacks.json).
/// A URL whose port is its scheme's default has no port here, as in undici.
pub const BAD_PORTS: [u16; 82] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465,
    512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668,
    6669, 6679, 6697, 10080,
];

/// How the caller gave its headers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum HeadersInit {
    #[default]
    None,
    /// An array of pairs or a plain object (its keys in order).
    List(Vec<(String, String)>),
    /// A `Headers` object made from these pairs: `new Request` takes its list as it is (insertion order, the case
    /// of the first of each name), so it is written as `List` is.
    Headers(Vec<(String, String)>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A string.
    Text(String),
    /// A `Uint8Array` / `Buffer`.
    Bytes(Vec<u8>),
    /// A `ReadableStream` (with `duplex: "half"`), as its pieces.
    Stream(Vec<Vec<u8>>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Redirect {
    #[default]
    Follow,
    Manual,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cache {
    #[default]
    Default,
    NoStore,
    Reload,
    NoCache,
    ForceCache,
    OnlyIfCached,
}

/// `fetch(url, init)`'s `init`.
#[derive(Clone, Debug, Default)]
pub struct RequestInit {
    pub method: Option<String>,
    pub headers: HeadersInit,
    pub body: Option<Body>,
    pub redirect: Redirect,
    pub cache: Cache,
    pub signal: Option<Signal>,
}

/// undici's HeadersList: lower-case name to (name as first given, value), in insertion order.
#[derive(Clone, Debug, Default)]
struct HeadersList(Vec<(String, String, Vec<u8>)>);

impl HeadersList {
    fn position(&self, lower: &str) -> Option<usize> {
        self.0.iter().position(|(l, _, _)| l == lower)
    }
    fn contains(&self, lower: &str) -> bool {
        self.position(lower).is_some()
    }
    fn append(&mut self, name: &str, value: &[u8]) {
        let lower = name.to_ascii_lowercase();
        match self.position(&lower) {
            Some(i) => {
                let entry = &mut self.0[i].2;
                entry.extend_from_slice(b", ");
                entry.extend_from_slice(value);
            }
            None => self.0.push((lower, name.to_owned(), value.to_vec())),
        }
    }
    fn set(&mut self, name: &str, value: &[u8]) {
        let lower = name.to_ascii_lowercase();
        match self.position(&lower) {
            Some(i) => self.0[i] = (lower, name.to_owned(), value.to_vec()),
            None => self.0.push((lower, name.to_owned(), value.to_vec())),
        }
    }
    fn delete(&mut self, lower: &str) {
        self.0.retain(|(l, _, _)| l != lower);
    }
}

/// A header value as the bytes undici sends: the TypeError for a character past U+00FF.
fn byte_string(value: &str) -> Result<Vec<u8>, HttpError> {
    let mut bytes = Vec::with_capacity(value.len());
    for (index, unit) in value.encode_utf16().enumerate() {
        if unit > 255 {
            return Err(HttpError::type_error(format!(
                "Cannot convert argument to a ByteString because the character at index {index} has a value of {unit} which is greater than 255."
            )));
        }
        bytes.push(unit as u8);
    }
    Ok(bytes)
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

/// `Headers.append`'s checks and normalisation.
fn checked(name: &str, value: &[u8]) -> Result<Vec<u8>, HttpError> {
    let ws = |b: &u8| matches!(*b, b'\t' | b'\n' | b'\r' | b' ');
    let start = value.iter().position(|b| !ws(b)).unwrap_or(value.len());
    let end = value.iter().rposition(|b| !ws(b)).map_or(start, |last| last + 1);
    let value = &value[start..end];
    if name.is_empty() || !name.bytes().all(crate::parse::is_token) {
        return Err(HttpError::type_error(format!("Headers.append: \"{name}\" is an invalid header name.")));
    }
    if value.iter().any(|b| matches!(*b, 0 | b'\n' | b'\r')) {
        return Err(HttpError::type_error(format!("Headers.append: \"{}\" is an invalid header value.", latin1(value))));
    }
    Ok(value.to_vec())
}

fn list_of(init: &HeadersInit) -> Result<HeadersList, HttpError> {
    let pairs = match init {
        HeadersInit::None => return Ok(HeadersList::default()),
        HeadersInit::List(pairs) | HeadersInit::Headers(pairs) => pairs,
    };
    let mut converted = Vec::with_capacity(pairs.len());
    for (name, value) in pairs {
        converted.push((name.as_str(), byte_string(value)?));
    }
    let mut list = HeadersList::default();
    for (name, value) in converted {
        let value = checked(name, &value)?;
        list.append(name, &value);
    }
    Ok(list)
}

/// An answer, once its head is there.
pub struct Response {
    pub status: u16,
    pub status_text: String,
    /// The last URL asked, without its fragment.
    pub url: String,
    pub redirected: bool,
    /// "basic", or "cors" after a redirect to another origin.
    pub kind: &'static str,
    /// `[...response.headers]`: lower-case names, sorted, repeats joined with ", " (each `set-cookie` alone).
    pub headers: Vec<(String, String)>,
    /// The answer's header lines as they came.
    pub raw_headers: Vec<(String, String)>,
    body: Option<ResponseBody>,
}

struct ResponseBody {
    raw: RawBody,
    decoders: Option<Decoders>,
    signal: Option<Signal>,
    ended: bool,
}

impl Response {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `response.headers.get(name)`.
    pub fn header(&self, name: &str) -> Option<&str> {
        let lower = name.to_ascii_lowercase();
        let mut found = self.headers.iter().filter(|(n, _)| *n == lower).map(|(_, v)| v.as_str());
        found.next()
    }

    pub fn has_body(&self) -> bool {
        self.body.is_some()
    }

    /// The next piece of the body (unpacked), None at its end; the TypeError `terminated` (or the signal's
    /// DOMException) when it cannot be read on.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        let Some(body) = self.body.as_mut() else {
            return Ok(None);
        };
        loop {
            if body.ended {
                return Ok(None);
            }
            if let Some(reason) = body.signal.as_ref().and_then(Signal::reason) {
                return Err(reason.error());
            }
            let piece = tokio::select! {
                piece = body.raw.next() => piece,
                reason = aborted(&mut body.signal) => return Err(reason.error()),
            };
            let piece = piece.map_err(body_error)?;
            let out = match (piece, body.decoders.as_mut()) {
                (Some(piece), None) => piece,
                (Some(piece), Some(decoders)) => decoders.push(&piece).map_err(zlib_terminated)?,
                (None, decoders) => {
                    body.ended = true;
                    match decoders {
                        Some(decoders) => decoders.finish().map_err(zlib_terminated)?,
                        None => Vec::new(),
                    }
                }
            };
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }

    /// `await response.arrayBuffer()`.
    pub async fn bytes(&mut self) -> Result<Vec<u8>, HttpError> {
        let mut all = Vec::new();
        while let Some(piece) = self.chunk().await? {
            all.extend_from_slice(&piece);
        }
        Ok(all)
    }

    /// `await response.text()`: UTF-8 (what is none becomes U+FFFD), without a byte order mark.
    pub async fn text(&mut self) -> Result<String, HttpError> {
        let bytes = self.bytes().await?;
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn zlib_terminated(err: crate::decode::DecodeError) -> HttpError {
    HttpError::terminated(HttpError::error(err.message).with_code(err.code))
}

fn parser_error(r: crate::parse::Refused) -> HttpError {
    HttpError::new("HTTPParserError", format!("Response does not match the HTTP/1.1 protocol ({})", r.reason)).with_code(r.code)
}

fn socket_closed() -> HttpError {
    HttpError::new("SocketError", "other side closed").with_code("UND_ERR_SOCKET")
}

fn io_cause(syscall: &str, err: &std::io::Error) -> HttpError {
    let code = crate::errno::code_of(err);
    HttpError::error(format!("{syscall} {code}")).with_code(code)
}

fn body_error(err: BodyError) -> HttpError {
    HttpError::terminated(match err {
        BodyError::LengthMismatch => HttpError::new("ResponseContentLengthMismatchError", "Response body length does not match content-length header")
            .with_code("UND_ERR_RES_CONTENT_LENGTH_MISMATCH"),
        BodyError::Closed => socket_closed(),
        BodyError::Refused(r) => parser_error(r),
        BodyError::Io(err) => io_cause("read", &err),
    })
}

/// What `fetch failed` says when no answer came.
fn send_error(err: SendError, origin: &Origin) -> HttpError {
    HttpError::fetch_failed(match err {
        SendError::Connect(ConnectError::NotFound) => {
            HttpError::error(format!("getaddrinfo ENOTFOUND {}", origin.host)).with_code("ENOTFOUND")
        }
        SendError::Connect(ConnectError::Timeout { attempted }) => {
            let ms = CONNECT_TIMEOUT.as_millis();
            HttpError::new("ConnectTimeoutError", format!("Connect Timeout Error ({attempted}, timeout: {ms}ms)")).with_code("UND_ERR_CONNECT_TIMEOUT")
        }
        SendError::Connect(ConnectError::Connect(address, err)) => {
            let code = crate::errno::code_of(&err);
            HttpError::error(format!("connect {code} {}:{}", address.ip(), address.port())).with_code(code)
        }
        SendError::Connect(ConnectError::Tls(err)) => HttpError::error(err.to_string()),
        SendError::Connect(ConnectError::Path(path, err)) => {
            let code = crate::errno::code_of(&err);
            HttpError::error(format!("connect {code} {path}")).with_code(code)
        }
        SendError::Read(ReadError::Closed) => socket_closed(),
        SendError::Read(ReadError::Refused(r)) => parser_error(r),
        SendError::Read(ReadError::Io(err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => socket_closed(),
        SendError::Read(ReadError::Io(err)) => io_cause("read", &err),
    })
}

/// Node's global fetch: one per process (its connection pool is the global dispatcher's).
pub struct Fetch {
    dialer: Dialer,
}

impl Default for Fetch {
    fn default() -> Self {
        Self::new(Trust::default())
    }
}

/// The method as `new Request` takes it.
fn normalized_method(method: &str) -> Result<String, HttpError> {
    if method.is_empty() || !method.bytes().all(crate::parse::is_token) {
        return Err(HttpError::type_error(format!("'{method}' is not a valid HTTP method.")));
    }
    let upper = method.to_ascii_uppercase();
    if matches!(upper.as_str(), "CONNECT" | "TRACE" | "TRACK") {
        return Err(HttpError::type_error(format!("'{upper}' HTTP method is unsupported.")));
    }
    Ok(if matches!(upper.as_str(), "DELETE" | "GET" | "HEAD" | "OPTIONS" | "POST" | "PUT") { upper } else { method.to_owned() })
}

/// The request line and headers undici's client writes for one hop.
struct Hop {
    head: Vec<u8>,
    reset: bool,
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

fn target(url: &Url) -> String {
    let mut out = url.path().to_owned();
    if let Some(query) = url.query() {
        out.push('?');
        out.push_str(query);
    }
    out
}

fn write_hop(method: &str, url: &Url, list: &HeadersList, body: &Option<Body>) -> Result<Hop, HttpError> {
    let invalid_arg = |message: String| HttpError::fetch_failed(HttpError::new("InvalidArgumentError", message).with_code("UND_ERR_INVALID_ARG"));
    let mut reset = method == "HEAD";
    let mut lines = Vec::new();
    for (lower, name, value) in &list.0 {
        if value.iter().any(|b| (*b < 0x20 && *b != b'\t') || *b == 0x7f) {
            return Err(invalid_arg(format!("invalid {name} header")));
        }
        match lower.as_str() {
            "host" | "content-length" => {}
            "connection" => match latin1(value).to_ascii_lowercase().as_str() {
                "close" => reset = true,
                "keep-alive" => {}
                _ => return Err(invalid_arg("invalid connection header".to_owned())),
            },
            "transfer-encoding" | "keep-alive" | "upgrade" => return Err(invalid_arg(format!("invalid {lower} header"))),
            "expect" => {
                return Err(HttpError::fetch_failed(HttpError::new("NotSupportedError", "expect header not supported").with_code("UND_ERR_NOT_SUPPORTED")))
            }
            _ => {
                lines.extend_from_slice(name.as_bytes());
                lines.extend_from_slice(b": ");
                lines.extend_from_slice(value);
                lines.extend_from_slice(b"\r\n");
            }
        }
    }
    let mut head = format!("{method} {} HTTP/1.1\r\nhost: {}\r\nconnection: {}\r\n", target(url), host_header(url), if reset { "close" } else { "keep-alive" }).into_bytes();
    head.extend_from_slice(&lines);
    match body {
        Some(Body::Text(text)) => head.extend_from_slice(format!("content-length: {}\r\n", text.len()).as_bytes()),
        Some(Body::Bytes(bytes)) => head.extend_from_slice(format!("content-length: {}\r\n", bytes.len()).as_bytes()),
        Some(Body::Stream(_)) => head.extend_from_slice(b"transfer-encoding: chunked\r\n"),
        None if matches!(method, "PUT" | "POST" | "PATCH" | "QUERY" | "PROPFIND" | "PROPPATCH") => head.extend_from_slice(b"content-length: 0\r\n"),
        None => {}
    }
    head.extend_from_slice(b"\r\n");
    Ok(Hop { head, reset })
}

fn wire_of(body: &Option<Body>) -> Wire {
    match body {
        None => Wire::None,
        Some(Body::Text(text)) => Wire::Bytes(text.as_bytes().to_vec()),
        Some(Body::Bytes(bytes)) => Wire::Bytes(bytes.clone()),
        Some(Body::Stream(pieces)) => Wire::Chunked(pieces.clone()),
    }
}

/// How long undici keeps a connection after this answer.
fn keep_for(head: &Head, reset: bool) -> Duration {
    if reset || !head.keep_alive() {
        return Duration::ZERO;
    }
    for value in head.values("keep-alive") {
        let text = latin1(value);
        if let Some(seconds) = text.split(',').find_map(|part| part.trim().strip_prefix("timeout=").and_then(|s| s.trim().parse::<u64>().ok())) {
            return Duration::from_secs(seconds).saturating_sub(KEEP_ALIVE_THRESHOLD);
        }
    }
    KEEP_ALIVE
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
}

fn without_fragment(url: &Url) -> String {
    let mut url = url.clone();
    url.set_fragment(None);
    url.to_string()
}

impl Fetch {
    pub fn new(trust: Trust) -> Self {
        Fetch {
            dialer: Dialer {
                pool: Arc::new(Pool::with_settle(Duration::from_millis(2))),
                tls: tls_config(&trust, &[b"http/1.1"]),
                connect_timeout: CONNECT_TIMEOUT,
                tls_in_connect_timeout: true,
                socket_path: None,
            },
        }
    }

    /// `fetch` on an undici `Agent({ connect: { socketPath } })` (the dispatcher a script gives fetch to reach a
    /// server behind a named pipe or Unix socket): the same requests, each plain connection made to `path`.
    pub fn with_socket_path(path: impl Into<String>) -> Self {
        let mut fetch = Self::new(Trust::default());
        fetch.dialer.socket_path = Some(path.into());
        fetch
    }

    /// `fetch(url, init)`: the answer once its head is there (redirects followed as asked), or what it throws.
    pub async fn fetch(&self, url: &str, init: RequestInit) -> Result<Response, HttpError> {
        let mut signal = init.signal.clone();
        if let Some(reason) = signal.as_ref().and_then(Signal::reason) {
            return Err(reason.error());
        }
        tokio::select! {
            out = self.fetch_inner(url, init) => out,
            reason = aborted(&mut signal) => Err(reason.error()),
        }
    }

    async fn fetch_inner(&self, url: &str, init: RequestInit) -> Result<Response, HttpError> {
        // new Request(url, init)
        let Ok(mut current) = Url::parse(url) else {
            return Err(HttpError::type_error(format!("Failed to parse URL from {url}"))
                .with_cause(HttpError::type_error("Invalid URL").with_code("ERR_INVALID_URL")));
        };
        if !current.username().is_empty() || current.password().is_some() {
            return Err(HttpError::type_error(format!("Request cannot be constructed from a URL that includes credentials: {url}")));
        }
        let mut method = normalized_method(init.method.as_deref().unwrap_or("GET"))?;
        if init.cache == Cache::OnlyIfCached {
            return Err(HttpError::type_error("'only-if-cached' can be set only with 'same-origin' mode"));
        }
        let mut list = list_of(&init.headers)?;
        let mut body = init.body.clone();
        if body.is_some() && matches!(method.as_str(), "GET" | "HEAD") {
            return Err(HttpError::type_error("Request with GET/HEAD method cannot have body."));
        }
        if matches!(body, Some(Body::Text(_))) && !list.contains("content-type") {
            list.append("content-type", b"text/plain;charset=UTF-8");
        }
        // fetching()
        if !matches!(current.scheme(), "http" | "https") {
            return Err(HttpError::fetch_failed(HttpError::error("unknown scheme")));
        }
        if !list.contains("accept") {
            list.append("accept", b"*/*");
        }
        if !list.contains("accept-language") {
            list.append("accept-language", b"*");
        }
        let mut urls = vec![current.clone()];
        let mut tainted = false;
        loop {
            // mainFetch: a bad port is refused before anything is sent, for every hop.
            if current.port().is_some_and(|port| BAD_PORTS.contains(&port)) {
                return Err(HttpError::fetch_failed(HttpError::error("bad port")));
            }
            // httpNetworkOrCacheFetch, on a copy of the request's headers.
            let mut hop_list = list.clone();
            hop_list.set("sec-fetch-mode", b"cors");
            if !hop_list.contains("user-agent") {
                hop_list.append("user-agent", b"node");
            }
            match init.cache {
                Cache::NoStore | Cache::Reload => {
                    if !hop_list.contains("pragma") {
                        hop_list.append("pragma", b"no-cache");
                    }
                    if !hop_list.contains("cache-control") {
                        hop_list.append("cache-control", b"no-cache");
                    }
                }
                Cache::NoCache if !hop_list.contains("cache-control") => hop_list.append("cache-control", b"max-age=0"),
                _ => {}
            }
            if hop_list.contains("range") {
                hop_list.append("accept-encoding", b"identity");
            }
            if !hop_list.contains("accept-encoding") {
                hop_list.append("accept-encoding", if current.scheme() == "https" { b"br, gzip, deflate" } else { b"gzip, deflate" });
            }
            let hop = write_hop(&method, &current, &hop_list, &body)?;
            let origin = Origin::of(&current);
            let (conn, head) = send(&self.dialer, &origin, &hop.head, &wire_of(&body), true).await.map_err(|e| send_error(e, &origin))?;
            if head.status < 100 {
                return Err(HttpError::fetch_failed(HttpError::new("AssertionError", "false == true").with_code("ERR_ASSERTION")));
            }
            if head.status < 200 {
                return Err(HttpError::fetch_failed(HttpError::new("SocketError", "bad response").with_code("UND_ERR_SOCKET")));
            }
            let framing = Reader::<crate::conn::Stream>::framing(&head, &method).map_err(|e| send_error(SendError::Read(e), &origin))?;
            let mut raw = RawBody::new(conn, framing, self.dialer.pool.clone(), &origin, keep_for(&head, hop.reset));
            let redirect = matches!(head.status, 301 | 302 | 303 | 307 | 308);
            let location = head.values("location").next().map(latin1);
            if redirect && location.is_some() && init.redirect != Redirect::Manual {
                if init.redirect == Redirect::Error {
                    return Err(HttpError::fetch_failed(HttpError::error("unexpected redirect")));
                }
                raw.drain().await;
                let location = location.unwrap_or_default();
                let next = match current.join(&location) {
                    Ok(next) => next,
                    Err(_) => return Err(HttpError::fetch_failed(HttpError::type_error("Invalid URL").with_code("ERR_INVALID_URL"))),
                };
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(HttpError::fetch_failed(HttpError::error("URL scheme must be a HTTP(S) scheme")));
                }
                if urls.len() - 1 == MAX_REDIRECTS {
                    return Err(HttpError::fetch_failed(HttpError::error("redirect count exceeded")));
                }
                if !next.username().is_empty() || next.password().is_some() {
                    return Err(HttpError::fetch_failed(HttpError::error("cross origin not allowed for request mode \"cors\"")));
                }
                let to_get = (matches!(head.status, 301 | 302) && method == "POST") || (head.status == 303 && !matches!(method.as_str(), "GET" | "HEAD"));
                if to_get {
                    method = "GET".to_owned();
                    body = None;
                    for name in ["content-encoding", "content-language", "content-location", "content-type"] {
                        list.delete(name);
                    }
                } else if matches!(&body, Some(Body::Bytes(bytes)) if !bytes.is_empty()) {
                    // The Uint8Array's buffer went with the first request (an empty one has none to lose: it is
                    // sent again, ppo-accounts' wire.json "308 on an upload of nothing").
                    return Err(HttpError::fetch_failed(HttpError::type_error("Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer")));
                }
                if !same_origin(&current, &next) {
                    for name in ["authorization", "proxy-authorization", "cookie", "host"] {
                        list.delete(name);
                    }
                    tainted = true;
                }
                current = next;
                urls.push(current.clone());
                continue;
            }
            let null_body = matches!(head.status, 101 | 204 | 205 | 304) || method == "HEAD";
            let decoders = if null_body {
                None
            } else {
                let encoding: Vec<String> = head.values("content-encoding").map(latin1).collect();
                if encoding.is_empty() {
                    None
                } else {
                    Decoders::for_encoding(&encoding.join(", "), Codings::Undici)
                }
            };
            if null_body {
                raw.drain().await;
            }
            return Ok(Response {
                status: head.status,
                status_text: latin1(&head.reason),
                url: without_fragment(&current),
                redirected: urls.len() > 1,
                kind: if tainted { "cors" } else { "basic" },
                headers: fetch_headers(&head),
                raw_headers: head.headers.iter().map(|(n, v)| (latin1(n), latin1(v))).collect(),
                body: (!null_body).then_some(ResponseBody { raw, decoders, signal: init.signal.clone(), ended: false }),
            });
        }
    }
}

/// `[...headers]` of an answer: lower-case names sorted, repeats joined, each `set-cookie` on its own.
pub fn fetch_headers(head: &Head) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = Vec::new();
    let mut cookies = Vec::new();
    for (name, value) in &head.headers {
        let lower = latin1(name).to_ascii_lowercase();
        let value = latin1(value);
        if lower == "set-cookie" {
            cookies.push(value);
            continue;
        }
        match list.iter_mut().find(|(n, _)| *n == lower) {
            Some(entry) => {
                entry.1.push_str(", ");
                entry.1.push_str(&value);
            }
            None => list.push((lower, value)),
        }
    }
    list.extend(cookies.into_iter().map(|c| ("set-cookie".to_owned(), c)));
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list
}
