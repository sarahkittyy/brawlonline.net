//! Electron's `net` (Chromium's network stack, Electron 34 / Chromium 132) as the launcher uses it:
//! `net.fetch` in the default session (search_game_art.ts) and `net.request` in electron-updater's session.
//!
//! The request (tests/golden/electron_net.json): `Host`, `Connection: keep-alive`, `Content-Length` for a
//! body (and 0 for a POST or PUT without one), the caller's headers (`net.fetch`: lower case, sorted, repeats
//! joined; `net.request`: in `setHeader` order, a name set again keeps its place and takes the new case and
//! value), `Sec-Fetch-Site: none`, `Sec-Fetch-Mode: no-cors`, `Sec-Fetch-Dest: empty`, then each the caller did
//! not set: `User-Agent` (the session's), `Accept-Encoding` (`gzip, deflate, br, zstd`; `identity` with a
//! Range), `Accept-Language` (the app's locale); `net.fetch` moves a Range after these and sends the session's
//! cookies last (`net.request` neither sends nor keeps cookies: `useSessionCookies` is off).
//!
//! Over TLS, ALPN offers `h2, http/1.1`; when the server picks h2 the request goes over HTTP/2 (`h2.rs`,
//! tests/golden/electron_h2.json): the same lines lower-cased after `:method`, `:authority`, `:scheme`,
//! `:path`, then `priority: u=4, i`, on one connection per origin with concurrent streams. A server that
//! answers HTTP_1_1_REQUIRED is asked over HTTP/1.1, with ALPN `http/1.1` only, from then on.
//!
//! Not as Chromium: no proxy, no HTTP cache, cookies kept in memory only (PORT_NOTES.md, "Deviations").

use crate::conn::{connect, tls_config, ConnectError, Connector, Pool, Stream, Trust};
use crate::decode::{Codings, Decoders};
use crate::error::HttpError;
use crate::exchange::{send, send_on, Dialer, Origin, RawBody, SendError, Wire};
use crate::h2;
use crate::parse::{BodyError, Head, ReadError, Reader};
use crate::signal::{aborted, Signal};
use crate::undici::{fetch_headers, Redirect};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use url::Url;

const MAX_REDIRECTS: usize = 20;
/// Chromium keeps a socket that has carried a request for 5 minutes.
const USED_IDLE: Duration = Duration::from_secs(300);

/// Which API makes the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    Fetch,
    Request,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Cookie {
    host: String,
    domain: bool,
    path: String,
    name: String,
    value: String,
}

/// A session (`session.defaultSession`, `session.fromPartition(...)`).
pub struct NetSession {
    dialer: Dialer,
    pub user_agent: String,
    pub accept_language: String,
    cookies: Mutex<Vec<Cookie>>,
    /// The HTTP/2 connection of each origin (`https://host:port`).
    h2: tokio::sync::Mutex<HashMap<String, h2::Connection>>,
    /// Origins that answered HTTP_1_1_REQUIRED (Chromium's HttpServerProperties).
    http11: Mutex<HashSet<String>>,
    tls_http11: Arc<rustls::ClientConfig>,
}

/// A call of `net.fetch` or `net.request`.
#[derive(Clone, Debug, Default)]
pub struct NetCall {
    pub method: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// The body was given as text (`net.fetch` types it `text/plain;charset=UTF-8` when no Content-Type is set).
    pub text: bool,
    pub redirect: Redirect,
    pub signal: Option<Signal>,
}

/// `net.request`'s `redirect` event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedirectEvent {
    pub status_code: u16,
    pub method: String,
    pub redirect_url: String,
    /// Lower-case names, each with its values, in the order they came.
    pub response_headers: Vec<(String, Vec<String>)>,
}

/// An answer, once its head is there.
pub struct NetResponse {
    pub status: u16,
    pub status_text: String,
    pub http_version: String,
    /// `net.fetch`'s `[...response.headers]`.
    pub headers: Vec<(String, String)>,
    /// `net.request`'s `rawHeaders`.
    pub raw_headers: Vec<(String, String)>,
    /// `net.request`'s `redirect` events, in order.
    pub redirects: Vec<RedirectEvent>,
    raw: Option<Body>,
    decoders: Option<Decoders>,
    signal: Option<Signal>,
    ended: bool,
    api: Api,
    /// What was read before the answer was handed on (the type sniffing), in order; an empty piece is the end.
    sniffed: std::collections::VecDeque<Result<Vec<u8>, HttpError>>,
}

/// An answer's body as it comes off the connection.
enum Body {
    H1(RawBody),
    H2(h2::Opened),
}

impl Body {
    async fn next(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        match self {
            Body::H1(raw) => raw.next().await.map_err(|err| match err {
                BodyError::LengthMismatch => net_error("ERR_CONTENT_LENGTH_MISMATCH"),
                BodyError::Closed => net_error("ERR_INCOMPLETE_CHUNKED_ENCODING"),
                BodyError::Refused(_) => net_error("ERR_INVALID_CHUNKED_ENCODING"),
                BodyError::Io(_) => net_error("ERR_CONNECTION_RESET"),
            }),
            Body::H2(opened) => match opened.next().await {
                h2::Event::Data(data) => {
                    opened.consumed(data.len());
                    Ok(Some(data))
                }
                h2::Event::End => Ok(None),
                // (a second head after the answer's is not passed on as one: trailers are dropped by the session)
                h2::Event::Head { .. } => Ok(Some(Vec::new())),
                h2::Event::Failed(failure) => Err(h2_error(&failure)),
            },
        }
    }

    async fn drain(&mut self) {
        while let Ok(Some(_)) = self.next().await {}
    }
}

/// How a request goes: HTTP/1.1 (on this connection, or one from the pool or a new one) or HTTP/2.
enum Transport {
    H1(Option<crate::conn::Conn>),
    H2(h2::Connection),
}

/// An HTTP/2 request that did not get an answer's head.
enum H2Outcome {
    /// Not taken by the server: sent again on a new connection.
    Retry,
    /// The server asked for HTTP/1.1: sent again over it.
    Http11,
    Failed(HttpError),
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

/// Chromium 132's restricted ports (`net/base/port_util.cc` `kRestrictedPorts`): the Fetch standard's bad ports
/// without 4190 and 6679, which this Chromium still lets through (tests/golden/electron_net.json, "restricted
/// port"). No switch or policy of the launcher allows one again.
pub const RESTRICTED_PORTS: [u16; 80] = [
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465,
    512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669,
    6697, 10080,
];

fn net_error(name: &str) -> HttpError {
    HttpError::error(format!("net::{name}"))
}

/// A stream's end as Chromium reports it (tests/golden/electron_h2.json): any reset, and any break of the
/// protocol, is ERR_HTTP2_PROTOCOL_ERROR; the connection's end is CLOSED when it ended cleanly, RESET when not.
fn h2_error(failure: &h2::Failure) -> HttpError {
    match failure {
        h2::Failure::Closed => net_error("ERR_CONNECTION_CLOSED"),
        h2::Failure::Reset(_) | h2::Failure::Protocol(_) => net_error("ERR_HTTP2_PROTOCOL_ERROR"),
        h2::Failure::ConnectionReset => net_error("ERR_CONNECTION_RESET"),
        h2::Failure::Retry | h2::Failure::Http11Required => net_error("ERR_HTTP2_PROTOCOL_ERROR"),
    }
}

/// `net.fetch`'s headers of an HTTP/2 answer: by lower-case name, sorted, repeats joined with ", " (Set-Cookie
/// too, where an HTTP/1.1 answer keeps each Set-Cookie apart: tests/golden/electron_h2.json, "cookies").
fn h2_fetch_headers(head: &Head) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = Vec::new();
    for (name, value) in &head.headers {
        let lower = latin1(name).to_ascii_lowercase();
        match list.iter_mut().find(|(n, _)| *n == lower) {
            Some(entry) => {
                entry.1.push_str(", ");
                entry.1.push_str(&latin1(value));
            }
            None => list.push((lower, latin1(value))),
        }
    }
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list
}

fn send_error(err: SendError) -> HttpError {
    match err {
        SendError::Connect(ConnectError::NotFound) => net_error("ERR_NAME_NOT_RESOLVED"),
        SendError::Connect(ConnectError::Timeout { .. }) => net_error("ERR_CONNECTION_TIMED_OUT"),
        SendError::Connect(ConnectError::Connect(_, err)) => match err.kind() {
            std::io::ErrorKind::ConnectionRefused => net_error("ERR_CONNECTION_REFUSED"),
            std::io::ErrorKind::TimedOut => net_error("ERR_CONNECTION_TIMED_OUT"),
            _ => net_error("ERR_CONNECTION_FAILED"),
        },
        SendError::Connect(ConnectError::Tls(_)) => net_error("ERR_CERT_AUTHORITY_INVALID"),
        SendError::Connect(ConnectError::Path(..)) => net_error("ERR_CONNECTION_FAILED"),
        SendError::Read(ReadError::Closed) => net_error("ERR_EMPTY_RESPONSE"),
        SendError::Read(ReadError::Refused(_)) => net_error("ERR_INVALID_HTTP_RESPONSE"),
        SendError::Read(ReadError::Io(_)) => net_error("ERR_CONNECTION_RESET"),
    }
}

fn target(url: &Url) -> String {
    let mut target = url.path().to_owned();
    if let Some(query) = url.query() {
        target.push('?');
        target.push_str(query);
    }
    target
}

/// Whether the network service sniffs the answer's type before handing it on: no type, or one that says
/// nothing (`text/plain`, `application/octet-stream`, `unknown/unknown`, `application/unknown`, `*/*`), unless
/// a type is given with `X-Content-Type-Options: nosniff`.
fn sniffed_type(head: &Head) -> bool {
    let value = head.values("content-type").next().map(latin1).unwrap_or_default();
    let essence = value.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if essence.is_empty() {
        return true;
    }
    if head.values("x-content-type-options").any(|v| latin1(v).trim().eq_ignore_ascii_case("nosniff")) {
        return false;
    }
    matches!(essence.as_str(), "text/plain" | "application/octet-stream" | "unknown/unknown" | "application/unknown" | "*/*")
}

impl NetResponse {
    /// The next piece of the body (unpacked), None at its end.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        if let Some(first) = self.sniffed.pop_front() {
            return match first {
                Ok(piece) if piece.is_empty() => Ok(None),
                other => other.map(Some),
            };
        }
        loop {
            if self.ended {
                return Ok(None);
            }
            let Some(raw) = self.raw.as_mut() else {
                return Ok(None);
            };
            let piece = tokio::select! {
                piece = raw.next() => piece,
                _ = aborted(&mut self.signal) => {
                    self.raw = None;
                    return Err(match self.api {
                        // net.fetch's body is a Node stream: an abort ends it as stream.finished reports it.
                        Api::Fetch => HttpError::new("AbortError", "The operation was aborted")
                            .with_code("ABORT_ERR")
                            .with_cause(HttpError::error("Premature close").with_code("ERR_STREAM_PREMATURE_CLOSE")),
                        Api::Request => HttpError::abort(),
                    });
                }
            };
            let piece = piece?;
            let decode_failed = |_| net_error("ERR_CONTENT_DECODING_FAILED");
            let out = match (piece, self.decoders.as_mut()) {
                (Some(piece), None) => piece,
                (Some(piece), Some(decoders)) => decoders.push(&piece).map_err(decode_failed)?,
                (None, decoders) => {
                    self.ended = true;
                    match decoders {
                        Some(decoders) => decoders.finish().map_err(decode_failed)?,
                        None => Vec::new(),
                    }
                }
            };
            if !out.is_empty() {
                return Ok(Some(out));
            }
        }
    }

    pub async fn bytes(&mut self) -> Result<Vec<u8>, HttpError> {
        let mut all = Vec::new();
        while let Some(piece) = self.chunk().await? {
            all.extend_from_slice(&piece);
        }
        Ok(all)
    }
}

/// The caller's headers as each API hands them to Chromium.
fn caller_headers(api: Api, headers: &[(String, String)]) -> Vec<(String, String)> {
    let mut list: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        let lower = name.to_ascii_lowercase();
        match (api, list.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&lower))) {
            (Api::Fetch, Some(entry)) => {
                entry.1.push_str(", ");
                entry.1.push_str(value.trim());
            }
            (Api::Fetch, None) => list.push((lower, value.trim().to_owned())),
            (Api::Request, Some(entry)) => *entry = (name.clone(), value.clone()),
            (Api::Request, None) => list.push((name.clone(), value.clone())),
        }
    }
    if api == Api::Fetch {
        list.sort_by(|a, b| a.0.cmp(&b.0));
    }
    list
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

impl NetSession {
    /// A session with the user agent and `Accept-Language` Chromium would send for it.
    pub fn new(user_agent: &str, accept_language: &str, trust: Trust) -> Self {
        NetSession {
            dialer: Dialer { pool: Arc::new(Pool::default()), tls: tls_config(&trust, &[b"h2", b"http/1.1"]), connect_timeout: Duration::from_secs(240), tls_in_connect_timeout: false, socket_path: None, connector: Connector::Chromium },
            user_agent: user_agent.to_owned(),
            accept_language: accept_language.to_owned(),
            cookies: Mutex::default(),
            h2: tokio::sync::Mutex::default(),
            http11: Mutex::default(),
            tls_http11: tls_config(&trust, &[b"http/1.1"]),
        }
    }

    /// Forgets an HTTP/2 connection that can take no more streams.
    async fn drop_h2(&self, origin: &Origin, conn: &h2::Connection) {
        let mut sessions = self.h2.lock().await;
        if sessions.get(&origin.key()).is_some_and(|c| c.same(conn)) {
            sessions.remove(&origin.key());
        }
    }

    fn cookie_header(&self, url: &Url) -> Option<String> {
        let host = url.host_str().unwrap_or("");
        let path = url.path();
        let cookies = self.cookies.lock().unwrap();
        let found: Vec<String> = cookies
            .iter()
            .filter(|c| (c.host == host || (c.domain && host.ends_with(&format!(".{}", c.host)))) && path.starts_with(&c.path))
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        (!found.is_empty()).then(|| found.join("; "))
    }

    fn keep_cookies(&self, url: &Url, head: &crate::parse::Head) {
        let host = url.host_str().unwrap_or("").to_owned();
        let default_path = match url.path().rfind('/') {
            Some(0) | None => "/".to_owned(),
            Some(at) => url.path()[..at].to_owned(),
        };
        let mut cookies = self.cookies.lock().unwrap();
        for value in head.values("set-cookie") {
            let text = latin1(value);
            let mut parts = text.split(';');
            let Some((name, value)) = parts.next().and_then(|p| p.split_once('=')) else { continue };
            let mut cookie = Cookie { host: host.clone(), domain: false, path: default_path.clone(), name: name.trim().to_owned(), value: value.trim().to_owned() };
            let mut expired = false;
            for attribute in parts {
                let (key, val) = attribute.split_once('=').unwrap_or((attribute, ""));
                match key.trim().to_ascii_lowercase().as_str() {
                    "path" if val.trim().starts_with('/') => cookie.path = val.trim().to_owned(),
                    "domain" if !val.trim().is_empty() => {
                        cookie.host = val.trim().trim_start_matches('.').to_ascii_lowercase();
                        cookie.domain = true;
                    }
                    "max-age" => expired = val.trim().parse::<i64>().is_ok_and(|n| n <= 0),
                    _ => {}
                }
            }
            cookies.retain(|c| !(c.host == cookie.host && c.path == cookie.path && c.name == cookie.name));
            if !expired {
                cookies.push(cookie);
            }
        }
    }

    /// The request's header lines after `Host` and `Connection`, in Chromium's order and case (HTTP/1.1; HTTP/2
    /// sends them lower-cased after the pseudo-headers, then `priority`).
    fn lines(&self, api: Api, method: &str, url: &Url, headers: &[(String, String)], body: &Option<Vec<u8>>, text: bool) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        match body {
            Some(body) => out.push(("Content-Length".into(), body.len().to_string())),
            None if matches!(method, "POST" | "PUT") => out.push(("Content-Length".into(), "0".into())),
            None => {}
        }
        let mut given = headers.to_vec();
        // The Fetch API types a text body that has no Content-Type (tests/golden/electron_h2.json, "PATCH with a body").
        if api == Api::Fetch && text && body.is_some() && !given.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type")) {
            given.push(("content-type".into(), "text/plain;charset=UTF-8".into()));
        }
        let list = caller_headers(api, &given);
        let has = |name: &str| list.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
        let mut range = None;
        for (name, value) in &list {
            if api == Api::Fetch && name == "range" {
                range = Some(value.clone());
                continue;
            }
            out.push((name.clone(), value.clone()));
        }
        for (name, value) in [("Sec-Fetch-Site", "none"), ("Sec-Fetch-Mode", "no-cors"), ("Sec-Fetch-Dest", "empty")] {
            out.push((name.into(), value.into()));
        }
        if !has("user-agent") {
            out.push(("User-Agent".into(), self.user_agent.clone()));
        }
        if !has("accept-encoding") {
            out.push(("Accept-Encoding".into(), if has("range") { "identity" } else { "gzip, deflate, br, zstd" }.into()));
        }
        if !has("accept-language") {
            out.push(("Accept-Language".into(), self.accept_language.clone()));
        }
        if let Some(range) = range {
            out.push(("Range".into(), range));
        }
        if api == Api::Fetch {
            if let Some(cookie) = self.cookie_header(url) {
                out.push(("Cookie".into(), cookie));
            }
        }
        out
    }

    /// The request's head as Chromium writes it over HTTP/1.1.
    fn head(&self, method: &str, url: &Url, lines: &[(String, String)]) -> Vec<u8> {
        let mut out = format!("{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: keep-alive\r\n", target(url), host_header(url));
        for (name, value) in lines {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str("\r\n");
        out.into_bytes()
    }

    /// The request's header list as Chromium sends it over HTTP/2: `:method`, `:authority`, `:scheme`, `:path`,
    /// the lines lower-cased, then `priority` (net's requests are IDLE: urgency 4, incremental).
    fn h2_fields(method: &str, url: &Url, lines: &[(String, String)]) -> Vec<(String, String)> {
        let mut fields = vec![
            (":method".to_owned(), method.to_owned()),
            (":authority".to_owned(), host_header(url)),
            (":scheme".to_owned(), url.scheme().to_owned()),
            (":path".to_owned(), target(url)),
        ];
        fields.extend(lines.iter().map(|(n, v)| (n.to_ascii_lowercase(), v.clone())));
        fields.push(("priority".to_owned(), "u=4, i".to_owned()));
        fields
    }

    /// A connection for `origin`: an HTTP/2 one already open, an idle HTTP/1.1 one, or a new one, HTTP/2 when
    /// the server picks h2 through ALPN.
    async fn transport(&self, origin: &Origin) -> Result<Transport, SendError> {
        let key = origin.key();
        if !origin.secure {
            return Ok(Transport::H1(None));
        }
        // One connection attempt at a time per origin: a request made while the first connection is being
        // made waits for it and takes its HTTP/2 session (Chromium's SpdySessionPool).
        let mut sessions = self.h2.lock().await;
        if let Some(conn) = sessions.get(&key) {
            if conn.usable() {
                return Ok(Transport::H2(conn.clone()));
            }
            sessions.remove(&key);
        }
        if let Some(conn) = self.dialer.pool.take(&key) {
            return Ok(Transport::H1(Some(conn)));
        }
        let old = self.http11.lock().unwrap().contains(&key);
        let tls = if old { &self.tls_http11 } else { &self.dialer.tls };
        let stream = connect(&origin.host, origin.port, Some(tls), self.dialer.connect_timeout, false, Connector::Chromium).await.map_err(SendError::Connect)?;
        let picked_h2 = matches!(&stream, Stream::Tls(tls) if tls.get_ref().1.alpn_protocol() == Some(b"h2"));
        if picked_h2 {
            let conn = h2::Connection::start(stream);
            sessions.insert(key, conn.clone());
            return Ok(Transport::H2(conn));
        }
        Ok(Transport::H1(Some(Reader::new(stream))))
    }

    /// The request over HTTP/2 on `conn`: its answer's head and the stream for the body.
    async fn h2_exchange(&self, conn: &h2::Connection, method: &str, url: &Url, lines: &[(String, String)], body: &Option<Vec<u8>>) -> Result<(Head, h2::Opened), H2Outcome> {
        let fields = Self::h2_fields(method, url, lines);
        let body = match body {
            Some(body) => Some(body.clone()),
            // Chromium ends a POST or PUT without a body with its HEADERS too (content-length: 0).
            None => None,
        };
        let Some(mut opened) = conn.open(fields, body, h2::Priority { weight: 110 }).await else {
            return Err(H2Outcome::Retry);
        };
        loop {
            match opened.next().await {
                h2::Event::Head { status, headers } => {
                    let head = Head { major: 2, minor: 0, status, reason: Vec::new(), headers };
                    return Ok((head, opened));
                }
                h2::Event::Data(_) | h2::Event::End => return Err(H2Outcome::Failed(net_error("ERR_HTTP2_PROTOCOL_ERROR"))),
                h2::Event::Failed(h2::Failure::Retry) => return Err(H2Outcome::Retry),
                h2::Event::Failed(h2::Failure::Http11Required) => return Err(H2Outcome::Http11),
                h2::Event::Failed(failure) => return Err(H2Outcome::Failed(h2_error(&failure))),
            }
        }
    }

    /// `net.fetch(url, init)` (Api::Fetch) or `net.request` (Api::Request): the answer once its head is there,
    /// redirects followed as asked. A `net.request` with `redirect: "manual"` whose caller aborts at the
    /// redirect ends with `Ok(None)` (its `abort` event) after the event is in `redirects_out`.
    pub async fn call(&self, api: Api, url: &str, call: NetCall, redirects_out: &mut Vec<RedirectEvent>) -> Result<Option<NetResponse>, HttpError> {
        let mut signal = call.signal.clone();
        if let Some(reason) = signal.as_ref().and_then(Signal::reason) {
            return Err(reason.error());
        }
        tokio::select! {
            out = self.call_inner(api, url, call, redirects_out) => out,
            reason = aborted(&mut signal) => Err(reason.error()),
        }
    }

    async fn call_inner(&self, api: Api, url: &str, call: NetCall, redirects: &mut Vec<RedirectEvent>) -> Result<Option<NetResponse>, HttpError> {
        let mut current = Url::parse(url).map_err(|_| HttpError::type_error(format!("Failed to parse URL from {url}")))?;
        let mut method = call.method.clone().unwrap_or_else(|| "GET".to_owned()).to_ascii_uppercase();
        let mut headers = call.headers.clone();
        let mut body = call.body.clone();
        let mut count = 0;
        let mut retries = 0;
        loop {
            // Chromium refuses port 0 and its restricted ports before connecting, also as a redirect's target
            // (after net.request's `redirect` event), over HTTP/1.1 and HTTP/2 alike.
            match current.port() {
                Some(0) => return Err(net_error("ERR_ADDRESS_INVALID")),
                Some(port) if RESTRICTED_PORTS.contains(&port) => return Err(net_error("ERR_UNSAFE_PORT")),
                _ => {}
            }
            let lines = self.lines(api, &method, &current, &headers, &body, call.text);
            let origin = Origin::of(&current);
            let wire = body.clone().map_or(Wire::None, Wire::Bytes);
            let sent = match self.transport(&origin).await.map_err(send_error)? {
                Transport::H1(conn) => {
                    let head_bytes = self.head(&method, &current, &lines);
                    let sent = match conn {
                        Some(conn) => send_on(conn, &head_bytes, &wire).await,
                        None => send(&self.dialer, &origin, &head_bytes, &wire, true).await,
                    };
                    let (conn, head) = sent.map_err(send_error)?;
                    let framing = Reader::<Stream>::framing(&head, &method).map_err(|_| net_error("ERR_INVALID_HTTP_RESPONSE"))?;
                    let keep = if head.keep_alive() { USED_IDLE } else { Duration::ZERO };
                    (head, Body::H1(RawBody::new(conn, framing, self.dialer.pool.clone(), &origin, keep)))
                }
                Transport::H2(conn) => match self.h2_exchange(&conn, &method, &current, &lines, &body).await {
                    Ok((head, opened)) => (head, Body::H2(opened)),
                    Err(outcome) => {
                        // A refused stream is sent again on the same connection when it still takes streams
                        // (REFUSED_STREAM); after a GOAWAY or HTTP_1_1_REQUIRED on another.
                        if matches!(outcome, H2Outcome::Http11) || !conn.usable() {
                            self.drop_h2(&origin, &conn).await;
                        }
                        retries += 1;
                        match outcome {
                            H2Outcome::Retry if retries <= 3 => continue,
                            H2Outcome::Http11 if retries <= 3 => {
                                self.http11.lock().unwrap().insert(origin.key());
                                continue;
                            }
                            H2Outcome::Failed(err) => return Err(err),
                            _ => return Err(net_error("ERR_HTTP2_PROTOCOL_ERROR")),
                        }
                    }
                },
            };
            let (head, mut raw) = sent;
            if api == Api::Fetch {
                self.keep_cookies(&current, &head);
            }
            let location = head.values("location").next().map(latin1);
            if let (true, Some(location)) = (matches!(head.status, 301 | 302 | 303 | 307 | 308), location) {
                if call.redirect == Redirect::Error {
                    return Err(HttpError::error("Attempted to redirect, but redirect policy was 'error'"));
                }
                if api == Api::Fetch && call.redirect == Redirect::Manual {
                    return Err(HttpError::error("Redirect was cancelled"));
                }
                let next = current.join(&location).map_err(|_| net_error("ERR_INVALID_REDIRECT"))?;
                count += 1;
                if count > MAX_REDIRECTS {
                    return Err(net_error("ERR_TOO_MANY_REDIRECTS"));
                }
                let to_get = (matches!(head.status, 301 | 302) && method == "POST") || (head.status == 303 && method != "HEAD");
                let new_method = if to_get { "GET".to_owned() } else { method.clone() };
                if api == Api::Request {
                    let mut response_headers: Vec<(String, Vec<String>)> = Vec::new();
                    for (name, value) in &head.headers {
                        let lower = latin1(name).to_ascii_lowercase();
                        match response_headers.iter_mut().find(|(n, _)| *n == lower) {
                            Some(entry) => entry.1.push(latin1(value)),
                            None => response_headers.push((lower, vec![latin1(value)])),
                        }
                    }
                    response_headers.sort_by(|a, b| a.0.cmp(&b.0));
                    redirects.push(RedirectEvent { status_code: head.status, method: new_method.clone(), redirect_url: next.to_string(), response_headers });
                    if call.redirect == Redirect::Manual {
                        return Ok(None);
                    }
                }
                raw.drain().await;
                if to_get {
                    body = None;
                    headers.retain(|(n, _)| !matches!(n.to_ascii_lowercase().as_str(), "content-type" | "content-encoding" | "content-language" | "content-location"));
                }
                method = new_method;
                current = next;
                continue;
            }
            let null_body = method == "HEAD" || matches!(head.status, 204 | 304) || head.status < 200;
            let decoders = if null_body {
                None
            } else {
                let encoding: Vec<String> = head.values("content-encoding").map(latin1).collect();
                (!encoding.is_empty()).then(|| Decoders::for_encoding(&encoding.join(","), Codings::Chromium)).flatten()
            };
            let mut response = NetResponse {
                status: head.status,
                status_text: latin1(&head.reason),
                // (Chromium writes an HTTP/2 answer's status line as HTTP/1.1's: net.request's httpVersion is "1.1")
                http_version: if head.major == 2 { "1.1".to_owned() } else { format!("{}.{}", head.major, head.minor) },
                headers: if head.major == 2 { h2_fetch_headers(&head) } else { fetch_headers(&head) },
                raw_headers: head.headers.iter().map(|(n, v)| (latin1(n), latin1(v))).collect(),
                redirects: redirects.clone(),
                raw: Some(raw),
                decoders,
                signal: None,
                ended: false,
                api,
                sniffed: std::collections::VecDeque::new(),
            };
            // The network service sniffs the type of an answer whose type is missing or text/plain (and a few
            // more) before it hands the answer on: up to 1024 bytes, or the body's end or failure, are read
            // first. An abort meanwhile rejects the fetch itself (tests/golden/electron_h2.json, "aborted in the
            // body" with and without a type).
            if api == Api::Fetch && !null_body && sniffed_type(&head) {
                let mut have = 0;
                let mut sniffed = std::collections::VecDeque::new();
                while have < 1024 {
                    match response.chunk().await {
                        Ok(Some(piece)) => {
                            have += piece.len();
                            sniffed.push_back(Ok(piece));
                        }
                        Ok(None) => {
                            sniffed.push_back(Ok(Vec::new()));
                            break;
                        }
                        Err(err) => {
                            sniffed.push_back(Err(err));
                            break;
                        }
                    }
                }
                response.sniffed = sniffed;
            }
            response.signal = call.signal.clone();
            return Ok(Some(response));
        }
    }
}
