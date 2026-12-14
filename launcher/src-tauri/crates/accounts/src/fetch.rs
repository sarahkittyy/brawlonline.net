//! Node's `fetch` (undici, as in the launcher's Electron 34 / Node 20.19) as accounts/client.ts
//! uses it: a request with a method, headers, a body and `AbortSignal.timeout`, its redirects, and
//! what it throws. Not a file of the TypeScript: what the client gets from the runtime.
//!
//! The request is ppo-http's undici (`ppo_common::node_fetch::global()` unless the client is given a
//! fetch of its own, the TypeScript's `fetchImpl`): `host`, `connection: keep-alive`, the caller's
//! headers in their order and case, undici's own after them, the body, its redirects, its errors. What
//! that Node did against a server on 127.0.0.1 is tests/golden/wire.json (made by wire.golden.ts), which
//! tests/wire.rs compares byte for byte:
//!
//! * A header's value: a character past U+00FF is a TypeError that names it; white space around the
//!   value is dropped; a NUL or a line break inside is a TypeError that quotes the value; another
//!   control character is `fetch failed`.
//! * Redirects (301, 302, 303, 307, 308 with a `location`): up to 20. A POST becomes a GET without
//!   its body on 301 and 302, anything but a GET on 303; the other methods and statuses ask again
//!   with the same body, which fails for a body of bytes that is not empty (`fetch failed`: Node
//!   has handed its buffer to the first request). Another origin gets no `authorization`.
//! * No answer at all (nothing listens, the connection closes, what comes is not HTTP) is the
//!   TypeError `fetch failed`. The timeout is the request's and its body's together: when it passes
//!   the error says "The operation was aborted due to timeout". A body that ends early is the
//!   TypeError `terminated`.

pub use ppo_http::error::TIMEOUT_MESSAGE;
pub use ppo_http::undici::Fetch;
use ppo_http::undici::{Body as RequestBody, HeadersInit, RequestInit, Response};
use ppo_http::{HttpError, Signal};

/// A request's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// A string (`JSON.stringify(...)`).
    Text(String),
    /// A `Uint8Array`.
    Bytes(Vec<u8>),
}

/// `AbortSignal.timeout(ms)`: started when it is made (`ms` as `setTimeout` takes it).
pub fn timeout_signal(ms: f64) -> Signal {
    Signal::timeout(ppo_common::js::timeout_duration(ms).as_millis() as u64)
}

/// `fetch(url, { method, headers, body, signal })`: the answer once its headers are there (redirects
/// followed), or what `fetch` threw.
pub async fn fetch(http: &Fetch, url: &str, method: &str, headers: &[(String, String)], body: Option<Body>, signal: &Signal) -> Result<Response, HttpError> {
    let init = RequestInit {
        method: Some(method.to_owned()),
        headers: HeadersInit::List(headers.to_vec()),
        body: body.map(|body| match body {
            Body::Text(text) => RequestBody::Text(text),
            Body::Bytes(bytes) => RequestBody::Bytes(bytes),
        }),
        signal: Some(signal.clone()),
        ..RequestInit::default()
    };
    // (on the heap: undici's future is large, and the callers' futures nest it deep)
    Box::pin(http.fetch(url, init)).await
}

/// `await response.arrayBuffer()` under the request's signal: the body's bytes, or what reading it
/// threw.
pub async fn read_body(response: &mut Response) -> Result<Vec<u8>, HttpError> {
    response.bytes().await
}

/// `await response.text()`: the bytes as UTF-8 (what is none becomes U+FFFD), without a byte order mark.
pub fn utf8_decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    String::from_utf8_lossy(bytes).into_owned()
}
