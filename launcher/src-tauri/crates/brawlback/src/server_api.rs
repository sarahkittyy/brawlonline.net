//! server_api.ts: Brawlback's server over HTTP (its client's src/api.ts): the session made from a
//! sign-in code, the profile, and the one-use ticket a WebSocket connection is opened with.
//!
//! The `fetch` the original is given is [`HttpFetch`]; [`NodeHttp`] is Node's (ppo-accounts'
//! `fetch`, which asks as Node's does).

use crate::jsv;
use crate::types::BrawlbackAccount;
use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use std::future::Future;
use std::pin::Pin;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Brawlback's production server (its client's default `serverUrl` since v1.0.3). Only when
/// neither the installed nor the latest release's could be read.
pub const BRAWLBACK_SERVER: &str = "wss://mm.brawlback.gg";

/// How long Brawlback's server has to answer a sign-in.
pub const SESSION_TIMEOUT_MS: u64 = 20_000;

/// `fetch(url, { method, headers, body, signal: AbortSignal.timeout(ms) })` as the original calls it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    /// "GET" when the original gives none.
    pub method: &'static str,
    /// In the original's order and case.
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: Option<u64>,
}

/// The answer: its status and its body read whole (`Err` when reading it threw: `response.json()`
/// then fails, which the original takes as `{}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Result<Vec<u8>, String>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..=299).contains(&self.status)
    }
}

/// `typeof fetch`: the answer, or the message of what `fetch` threw.
pub trait HttpFetch: Send + Sync {
    fn fetch(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, String>>;
}

/// Node's `fetch` (`ppo_common::node_fetch`, ppo-http's undici: the request as Node's fetch writes it, the
/// headers in the original's order and case; `AbortSignal.timeout(ms)` over the answer and its body).
#[derive(Default)]
pub struct NodeHttp;

impl HttpFetch for NodeHttp {
    fn fetch(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, String>> {
        Box::pin(async move {
            use ppo_common::node_fetch::{HeadersInit, NodeFetch, RequestBody, RequestInit, Signal};
            let init = RequestInit {
                method: Some(request.method.to_owned()),
                headers: HeadersInit::List(request.headers),
                body: request.body.map(RequestBody::Text),
                signal: request.timeout_ms.map(Signal::timeout),
                ..RequestInit::default()
            };
            let response = NodeFetch.request(&request.url, init).await.map_err(|err| err.message().to_owned())?;
            let status = response.status;
            let body = async {
                let mut all = Vec::new();
                if let Some(mut body) = response.body {
                    while let Some(piece) = body.chunk().await? {
                        all.extend_from_slice(&piece);
                    }
                }
                Ok::<_, ppo_common::fetch_error::JsError>(all)
            };
            let body = body.await.map_err(|err| err.message().to_owned());
            Ok(HttpResponse { status, body })
        })
    }
}

/// What the server calls threw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerApiError {
    /// `new Error(message)`.
    Error(String),
    /// `BrawlbackSignedOut`: the session is no longer valid, the player has to sign in again.
    SignedOut(String),
    /// `BrawlbackNoAnswer`: the server could not be reached, or took too long; `why` for the log.
    NoAnswer { why: String },
    /// What the stand-in or Node's fetch threw, as it threw it (only `createSession` wraps it).
    Fetch(String),
}

impl ServerApiError {
    /// `err.message`.
    pub fn message(&self) -> &str {
        match self {
            ServerApiError::Error(m) | ServerApiError::SignedOut(m) | ServerApiError::Fetch(m) => m,
            ServerApiError::NoAnswer { .. } => "Brawlback's server did not answer.",
        }
    }
}

impl std::fmt::Display for ServerApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ServerApiError {}

/// `BrawlbackSession`.
#[derive(Debug, Clone, PartialEq)]
pub struct BrawlbackSession {
    pub token: String,
    pub account: BrawlbackAccount,
}

/// `new URL(text)`'s TypeError message.
const INVALID_URL: &str = "Invalid URL";

fn parse_url(text: &str) -> Result<url::Url, ServerApiError> {
    url::Url::parse(text).map_err(|_| ServerApiError::Error(INVALID_URL.into()))
}

fn is_local_host(url: &url::Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
}

/// `httpBase(serverUrl)`: `https://host` for a `wss://host` server address. Plain http only for this computer.
pub fn http_base(server_url: &str) -> Result<String, ServerApiError> {
    let mut url = parse_url(server_url)?;
    let local = is_local_host(&url);
    let scheme = match url.scheme() {
        "wss" | "https" => "https",
        "ws" | "http" if local => "http",
        _ => return Err(ServerApiError::Error("Brawlback's server address must be secure (wss://)".into())),
    };
    let _ = url.set_scheme(scheme);
    url.set_path("");
    url.set_query(None);
    url.set_fragment(None);
    let text = url.to_string();
    Ok(text.strip_suffix('/').map(str::to_owned).unwrap_or(text))
}

/// `isLocalServer(serverUrl)`.
pub fn is_local_server(server_url: &str) -> Result<bool, ServerApiError> {
    Ok(is_local_host(&parse_url(server_url)?))
}

/// An account's picture, only from where Brawlback's own client loads pictures from (Gravatar).
fn avatar_url_of(value: &JsValue) -> Option<String> {
    let JsValue::String(text) = value else { return None };
    let url = url::Url::parse(text).ok()?;
    let host = url.host_str().unwrap_or("");
    let gravatar = host == "gravatar.com" || host.ends_with(".gravatar.com");
    (url.scheme() == "https" && gravatar).then(|| url.to_string())
}

/// `accountFrom(value)`.
pub fn account_from(value: &JsValue) -> Result<BrawlbackAccount, ServerApiError> {
    let id = match jsv::get(value, "id") {
        JsValue::String(id) if jsv::is_record(value) && !id.is_empty() => id.clone(),
        _ => return Err(ServerApiError::Error("Brawlback's server sent an invalid account".into())),
    };
    let username = match jsv::get(value, "username") {
        JsValue::String(name) => name.clone(),
        _ => String::new(),
    };
    let display_name = match jsv::get(value, "display_name") {
        JsValue::String(name) if !name.is_empty() => name.clone(),
        _ => username.clone(),
    };
    Ok(BrawlbackAccount { id, username, display_name, avatar_url: avatar_url_of(jsv::get(value, "avatar_url")) })
}

/// `readJson(response)`: the body as JSON when it is an object, else `{}`.
fn read_json(response: &HttpResponse) -> JsValue {
    let Ok(bytes) = &response.body else { return JsValue::Object(JsObject::new()) };
    let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)).into_owned();
    match js_json::parse(&text) {
        Ok(value) if jsv::is_record(&value) => value,
        _ => JsValue::Object(JsObject::new()),
    }
}

fn error_of(payload: &JsValue, fallback: &str) -> String {
    match jsv::get(payload, "error") {
        JsValue::String(error) if !error.is_empty() => error.clone(),
        _ => fallback.to_owned(),
    }
}

fn session_from(payload: &JsValue) -> Result<BrawlbackSession, ServerApiError> {
    let token = match jsv::get(payload, "token") {
        JsValue::String(token) if !token.is_empty() => token.clone(),
        _ => return Err(ServerApiError::Error("Brawlback's server sent no session".into())),
    };
    Ok(BrawlbackSession { token, account: account_from(jsv::get(payload, "user"))? })
}

/// `BrawlbackServerApi`.
pub struct BrawlbackServerApi<'f> {
    pub server_url: String,
    base: String,
    fetch: &'f dyn HttpFetch,
    user_agent: String,
}

impl<'f> BrawlbackServerApi<'f> {
    /// `new BrawlbackServerApi(serverUrl, fetchFn, userAgent = "BrawlOnline")`: throws what `httpBase` throws.
    pub fn new(server_url: &str, fetch: &'f dyn HttpFetch, user_agent: Option<&str>) -> Result<Self, ServerApiError> {
        Ok(BrawlbackServerApi {
            server_url: server_url.to_owned(),
            base: http_base(server_url)?,
            fetch,
            user_agent: user_agent.unwrap_or("BrawlOnline").to_owned(),
        })
    }

    fn headers(&self, extra: &[(&str, String)]) -> Vec<(String, String)> {
        let mut headers = vec![("user-agent".to_owned(), self.user_agent.clone())];
        for (name, value) in extra {
            match headers.iter_mut().find(|(n, _)| n == name) {
                Some(slot) => slot.1 = value.clone(),
                None => headers.push(((*name).to_owned(), value.clone())),
            }
        }
        headers
    }

    async fn send(&self, path: &str, method: &'static str, headers: Vec<(String, String)>, body: Option<String>, timeout_ms: Option<u64>) -> Result<HttpResponse, String> {
        self.fetch.fetch(HttpRequest { url: format!("{}{path}", self.base), method, headers, body, timeout_ms }).await
    }

    /// `createSession(code, codeVerifier)`: trades the sign-in page's code for a session (`POST /v1/accounts/session`).
    pub async fn create_session(&self, code: &str, code_verifier: &str) -> Result<BrawlbackSession, ServerApiError> {
        let body = format!("{{\"code\":{},\"code_verifier\":{}}}", ppo_common::js::json_string(code), ppo_common::js::json_string(code_verifier));
        let response = self
            .send("/v1/accounts/session", "POST", self.headers(&[("content-type", "application/json".into())]), Some(body), Some(SESSION_TIMEOUT_MS))
            .await
            .map_err(|why| ServerApiError::NoAnswer { why })?;
        let payload = read_json(&response);
        if !response.ok() {
            return Err(ServerApiError::Error(error_of(&payload, "Authentication failed")));
        }
        session_from(&payload)
    }

    /// `createTestSession(player, name?)`: a numbered test player's session, only on a server on this computer.
    pub async fn create_test_session(&self, player: f64, name: Option<&str>) -> Result<BrawlbackSession, ServerApiError> {
        if !is_local_server(&self.server_url)? {
            return Err(ServerApiError::Error("Test sessions need a Brawlback server on this computer".into()));
        }
        let player = crate::protocol::num(player);
        let body = match name.filter(|name| !name.is_empty()) {
            Some(name) => format!("{{\"player\":{player},\"name\":{}}}", ppo_common::js::json_string(name)),
            None => format!("{{\"player\":{player}}}"),
        };
        let response = self
            .send("/v1/test/session", "POST", self.headers(&[("content-type", "application/json".into())]), Some(body), None)
            .await
            .map_err(ServerApiError::Fetch)?;
        let payload = read_json(&response);
        if !response.ok() {
            return Err(ServerApiError::Error(error_of(&payload, "Could not create a test session")));
        }
        session_from(&payload)
    }

    /// `profile(token)`.
    pub async fn profile(&self, token: &str) -> Result<BrawlbackAccount, ServerApiError> {
        let response = self
            .send("/v1/account/profile", "GET", self.headers(&[("authorization", format!("Bearer {token}"))]), None, None)
            .await
            .map_err(ServerApiError::Fetch)?;
        let payload = read_json(&response);
        if response.status == 401 {
            return Err(ServerApiError::SignedOut(error_of(&payload, "Session expired")));
        }
        if !response.ok() {
            return Err(ServerApiError::Error(error_of(&payload, "Could not load the Brawlback profile")));
        }
        account_from(jsv::get(&payload, "user"))
    }

    /// `deleteSession(token)`: ends the session on the server. Its body is cancelled, which throws
    /// the body's error when it had failed (`HttpResponse::body` an `Err`).
    pub async fn delete_session(&self, token: &str) -> Result<(), ServerApiError> {
        let response = self
            .send("/v1/accounts/session", "DELETE", self.headers(&[("authorization", format!("Bearer {token}"))]), None, None)
            .await
            .map_err(ServerApiError::Fetch)?;
        response.body.map(|_| ()).map_err(ServerApiError::Fetch)
    }

    /// `socketUrl(token)`: the address of a new WebSocket connection (`POST /v1/ws-ticket`, then `/v1/ws?ticket=`).
    pub async fn socket_url(&self, token: &str) -> Result<String, ServerApiError> {
        let response = self
            .send("/v1/ws-ticket", "POST", self.headers(&[("authorization", format!("Bearer {token}"))]), None, None)
            .await
            .map_err(ServerApiError::Fetch)?;
        let payload = read_json(&response);
        if response.status == 401 {
            return Err(ServerApiError::SignedOut(error_of(&payload, "Session expired")));
        }
        let ticket = match jsv::get(&payload, "ticket") {
            JsValue::String(ticket) if response.ok() && !ticket.is_empty() => ticket.clone(),
            _ => return Err(ServerApiError::Error(error_of(&payload, "Could not connect to Brawlback's server"))),
        };
        let mut url = parse_url(&self.server_url)?.join("/v1/ws").map_err(|_| ServerApiError::Error(INVALID_URL.into()))?;
        let _ = url.set_scheme(if self.base.starts_with("https:") { "wss" } else { "ws" });
        url.query_pairs_mut().append_pair("ticket", &ticket);
        Ok(url.to_string())
    }
}
