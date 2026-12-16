//! The update engine's requests, as electron-updater's `ElectronHttpExecutor` makes them
//! (builder-util-runtime's `HttpExecutor` over Chromium's `net` in the session "electron-updater"):
//! the feed's request (`request`, redirects followed as
//! Chromium follows them) and the download (`download`, redirects taken by hand), with the headers
//! Chromium adds, the response checks, the progress events, the checksum and the error texts.
//! There is no time limit: electron-updater's 60 s one hooks a "socket" event that Chromium's
//! `net` requests never emit.

use super::rules::{create_http_error, safe_stringify_json, CodedError, DownloadProgress, ProgressCallbackTransform};
use super::js_value::{JsObject, JsValue};
use base64_engine::encode as base64;
use ppo_http::chromium_net::{Api, NetCall, NetResponse, NetSession};
use ppo_http::undici::Redirect;
use ppo_http::{HttpError, Trust};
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
    /// The session "electron-updater" (`session.fromPartition`): its connections.
    session: Mutex<Arc<NetSession>>,
}

fn new_session(accept_language: &str) -> Arc<NetSession> {
    // The session's own User-Agent never goes out: the requests set their own.
    Arc::new(NetSession::new("", accept_language, Trust::System { extra: Vec::new() }))
}

/// What Chromium's `net` rejects with (`new Error("net::ERR_...")`, which has no `code`).
fn net_error(e: HttpError) -> CodedError {
    CodedError::plain(e.message)
}

/// What a request gave: the answer, or (redirect manual) the `redirect` event's URL.
enum Got {
    Response(NetResponse),
    Redirect(String),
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

/// `response.headers` as `net.request`'s `IncomingMessage` gives them: lower-case names in order of name,
/// `set-cookie` as a list, other repeated headers joined.
fn response_headers(response: &NetResponse) -> JsValue {
    let mut names: Vec<String> = response.raw_headers.iter().map(|(k, _)| k.to_ascii_lowercase()).collect();
    names.sort();
    names.dedup();
    let mut o = JsObject::default();
    for name in names {
        let values: Vec<String> = response.raw_headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(&name)).map(|(_, v)| v.clone()).collect();
        let value = if name == "set-cookie" {
            JsValue::Array(values.into_iter().map(JsValue::String).collect())
        } else {
            JsValue::String(values.join(", "))
        };
        o.set(name, value);
    }
    JsValue::Object(o)
}

fn header(response: &NetResponse, name: &str) -> Option<String> {
    response.raw_headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).last()
}

impl HttpExecutor {
    /// `accept_language`: Chromium's Accept-Language (the app's locale; "en-US" here).
    pub fn new(accept_language: &str) -> Self {
        Self { accept_language: accept_language.to_string(), session: Mutex::new(new_session(accept_language)) }
    }

    /// `session.closeAllConnections()`: the next request opens new connections.
    pub fn close_all_connections(&self) {
        *self.session.lock().unwrap() = new_session(&self.accept_language);
    }

    /// The headers electron-updater sets on the request (`setHeader`, in this order): the given ones, then
    /// `configureRequestOptions`' `User-Agent` (unless given) and `Cache-Control`. Chromium adds `Host`,
    /// `Connection`, the `Sec-Fetch-*` lines, `Accept-Encoding` and `Accept-Language` around them
    /// (ppo-http's Chromium net, `ppo_http::chromium_net`).
    pub fn request_headers(&self, given: &[(String, String)]) -> Vec<(String, String)> {
        let mut headers: Vec<(String, String)> = given.to_vec();
        if !given.iter().any(|(k, _)| k == "User-Agent") {
            headers.push(("User-Agent".into(), "electron-builder".into()));
        }
        match headers.iter_mut().find(|(k, _)| k == "Cache-Control") {
            Some(entry) => entry.1 = "no-cache".into(),
            None => headers.push(("Cache-Control".into(), "no-cache".into())),
        }
        headers
    }

    /// `net.request` in the session: redirects followed by Chromium (`follow`), or the first one handed
    /// back as the `redirect` event's URL (electron-updater's download aborts there and asks again).
    async fn get(&self, follow: bool, url: &Url, headers: &[(String, String)]) -> Result<Got, CodedError> {
        let session = self.session.lock().unwrap().clone();
        let call = NetCall {
            headers: self.request_headers(headers),
            redirect: if follow { Redirect::Follow } else { Redirect::Manual },
            ..NetCall::default()
        };
        let mut redirects = Vec::new();
        match session.call(Api::Request, url.as_str(), call, &mut redirects).await.map_err(net_error)? {
            Some(response) => Ok(Got::Response(response)),
            None => match redirects.pop() {
                Some(event) => Ok(Got::Redirect(event.redirect_url)),
                None => Err(CodedError::plain("net::ERR_FAILED")),
            },
        }
    }

    /// `HttpExecutor.request(options)` (`doApiRequest`): the body's text, or None when empty.
    pub async fn request(&self, url: &Url, headers: &[(String, String)], token: &CancellationToken) -> Result<Option<String>, CodedError> {
        let work = async {
            let mut url = url.clone();
            loop {
                let Got::Response(mut response) = self.get(true, &url, headers).await? else {
                    return Err(CodedError::plain("net::ERR_FAILED"));
                };
                let status = response.status;
                if status == 404 {
                    let description = format!(
                        "method: GET url: {}\n\nPlease double check that your authentication token is correct. Due to security reasons, actual status maybe not reported, but 404.\n",
                        options_url(&url, true)
                    );
                    return Err(create_http_error(status, &response.status_text, &response_headers(&response), Some(&JsValue::String(description))));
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
                let message = response.status_text.clone();
                let headers_value = response_headers(&response);
                let content_type = header(&response, "content-type");
                let bytes = response.bytes().await.map_err(net_error)?;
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
            // `net.request`'s "redirect" event (redirect: "manual"): a new request each time. The count
            // electron-updater keeps never grows, so there is no limit.
            let response = match self.get(false, &url, &options.headers).await? {
                Got::Response(response) => response,
                Got::Redirect(next) => {
                    url = Url::parse(&next).map_err(|_| CodedError::type_error("Invalid URL"))?;
                    continue;
                }
            };
            let status = response.status;
            if status >= 400 {
                return Err(CodedError::plain(format!(
                    "Cannot download \"{}\", status {status}: {}",
                    options_url(&url, false),
                    response.status_text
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
    async fn pipe(&self, mut response: NetResponse, destination: &str, options: &DownloadOptions) -> Result<(), CodedError> {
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
        while let Some(chunk) = response.chunk().await.map_err(net_error)? {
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
