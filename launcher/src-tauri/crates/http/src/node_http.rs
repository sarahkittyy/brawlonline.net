//! Node's `http.request` / `https.request` (and `get`) as the launcher calls them: the sign-in listener's
//! warm-up (`http.get` with `agent: false`) and Brawlback's WebSocket handshake (`http(s).request` with
//! `Connection: Upgrade`).
//!
//! The request (tests/golden/node_stacks.json): the request line, the caller's headers in their order and
//! case (an array value is one line per item), `Host` (unless the caller gave one; the port only when it is not
//! the scheme's), `Connection: close` with no agent or `keep-alive` with the global agent (unless the caller
//! gave one), and `Content-Length` for a body or for a method other than GET, HEAD, DELETE, OPTIONS, TRACE and
//! CONNECT. No ALPN over TLS. The answer is handed on as it came: no content coding undone, no redirect taken.

use crate::conn::{tls_config, ConnectError, Connector, Pool, Stream, Trust};
use crate::error::HttpError;
use crate::exchange::{send, Dialer, Origin, RawBody, SendError, Wire};
use crate::parse::{ReadError, Reader};
use std::sync::Arc;
use std::time::Duration;

/// Node 20's global agent: keep-alive, a free socket closed after 5 s.
const GLOBAL_AGENT_KEEP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Agent {
    /// `agent: false`: a connection of its own, closed after the answer.
    None,
    /// The global agent.
    #[default]
    Global,
}

/// `http.request(options)`.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub secure: bool,
    pub host: String,
    pub port: Option<u16>,
    pub method: Option<String>,
    pub path: String,
    /// Names as given, each with its values (an array value is several lines).
    pub headers: Vec<(String, Vec<String>)>,
    pub agent: Agent,
    /// The socket's idle timeout (`timeout`): the request ends with [`Outcome::Timeout`] when it passes.
    pub timeout: Option<Duration>,
    /// `request.end(body)`.
    pub body: Option<Vec<u8>>,
    /// The caller is done at the `response` event (it calls `response.resume()` and destroys the request, as
    /// the WebSocket handshake does for an answer that is no upgrade): the answer is handed on at its head, with
    /// no body.
    pub head_only: bool,
}

/// What the request gave.
pub enum Outcome {
    /// The `response` event, with the body read to its end.
    Response { status: u16, status_message: String, http_version: String, raw_headers: Vec<(String, String)>, body: Vec<u8> },
    /// The `upgrade` event: the answer's head, the bytes that came after it, and the connection.
    Upgrade { status: u16, status_message: String, raw_headers: Vec<(String, String)>, head: Vec<u8>, stream: Stream },
    /// The `timeout` event (the caller then destroys the request with its own error).
    Timeout,
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

/// The client: its global agent's free sockets.
pub struct NodeHttp {
    plain: Dialer,
}

impl Default for NodeHttp {
    fn default() -> Self {
        Self::new(Trust::default())
    }
}

/// Node's texts for a request that got no answer.
fn error_of(err: SendError, origin: &Origin) -> HttpError {
    match err {
        SendError::Connect(ConnectError::NotFound) => HttpError::error(format!("getaddrinfo ENOTFOUND {}", origin.host)).with_code("ENOTFOUND"),
        SendError::Connect(ConnectError::Connect(address, err)) => {
            let code = crate::errno::code_of(&err);
            HttpError::error(format!("connect {code} {}:{}", crate::conn::connected_host(&origin.host, &address), address.port())).with_code(code)
        }
        SendError::Connect(ConnectError::Timeout { .. }) => HttpError::error("connect ETIMEDOUT").with_code("ETIMEDOUT"),
        SendError::Connect(ConnectError::Tls(err)) => HttpError::error(err.to_string()),
        SendError::Connect(ConnectError::Path(path, err)) => {
            let code = crate::errno::code_of(&err);
            HttpError::error(format!("connect {code} {path}")).with_code(code)
        }
        SendError::Read(ReadError::Closed) => HttpError::error("socket hang up").with_code("ECONNRESET"),
        SendError::Read(ReadError::Refused(r)) => HttpError::error(format!("Parse Error: {}", r.reason)).with_code(r.code),
        SendError::Read(ReadError::Io(err)) => {
            let code = crate::errno::code_of(&err);
            HttpError::error(format!("read {code}")).with_code(code)
        }
    }
}

impl NodeHttp {
    pub fn new(trust: Trust) -> Self {
        NodeHttp { plain: Dialer { pool: Arc::new(Pool::default()), tls: tls_config(&trust, &[]), connect_timeout: Duration::from_secs(75), tls_in_connect_timeout: false, socket_path: None, connector: Connector::Libuv } }
    }

    /// The request's head as Node writes it.
    pub fn head(options: &Options) -> Vec<u8> {
        let method = options.method.clone().unwrap_or_else(|| "GET".to_owned());
        let mut head = format!("{method} {} HTTP/1.1\r\n", options.path).into_bytes();
        let has = |name: &str| options.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name));
        for (name, values) in &options.headers {
            for value in values {
                head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
            }
        }
        if !has("host") {
            let default_port = if options.secure { 443 } else { 80 };
            match options.port {
                Some(port) if port != default_port => head.extend_from_slice(format!("Host: {}:{port}\r\n", options.host).as_bytes()),
                _ => head.extend_from_slice(format!("Host: {}\r\n", options.host).as_bytes()),
            }
        }
        if !has("connection") {
            head.extend_from_slice(if options.agent == Agent::Global { b"Connection: keep-alive\r\n" } else { b"Connection: close\r\n" });
        }
        let no_body_method = matches!(method.as_str(), "GET" | "HEAD" | "DELETE" | "OPTIONS" | "TRACE" | "CONNECT");
        if !has("content-length") && !has("transfer-encoding") {
            match &options.body {
                Some(body) => head.extend_from_slice(format!("Content-Length: {}\r\n", body.len()).as_bytes()),
                None if !no_body_method => head.extend_from_slice(b"Content-Length: 0\r\n"),
                None => {}
            }
        }
        head.extend_from_slice(b"\r\n");
        head
    }

    pub async fn request(&self, options: &Options) -> Result<Outcome, HttpError> {
        let work = self.exchange(options);
        match options.timeout {
            Some(timeout) => tokio::time::timeout(timeout, work).await.unwrap_or(Ok(Outcome::Timeout)),
            None => work.await,
        }
    }

    async fn exchange(&self, options: &Options) -> Result<Outcome, HttpError> {
        let origin = Origin { secure: options.secure, host: options.host.clone(), port: options.port.unwrap_or(if options.secure { 443 } else { 80 }) };
        let head_bytes = Self::head(options);
        let body = options.body.clone().map_or(Wire::None, Wire::Bytes);
        let reuse = options.agent == Agent::Global;
        let (mut conn, head) = send(&self.plain, &origin, &head_bytes, &body, reuse).await.map_err(|e| error_of(e, &origin))?;
        let raw_headers = head.headers.iter().map(|(n, v)| (latin1(n), latin1(v))).collect();
        if head.status == 101 {
            let rest = std::mem::take(&mut conn.buf);
            return Ok(Outcome::Upgrade { status: 101, status_message: latin1(&head.reason), raw_headers, head: rest, stream: conn.stream });
        }
        if options.head_only {
            return Ok(Outcome::Response {
                status: head.status,
                status_message: latin1(&head.reason),
                http_version: format!("{}.{}", head.major, head.minor),
                raw_headers,
                body: Vec::new(),
            });
        }
        let method = options.method.clone().unwrap_or_else(|| "GET".to_owned());
        let framing = Reader::<Stream>::framing(&head, &method).map_err(|e| error_of(SendError::Read(e), &origin))?;
        let keep = if reuse && head.keep_alive() { GLOBAL_AGENT_KEEP } else { Duration::ZERO };
        let mut raw = RawBody::new(conn, framing, self.plain.pool.clone(), &origin, keep);
        let mut body = Vec::new();
        loop {
            match raw.next().await {
                Ok(Some(piece)) => body.extend_from_slice(&piece),
                Ok(None) => break,
                Err(_) => return Err(HttpError::error("aborted").with_code("ECONNRESET")),
            }
        }
        Ok(Outcome::Response {
            status: head.status,
            status_message: latin1(&head.reason),
            http_version: format!("{}.{}", head.major, head.minor),
            raw_headers,
            body,
        })
    }
}
