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
//! Not as Chromium: ALPN offers `http/1.1` only (Chromium offers `h2, http/1.1` and speaks HTTP/2 when the
//! server picks it), no proxy, no HTTP cache, cookies kept in memory only (PORT_NOTES.md, "Deviations").

use crate::conn::{tls_config, ConnectError, Pool, Stream, Trust};
use crate::decode::{Codings, Decoders};
use crate::error::HttpError;
use crate::exchange::{send, Dialer, Origin, RawBody, SendError, Wire};
use crate::parse::{BodyError, ReadError, Reader};
use crate::signal::{aborted, Signal};
use crate::undici::{fetch_headers, Redirect};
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
}

/// A call of `net.fetch` or `net.request`.
#[derive(Clone, Debug, Default)]
pub struct NetCall {
    pub method: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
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
    raw: Option<RawBody>,
    decoders: Option<Decoders>,
    signal: Option<Signal>,
    ended: bool,
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

fn net_error(name: &str) -> HttpError {
    HttpError::error(format!("net::{name}"))
}

impl NetResponse {
    /// The next piece of the body (unpacked), None at its end.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, HttpError> {
        loop {
            if self.ended {
                return Ok(None);
            }
            let Some(raw) = self.raw.as_mut() else {
                return Ok(None);
            };
            let piece = tokio::select! {
                piece = raw.next() => piece,
                reason = aborted(&mut self.signal) => return Err(reason.error()),
            };
            let piece = piece.map_err(|err| match err {
                BodyError::LengthMismatch => net_error("ERR_CONTENT_LENGTH_MISMATCH"),
                BodyError::Closed => net_error("ERR_INCOMPLETE_CHUNKED_ENCODING"),
                BodyError::Refused(_) => net_error("ERR_INVALID_CHUNKED_ENCODING"),
                BodyError::Io(_) => net_error("ERR_CONNECTION_RESET"),
            })?;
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
            dialer: Dialer { pool: Arc::new(Pool::default()), tls: tls_config(&trust, &[b"http/1.1"]), connect_timeout: Duration::from_secs(240) },
            user_agent: user_agent.to_owned(),
            accept_language: accept_language.to_owned(),
            cookies: Mutex::default(),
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

    /// The request's head as Chromium writes it.
    fn head(&self, api: Api, method: &str, url: &Url, headers: &[(String, String)], body: &Option<Vec<u8>>) -> Vec<u8> {
        let mut target = url.path().to_owned();
        if let Some(query) = url.query() {
            target.push('?');
            target.push_str(query);
        }
        let mut out = format!("{method} {target} HTTP/1.1\r\nHost: {}\r\nConnection: keep-alive\r\n", host_header(url));
        match body {
            Some(body) => out.push_str(&format!("Content-Length: {}\r\n", body.len())),
            None if matches!(method, "POST" | "PUT") => out.push_str("Content-Length: 0\r\n"),
            None => {}
        }
        let list = caller_headers(api, headers);
        let has = |name: &str| list.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
        let mut range = None;
        for (name, value) in &list {
            if api == Api::Fetch && name == "range" {
                range = Some(value.clone());
                continue;
            }
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str("Sec-Fetch-Site: none\r\nSec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: empty\r\n");
        if !has("user-agent") {
            out.push_str(&format!("User-Agent: {}\r\n", self.user_agent));
        }
        if !has("accept-encoding") {
            out.push_str(if has("range") { "Accept-Encoding: identity\r\n" } else { "Accept-Encoding: gzip, deflate, br, zstd\r\n" });
        }
        if !has("accept-language") {
            out.push_str(&format!("Accept-Language: {}\r\n", self.accept_language));
        }
        if let Some(range) = range {
            out.push_str(&format!("Range: {range}\r\n"));
        }
        if api == Api::Fetch {
            if let Some(cookie) = self.cookie_header(url) {
                out.push_str(&format!("Cookie: {cookie}\r\n"));
            }
        }
        out.push_str("\r\n");
        out.into_bytes()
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
        loop {
            let head_bytes = self.head(api, &method, &current, &headers, &body);
            let origin = Origin::of(&current);
            let wire = body.clone().map_or(Wire::None, Wire::Bytes);
            let (conn, head) = send(&self.dialer, &origin, &head_bytes, &wire, true).await.map_err(|err| match err {
                SendError::Connect(ConnectError::NotFound) => net_error("ERR_NAME_NOT_RESOLVED"),
                SendError::Connect(ConnectError::Timeout) => net_error("ERR_CONNECTION_TIMED_OUT"),
                SendError::Connect(ConnectError::Connect(_, err)) => match err.kind() {
                    std::io::ErrorKind::ConnectionRefused => net_error("ERR_CONNECTION_REFUSED"),
                    std::io::ErrorKind::TimedOut => net_error("ERR_CONNECTION_TIMED_OUT"),
                    _ => net_error("ERR_CONNECTION_FAILED"),
                },
                SendError::Connect(ConnectError::Tls(_)) => net_error("ERR_CERT_AUTHORITY_INVALID"),
                SendError::Read(ReadError::Closed) => net_error("ERR_EMPTY_RESPONSE"),
                SendError::Read(ReadError::Refused(_)) => net_error("ERR_INVALID_HTTP_RESPONSE"),
                SendError::Read(ReadError::Io(_)) => net_error("ERR_CONNECTION_RESET"),
            })?;
            if api == Api::Fetch {
                self.keep_cookies(&current, &head);
            }
            let framing = Reader::<Stream>::framing(&head, &method).map_err(|_| net_error("ERR_INVALID_HTTP_RESPONSE"))?;
            let keep = if head.keep_alive() { USED_IDLE } else { Duration::ZERO };
            let mut raw = RawBody::new(conn, framing, self.dialer.pool.clone(), &origin, keep);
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
            return Ok(Some(NetResponse {
                status: head.status,
                status_text: latin1(&head.reason),
                http_version: format!("{}.{}", head.major, head.minor),
                headers: fetch_headers(&head),
                raw_headers: head.headers.iter().map(|(n, v)| (latin1(n), latin1(v))).collect(),
                redirects: redirects.clone(),
                raw: Some(raw),
                decoders,
                signal: call.signal.clone(),
                ended: false,
            }));
        }
    }
}
