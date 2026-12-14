//! electron-updater's `ElectronHttpExecutor` (builder-util-runtime's `HttpExecutor` over Electron's
//! `net` in the session "electron-updater"): the feed's request (`request`, redirects followed as
//! Chromium follows them) and the download (`download`, redirects taken by hand), with the headers
//! Chromium adds, the response checks, the progress events, the checksum and the error texts.
//! There is no time limit: electron-updater's 60 s one hooks a "socket" event that Electron's
//! requests never emit.

use super::rules::{create_http_error, safe_stringify_json, CodedError, DownloadProgress, ProgressCallbackTransform};
use super::js_value::{JsObject, JsValue};
use base64_engine::encode as base64;
use futures::StreamExt;
use sha2::{Digest, Sha256, Sha512};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

/// A tiny standard base64 (the digests are written in it).
pub mod base64_engine {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }
}

/// builder-util-runtime's `CancellationToken`, as far as the engine uses it.
#[derive(Clone, Default)]
pub struct CancellationToken(Arc<TokenInner>);

#[derive(Default)]
struct TokenInner {
    cancelled: AtomicBool,
    notify: tokio::sync::Notify,
}

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        loop {
            let notified = self.0.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// `CancellationError` (its name stays "Error" in JavaScript; marked here to tell it apart).
pub fn cancellation_error() -> CodedError {
    CodedError { name: "CancellationError".into(), message: "cancelled".into(), code: None }
}

impl CodedError {
    pub fn is_cancellation(&self) -> bool {
        self.name == "CancellationError"
    }
}

/// What a download is given (`DownloadOptions`).
pub struct DownloadOptions {
    pub headers: Vec<(String, String)>,
    pub sha2: JsValue,
    pub sha512: JsValue,
    pub on_progress: Option<Arc<dyn Fn(DownloadProgress) + Send + Sync>>,
    pub token: CancellationToken,
    pub now: Arc<dyn Fn() -> f64 + Send + Sync>,
}

pub struct HttpExecutor {
    accept_language: String,
    clients: Mutex<(reqwest::Client, reqwest::Client)>,
}

fn build_clients() -> (reqwest::Client, reqwest::Client) {
    let make = |policy: reqwest::redirect::Policy| reqwest::Client::builder().redirect(policy).referer(false).build().unwrap_or_default();
    // Chromium follows at most 20 redirects.
    (make(reqwest::redirect::Policy::limited(20)), make(reqwest::redirect::Policy::none()))
}

/// The text of a Chromium network error for what reqwest reports (Electron's `net` rejects with
/// `new Error("net::ERR_...")`, which has no `code`).
pub fn net_error(e: &reqwest::Error) -> CodedError {
    let name = if e.is_redirect() {
        "ERR_TOO_MANY_REDIRECTS"
    } else {
        let mut found = None;
        let mut source: Option<&(dyn std::error::Error + 'static)> = Some(e);
        let mut text = String::new();
        while let Some(s) = source {
            text.push_str(&s.to_string().to_lowercase());
            text.push(' ');
            if let Some(io) = s.downcast_ref::<std::io::Error>() {
                found = match io.kind() {
                    std::io::ErrorKind::ConnectionRefused => Some("ERR_CONNECTION_REFUSED"),
                    std::io::ErrorKind::ConnectionReset => Some("ERR_CONNECTION_RESET"),
                    std::io::ErrorKind::ConnectionAborted => Some("ERR_CONNECTION_ABORTED"),
                    std::io::ErrorKind::TimedOut => Some("ERR_CONNECTION_TIMED_OUT"),
                    std::io::ErrorKind::NetworkUnreachable => Some("ERR_INTERNET_DISCONNECTED"),
                    std::io::ErrorKind::HostUnreachable => Some("ERR_ADDRESS_UNREACHABLE"),
                    std::io::ErrorKind::UnexpectedEof => Some("ERR_CONNECTION_CLOSED"),
                    _ => None,
                }
                .or(found);
            }
            source = s.source();
        }
        found.unwrap_or_else(|| {
            if text.contains("dns error") || text.contains("failed to lookup") {
                "ERR_NAME_NOT_RESOLVED"
            } else if text.contains("certificate") || text.contains("invalidcertificate") {
                "ERR_CERT_AUTHORITY_INVALID"
            } else if text.contains("tls") || text.contains("handshake") {
                "ERR_SSL_PROTOCOL_ERROR"
            } else if text.contains("incomplete") || text.contains("end of file before message length") {
                "ERR_CONTENT_LENGTH_MISMATCH"
            } else if text.contains("connection closed before message completed") {
                "ERR_EMPTY_RESPONSE"
            } else if text.contains("invalid") && text.contains("http") {
                "ERR_INVALID_HTTP_RESPONSE"
            } else {
                "ERR_FAILED"
            }
        })
    };
    CodedError::plain(format!("net::{name}"))
}

/// Node's `URL.hostname` (an IPv6 address in brackets).
fn hostname(url: &Url) -> String {
    match url.host() {
        Some(url::Host::Ipv6(a)) => format!("[{a}]"),
        Some(h) => h.to_string(),
        None => String::new(),
    }
}

/// `${protocol}//${hostname}${port ? ":" + port : ""}${path}` of the request options.
fn options_url(url: &Url, with_port: bool) -> String {
    let port = if with_port { url.port().map(|p| format!(":{p}")).unwrap_or_default() } else { String::new() };
    let path = format!("{}{}", url.path(), url.query().map(|q| format!("?{q}")).unwrap_or_default());
    format!("{}//{}{}{}", url.scheme().to_string() + ":", hostname(url), port, path)
}

/// The response's reason phrase as the server wrote it (Electron's `statusMessage`).
fn status_message(response: &reqwest::Response) -> String {
    response
        .extensions()
        .get::<hyper::ext::ReasonPhrase>()
        .map(|r| String::from_utf8_lossy(r.as_bytes()).into_owned())
        .unwrap_or_else(|| response.status().canonical_reason().unwrap_or("").to_string())
}

/// `response.headers` as Electron's `IncomingMessage` gives them: lower-case names in order,
/// `set-cookie` as a list, other repeated headers joined.
fn response_headers(response: &reqwest::Response) -> JsValue {
    let mut names: Vec<String> = response.headers().keys().map(|k| k.as_str().to_string()).collect();
    names.sort();
    names.dedup();
    let mut o = JsObject::default();
    for name in names {
        let values: Vec<String> = response.headers().get_all(&name).iter().map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned()).collect();
        let value = if name == "set-cookie" {
            JsValue::Array(values.into_iter().map(JsValue::String).collect())
        } else {
            JsValue::String(values.join(", "))
        };
        o.set(name, value);
    }
    JsValue::Object(o)
}

fn header(response: &reqwest::Response, name: &str) -> Option<String> {
    response.headers().get_all(name).iter().last().map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
}

impl HttpExecutor {
    /// `accept_language`: Chromium's Accept-Language (the app's locale; "en-US" here).
    pub fn new(accept_language: &str) -> Self {
        Self { accept_language: accept_language.to_string(), clients: Mutex::new(build_clients()) }
    }

    /// `session.closeAllConnections()`: the next request opens new connections.
    pub fn close_all_connections(&self) {
        *self.clients.lock().unwrap() = build_clients();
    }

    /// The headers as they go out: `configureRequestOptions`' after the given ones, then Chromium's.
    pub fn request_headers(&self, given: &[(String, String)]) -> Vec<(String, String)> {
        let mut headers = vec![("Connection".to_string(), "keep-alive".to_string())];
        headers.extend(given.iter().cloned());
        if !given.iter().any(|(k, _)| k == "User-Agent") {
            headers.push(("User-Agent".into(), "electron-builder".into()));
        }
        match headers.iter_mut().find(|(k, _)| k == "Cache-Control") {
            Some(entry) => entry.1 = "no-cache".into(),
            None => headers.push(("Cache-Control".into(), "no-cache".into())),
        }
        headers.push(("Sec-Fetch-Site".into(), "none".into()));
        headers.push(("Sec-Fetch-Mode".into(), "no-cors".into()));
        headers.push(("Sec-Fetch-Dest".into(), "empty".into()));
        // Chromium offers zstd too; it is not offered here (no zstd decoder in the build: PORT_NOTES.md).
        headers.push(("Accept-Encoding".into(), "gzip, deflate, br".into()));
        headers.push(("Accept-Language".into(), self.accept_language.clone()));
        headers
    }

    async fn get(&self, follow: bool, url: &Url, headers: &[(String, String)]) -> Result<reqwest::Response, CodedError> {
        let client = {
            let clients = self.clients.lock().unwrap();
            if follow {
                clients.0.clone()
            } else {
                clients.1.clone()
            }
        };
        let mut request = client.get(url.as_str());
        for (k, v) in self.request_headers(headers) {
            request = request.header(k, v);
        }
        request.send().await.map_err(|e| net_error(&e))
    }

    /// `HttpExecutor.request(options)` (`doApiRequest`): the body's text, or None when empty.
    pub async fn request(&self, url: &Url, headers: &[(String, String)], token: &CancellationToken) -> Result<Option<String>, CodedError> {
        let work = async {
            let mut url = url.clone();
            loop {
                let response = self.get(true, &url, headers).await?;
                let status = response.status().as_u16();
                if status == 404 {
                    let description = format!(
                        "method: GET url: {}\n\nPlease double check that your authentication token is correct. Due to security reasons, actual status maybe not reported, but 404.\n",
                        options_url(&url, true)
                    );
                    return Err(create_http_error(status, &status_message(&response), &response_headers(&response), Some(&JsValue::String(description))));
                }
                if status == 204 {
                    return Ok(None);
                }
                if (300..400).contains(&status) {
                    if let Some(location) = header(&response, "location") {
                        url = url.join(&location).map_err(|_| CodedError::type_error("Invalid URL"))?;
                        continue;
                    }
                }
                let message = status_message(&response);
                let headers_value = response_headers(&response);
                let content_type = header(&response, "content-type");
                let bytes = response.bytes().await.map_err(|e| net_error(&e))?;
                let data = String::from_utf8_lossy(&bytes).into_owned();
                if status >= 400 {
                    let is_json = content_type.is_some_and(|c| c.contains("json"));
                    let shown = if is_json {
                        match ppo_settings::js_json::parse(&data) {
                            Ok(_) => match serde_json::from_str::<serde_json::Value>(&data) {
                                Ok(v) => safe_stringify_json(&JsValue::from_json(&v)),
                                Err(e) => return Err(CodedError { name: "SyntaxError".into(), message: e.to_string(), code: None }),
                            },
                            Err(e) => return Err(CodedError { name: "SyntaxError".into(), message: e, code: None }),
                        }
                    } else {
                        data
                    };
                    let description = format!("method: GET url: {}\n\n          Data:\n          {shown}\n          ", options_url(&url, true));
                    return Err(create_http_error(status, &message, &headers_value, Some(&JsValue::String(description))));
                }
                return Ok(if data.is_empty() { None } else { Some(data) });
            }
        };
        tokio::select! {
            r = work => r,
            _ = token.cancelled() => Err(cancellation_error()),
        }
    }

    /// `ElectronHttpExecutor.download(url, destination, options)`.
    pub async fn download(&self, url: &Url, destination: &str, options: &DownloadOptions) -> Result<(), CodedError> {
        if options.token.is_cancelled() {
            return Err(cancellation_error());
        }
        let work = self.do_download(url, destination, options);
        tokio::select! {
            r = work => r,
            _ = options.token.cancelled() => Err(cancellation_error()),
        }
    }

    async fn do_download(&self, url: &Url, destination: &str, options: &DownloadOptions) -> Result<(), CodedError> {
        let mut url = url.clone();
        loop {
            let response = self.get(false, &url, &options.headers).await?;
            let status = response.status().as_u16();
            // Electron's "redirect" event (redirect: "manual"): a new request each time. The count
            // electron-updater keeps never grows, so there is no limit.
            if response.status().is_redirection() {
                if let Some(location) = header(&response, "location") {
                    url = url.join(&location).map_err(|_| CodedError::type_error("Invalid URL"))?;
                    continue;
                }
            }
            if status >= 400 {
                return Err(CodedError::plain(format!(
                    "Cannot download \"{}\", status {status}: {}",
                    options_url(&url, false),
                    status_message(&response)
                )));
            }
            if let Some(location) = header(&response, "location") {
                let origin = format!("{}//{}{}", url.scheme().to_string() + ":", hostname(&url), url.port().map(|p| format!(":{p}")).unwrap_or_default());
                url = Url::parse(&location).or_else(|_| Url::parse(&origin).and_then(|o| o.join(&location))).map_err(|_| CodedError::type_error("Invalid URL"))?;
                continue;
            }
            return self.pipe(response, destination, options).await;
        }
    }

    /// `configurePipes`: progress, digest and file.
    async fn pipe(&self, response: reqwest::Response, destination: &str, options: &DownloadOptions) -> Result<(), CodedError> {
        if let (Some(header_sha2), JsValue::String(sha2)) = (header(&response, "X-Checksum-Sha2"), &options.sha2) {
            if &header_sha2 != sha2 {
                return Err(CodedError::plain(format!("checksum mismatch: expected {sha2} but got {header_sha2} (X-Checksum-Sha2 header)")));
            }
        }
        let mut progress = match (&options.on_progress, header(&response, "content-length")) {
            (Some(_), Some(length)) => {
                let total = super::rules::parse_int(&JsValue::String(length)).unwrap_or(f64::NAN);
                Some(ProgressCallbackTransform::new(total, (options.now)()))
            }
            _ => None,
        };
        enum Digest2 {
            Sha512(Sha512, String, bool),
            Sha256(Sha256, String),
        }
        let mut digest = if !options.sha512.is_nullish() {
            let expected = options.sha512.to_js_string();
            let hex = expected.encode_utf16().count() == 128 && !expected.contains(['+', 'Z', '=']);
            Some(Digest2::Sha512(Sha512::new(), expected, hex))
        } else if !options.sha2.is_nullish() {
            Some(Digest2::Sha256(Sha256::new(), options.sha2.to_js_string()))
        } else {
            None
        };
        let mut file = std::fs::File::create(destination).map_err(|e| CodedError::from(ppo_common::node_error::NodeError::from_io(&e, "open", destination)))?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| net_error(&e))?;
            if options.token.is_cancelled() {
                return Err(cancellation_error());
            }
            if let (Some(p), Some(on)) = (progress.as_mut(), &options.on_progress) {
                if let Some(event) = p.transform(chunk.len(), (options.now)()) {
                    on(event);
                }
            }
            match digest.as_mut() {
                Some(Digest2::Sha512(h, _, _)) => h.update(&chunk),
                Some(Digest2::Sha256(h, _)) => h.update(&chunk),
                None => {}
            }
            file.write_all(&chunk).map_err(|e| CodedError::from(ppo_common::node_error::NodeError::from_io(&e, "write", destination)))?;
        }
        if let (Some(p), Some(on)) = (progress.as_mut(), &options.on_progress) {
            on(p.flush((options.now)()));
        }
        match digest {
            Some(Digest2::Sha512(h, expected, hex)) => {
                let bytes = h.finalize();
                let actual = if hex { bytes.iter().map(|b| format!("{b:02x}")).collect() } else { base64(&bytes) };
                if actual != expected {
                    return Err(CodedError::new(format!("sha512 checksum mismatch, expected {expected}, got {actual}"), "ERR_CHECKSUM_MISMATCH"));
                }
            }
            Some(Digest2::Sha256(h, expected)) => {
                let actual: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
                if actual != expected {
                    return Err(CodedError::new(format!("sha256 checksum mismatch, expected {expected}, got {actual}"), "ERR_CHECKSUM_MISMATCH"));
                }
            }
            None => {}
        }
        drop(file);
        Ok(())
    }
}

impl From<ppo_common::node_error::NodeError> for CodedError {
    fn from(e: ppo_common::node_error::NodeError) -> Self {
        CodedError { name: "Error".into(), code: (!e.code.is_empty()).then(|| e.code.clone()), message: e.message }
    }
}
