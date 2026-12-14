//! Node's `fetch` (undici, as in the launcher's Electron 34 / Node 20.19) as accounts/client.ts
//! uses it: a request with a method, headers, a body and `AbortSignal.timeout`, its redirects, and
//! what it throws. Not a file of the TypeScript: what the client gets from the runtime.
//!
//! Every line here is what that Node did against a server on 127.0.0.1 (tests/golden/wire.json,
//! made by wire.golden.ts):
//!
//! * The request: `host`, `connection: keep-alive`, the caller's headers in their order and case,
//!   then `accept-language: *`, `sec-fetch-mode: cors`, `accept-encoding: gzip, deflate` (`br, gzip,
//!   deflate` over https) and, with a body or for a POST or PUT without one, `content-length` last.
//! * A header's value: a character past U+00FF is a TypeError that names it; white space around the
//!   value is dropped; a NUL or a line break inside is a TypeError that quotes the value; another
//!   control character is `fetch failed`.
//! * Redirects (301, 302, 303, 307, 308 with a `location`): up to 20. A POST becomes a GET without
//!   its body on 301 and 302, anything but a GET on 303; the other methods and statuses ask again
//!   with the same body, which fails for a body of bytes that is not empty (`fetch failed`: Node
//!   has handed its buffer to the first request). Another origin gets no `authorization`. A
//!   `location` that is no URL, not http(s), or has a name and password is `fetch failed`.
//! * No answer at all (nothing listens, the connection closes, what comes is not HTTP) is the
//!   TypeError `fetch failed`. The timeout is the request's and its body's together: when it passes
//!   the error says "The operation was aborted due to timeout". A body that ends early is the
//!   TypeError `terminated`.

use reqwest::header::{HeaderName, HeaderValue};
use reqwest::Url;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

/// undici's connect timeout.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// undici closes a connection nothing has used for this long.
const KEEP_ALIVE: Duration = Duration::from_secs(4);
const MAX_REDIRECTS: usize = 20;

/// `AbortSignal.timeout`'s reason, as its `message`.
pub const TIMEOUT_MESSAGE: &str = "The operation was aborted due to timeout";

/// A thrown JavaScript error, as far as the launcher reads it: its `name` and `message`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsThrown {
    pub name: &'static str,
    pub message: String,
}

impl JsThrown {
    pub fn type_error(message: impl Into<String>) -> Self {
        Self { name: "TypeError", message: message.into() }
    }

    /// No answer: `TypeError: fetch failed` (the reason is its `cause`, which the client does not read).
    pub fn fetch_failed() -> Self {
        Self::type_error("fetch failed")
    }

    pub fn timeout() -> Self {
        Self { name: "TimeoutError", message: TIMEOUT_MESSAGE.to_owned() }
    }
}

/// A request's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// A string (`JSON.stringify(...)`).
    Text(String),
    /// A `Uint8Array`.
    Bytes(Vec<u8>),
}

impl Body {
    fn bytes(&self) -> &[u8] {
        match self {
            Body::Text(text) => text.as_bytes(),
            Body::Bytes(bytes) => bytes,
        }
    }
}

/// `AbortSignal.timeout(ms)`: started when it is made.
pub struct Deadline(Pin<Box<tokio::time::Sleep>>);

impl Deadline {
    pub fn after_ms(ms: f64) -> Self {
        Self(Box::pin(tokio::time::sleep(ppo_common::js::timeout_duration(ms))))
    }
}

impl Future for Deadline {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        self.0.as_mut().poll(cx)
    }
}

/// A client that asks as Node's `fetch` does: HTTP/1.1, no proxy from the environment, redirects
/// followed by [`fetch`] itself.
pub fn fetch_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .connect_timeout(CONNECT_TIMEOUT)
        .pool_idle_timeout(KEEP_ALIVE)
        .build()
        .expect("an HTTP client")
}

/// A header's value as the bytes Node sends: the TypeError for a character past U+00FF.
fn byte_string(value: &str) -> Result<Vec<u8>, JsThrown> {
    let mut bytes = Vec::with_capacity(value.len());
    for (index, unit) in value.encode_utf16().enumerate() {
        if unit > 255 {
            return Err(JsThrown::type_error(format!(
                "Cannot convert argument to a ByteString because the character at index {index} has a value of {unit} which is greater than 255."
            )));
        }
        bytes.push(unit as u8);
    }
    Ok(bytes)
}

fn is_http_white_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\r' | b' ')
}

/// The value without the white space around it, or the TypeError for a NUL or a line break inside.
fn normalized(value: &[u8]) -> Result<&[u8], JsThrown> {
    let start = value.iter().position(|b| !is_http_white_space(*b)).unwrap_or(value.len());
    let end = value.iter().rposition(|b| !is_http_white_space(*b)).map_or(start, |last| last + 1);
    let value = &value[start..end];
    if value.iter().any(|b| matches!(*b, 0 | b'\n' | b'\r')) {
        let shown: String = value.iter().map(|b| *b as char).collect();
        return Err(JsThrown::type_error(format!("Headers.append: \"{shown}\" is an invalid header value.")));
    }
    Ok(value)
}

fn origin(url: &Url) -> (String, String, Option<u16>) {
    (url.scheme().to_owned(), url.host_str().unwrap_or("").to_owned(), url.port_or_known_default())
}

/// The `host` header of a request to `url`.
fn host_header(url: &Url) -> String {
    match url.port() {
        Some(port) => format!("{}:{port}", url.host_str().unwrap_or("")),
        None => url.host_str().unwrap_or("").to_owned(),
    }
}

/// `fetch(url, { method, headers, body, signal: deadline })`: the answer once its headers are
/// there (a redirect followed), or what `fetch` threw.
pub async fn fetch(
    http: &reqwest::Client,
    url: &str,
    method: &str,
    headers: &[(String, String)],
    body: Option<Body>,
    deadline: &mut Deadline,
) -> Result<reqwest::Response, JsThrown> {
    // new Request(url, init): the headers' texts as bytes, the URL, then each header's value.
    let mut raw = Vec::with_capacity(headers.len());
    for (name, value) in headers {
        raw.push((name.as_str(), byte_string(value)?));
    }
    let Ok(mut url_now) = Url::parse(url) else {
        return Err(JsThrown::type_error(format!("Failed to parse URL from {url}")));
    };
    if !url_now.username().is_empty() || url_now.password().is_some() {
        return Err(JsThrown::type_error(format!("Request cannot be constructed from a URL that includes credentials: {url}")));
    }
    let mut sent: Vec<(HeaderName, HeaderValue)> = Vec::with_capacity(raw.len());
    let mut refused = false;
    for (name, value) in &raw {
        let value = normalized(value)?;
        // (a name the launcher wrote: lower case letters and "-")
        let name = HeaderName::from_bytes(name.to_ascii_lowercase().as_bytes()).map_err(|_| JsThrown::type_error(format!("Headers.append: \"{name}\" is an invalid header name.")))?;
        match HeaderValue::from_bytes(value) {
            Ok(value) => sent.push((name, value)),
            // A control character Headers lets through and the connection refuses (`invalid authorization header`).
            Err(_) => refused = true,
        }
    }
    if !matches!(url_now.scheme(), "http" | "https") || refused {
        return Err(JsThrown::fetch_failed());
    }

    let mut method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| JsThrown::type_error(format!("'{method}' is not a valid HTTP method.")))?;
    let mut body = body;
    let mut redirects = 0;
    loop {
        let mut request = http
            .request(method.clone(), url_now.clone())
            .header("host", host_header(&url_now))
            .header("connection", "keep-alive");
        for (name, value) in &sent {
            request = request.header(name.clone(), value.clone());
        }
        let encodings = if url_now.scheme() == "https" { "br, gzip, deflate" } else { "gzip, deflate" };
        request = request.header("accept-language", "*").header("sec-fetch-mode", "cors").header("accept-encoding", encodings);
        match &body {
            Some(body) if !body.bytes().is_empty() => request = request.body(body.bytes().to_vec()),
            // Node says so when a body is empty, and when a method that carries one has none.
            Some(_) => request = request.header("content-length", "0"),
            None if matches!(method.as_str(), "POST" | "PUT" | "PATCH") => request = request.header("content-length", "0"),
            None => {}
        }
        let response = tokio::select! {
            response = request.send() => response.map_err(|_| JsThrown::fetch_failed())?,
            _ = &mut *deadline => return Err(JsThrown::timeout()),
        };
        let status = response.status().as_u16();
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok(response);
        }
        // A redirect without a place to go is the answer.
        let Some(location) = response.headers().get("location") else {
            return Ok(response);
        };
        let location: String = location.as_bytes().iter().map(|b| *b as char).collect();
        let Ok(next) = url_now.join(&location) else {
            return Err(JsThrown::fetch_failed());
        };
        if !matches!(next.scheme(), "http" | "https") || redirects == MAX_REDIRECTS {
            return Err(JsThrown::fetch_failed());
        }
        redirects += 1;
        // (`cross origin not allowed for request mode "cors"`)
        if !next.username().is_empty() || next.password().is_some() {
            return Err(JsThrown::fetch_failed());
        }
        let to_get = (matches!(status, 301 | 302) && method == reqwest::Method::POST)
            || (status == 303 && !matches!(method.as_str(), "GET" | "HEAD"));
        if to_get {
            method = reqwest::Method::GET;
            body = None;
            sent.retain(|(name, _)| !matches!(name.as_str(), "content-encoding" | "content-language" | "content-location" | "content-type"));
        } else if matches!(&body, Some(Body::Bytes(bytes)) if !bytes.is_empty()) {
            // The Uint8Array's buffer went with the first request: Node cannot send it again
            // (`Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer`).
            return Err(JsThrown::fetch_failed());
        }
        if origin(&next) != origin(&url_now) {
            sent.retain(|(name, _)| !matches!(name.as_str(), "authorization" | "proxy-authorization" | "cookie" | "host"));
        }
        url_now = next;
    }
}

/// `await response.arrayBuffer()` under the request's signal: the body's bytes, or what reading it
/// threw.
pub async fn read_body(response: reqwest::Response, deadline: &mut Deadline) -> Result<Vec<u8>, JsThrown> {
    tokio::select! {
        body = response.bytes() => match body {
            Ok(body) => Ok(body.to_vec()),
            Err(_) => Err(JsThrown::type_error("terminated")),
        },
        _ = &mut *deadline => Err(JsThrown::timeout()),
    }
}

/// `await response.text()`: the bytes as UTF-8 (what is none becomes U+FFFD), without a byte order mark.
pub fn utf8_decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
