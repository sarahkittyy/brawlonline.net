//! auth.ts. Brawlback's sign-in: its accounts are WorkOS AuthKit ones, signed in to in the browser. As
//! its own client does (src-tauri/src/lib.rs authenticate_with_workos_blocking): a PKCE authorization
//! request with a redirect to a one-time listener on this computer, whose code Brawlback's server
//! then trades for a session (server_api.rs `create_session`).
//!
//! The listener is an HTTP/1.1 server written here, so that what it answers is what Node's
//! `http.createServer` answers, byte for byte (`tests/golden/auth.json`).

use crate::BoxFuture;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ppo_common::abort::AbortSignal;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch, OnceCell};
use tokio::task::AbortHandle;

const WORKOS_AUTHORIZE_URL: &str = "https://api.workos.com/user_management/authorize";
/// Brawlback's public client id at WorkOS (the one its client ships with).
pub const BRAWLBACK_WORKOS_CLIENT_ID: &str = "client_01M5CREEBWWMBRPJMWK3DYD7Z5";
/// How long the browser has.
pub const SIGN_IN_TIMEOUT_MS: u64 = 180_000;

/// A log function (`(message: string) => void`).
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Why a sign-in failed: `SignInCancelled` (its message "Cancelled") or an `Error` with this message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInError {
    Cancelled,
    Failed(String),
}

impl SignInError {
    /// `error.message`.
    pub fn message(&self) -> &str {
        match self {
            SignInError::Cancelled => "Cancelled",
            SignInError::Failed(message) => message,
        }
    }
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInResult {
    pub code: String,
    pub code_verifier: String,
}

fn url_token(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    getrandom::fill(&mut buffer).expect("random bytes");
    URL_SAFE_NO_PAD.encode(buffer)
}

/// `authorizeUrl({ mode, redirectUri, state, challenge, clientId })`.
pub fn authorize_url(mode: &str, redirect_uri: &str, state: &str, challenge: &str, client_id: Option<&str>) -> String {
    let mut url = url::Url::parse(WORKOS_AUTHORIZE_URL).expect("the authorize URL");
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id.unwrap_or(BRAWLBACK_WORKOS_CLIENT_ID))
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("provider", "authkit")
        .append_pair("screen_hint", mode)
        .append_pair("prompt", "login")
        .append_pair("max_age", "0")
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256");
    url.to_string()
}

/// What the listener makes of the browser's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Callback {
    Code(String),
    Error(String),
}

/// `url.searchParams.get(name)`.
fn search_param(url: &url::Url, name: &str) -> Option<String> {
    url.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value.into_owned())
}

/// `readCallback(requestUrl, state)`: the code, an error, or not the callback (`None`).
pub fn read_callback(request_url: &str, state: &str) -> Option<Callback> {
    let base = url::Url::parse("http://127.0.0.1").expect("base");
    let url = base.join(request_url).ok()?;
    if url.path() != "/auth/callback" {
        return None;
    }
    if search_param(&url, "state").as_deref() != Some(state) {
        return Some(Callback::Error("The sign-in answer was not for this request".into()));
    }
    let error = search_param(&url, "error_description").or_else(|| search_param(&url, "error"));
    if let Some(error) = error.filter(|e| !e.is_empty()) {
        return Some(Callback::Error(error));
    }
    match search_param(&url, "code").filter(|c| !c.is_empty()) {
        Some(code) => Some(Callback::Code(code)),
        None => Some(Callback::Error("The sign-in answer had no code".into())),
    }
}

const WARM_UP_PATH: &str = "/reachable";
/// How long the listener keeps an idle connection open: longer than any browser keeps its end.
const KEEP_ALIVE_MS: u64 = 10 * 60_000;
/// Node's `server.headersTimeout`: a request's head must have come this long after its first byte.
const HEADERS_TIMEOUT_MS: u64 = 60_000;

const START_PATH: &str = "/auth/start";

/// What a sign-in answers a request it takes as its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenerAnswer {
    Page(String),
    Redirect(String),
}

/// How often the listener is tried from this computer until a try gets through.
const WARM_UP_EVERY_MS: u64 = 2000;
/// One try's own limit: Windows gives a connection that is never answered 21 seconds.
const WARM_UP_TRY_MS: u64 = 25_000;
/// After this long without one try getting through, the listener is left alone.
const WARM_UP_GIVE_UP_MS: u64 = 10 * 60_000;
/// How long a sign-in waits for the listener to be reachable before it opens the browser anyway.
pub const WARM_UP_WAIT_MS: u64 = 150_000;

/// What a sign-in hands the listener (`attach`).
pub type Handler = Arc<dyn Fn(&str) -> Option<ListenerAnswer> + Send + Sync>;
/// `tryOnce`: one connection to the listener on this port; whether it got through.
pub type TryOnce = Arc<dyn Fn(u16) -> BoxFuture<'static, bool> + Send + Sync>;

#[derive(Default)]
struct State {
    port: u16,
    reached: bool,
    closed: bool,
    handler: Option<(u64, Handler)>,
    next_handler: u64,
    opened_at: Option<Instant>,
    warming: Option<watch::Receiver<Option<bool>>>,
    /// The server's accept loop and its connections (`server.close()`, `closeAllConnections()`).
    tasks: Vec<AbortHandle>,
}

struct Inner {
    log: Log,
    opening: OnceCell<Result<u16, String>>,
    state: Mutex<State>,
    try_once: Mutex<TryOnce>,
}

/// The listener the browser comes back to, and whether it can be reached at all.
///
/// 2026-12-02: on staging, connecting an account never finished.
/// Her PC keeps connections away from a program it has not seen before for its first minutes: each
/// one hangs 21 seconds and fails (measured on the freshly built staging launcher: the first five
/// connections to this listener, 105 seconds in all; then every one gets through, to this listener
/// and to any later one of the same launcher). The browser's way back from the sign-in is such a
/// connection, so a sign-in in the launcher's first minutes hung in the browser and never arrived.
/// Whatever does it (security software inspecting a new program), a launcher is new after every
/// update, on any PC that has the same.
///
/// So the listener is not made for one sign-in at the moment of the click: the launcher opens it
/// once, when it starts, and tries it from this computer until a connection gets through (`ready`).
/// A sign-in opens the browser only then. By the time a player has found Connect account the wait
/// is usually over; a sign-in right after the start waits for it, with the spinner it has anyway.
#[derive(Clone)]
pub struct SignInListener(Arc<Inner>);

impl SignInListener {
    pub fn new(log: Option<Log>) -> Self {
        SignInListener(Arc::new(Inner {
            log: log.unwrap_or_else(|| Arc::new(|_: &str| {})),
            opening: OnceCell::new(),
            state: Mutex::new(State::default()),
            try_once: Mutex::new(Arc::new(|port| Box::pin(try_once(port)))),
        }))
    }

    /// Replaces `tryOnce` (the tests' listener that nothing gets through to).
    #[doc(hidden)]
    pub fn replace_try_once(&self, try_once: TryOnce) {
        *self.0.try_once.lock().unwrap() = try_once;
    }

    /// Starts listening (once). Resolves with the port.
    pub async fn open(&self) -> Result<u16, String> {
        let inner = self.0.clone();
        self.0
            .opening
            .get_or_init(|| async move {
                let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| e.to_string())?;
                let port = listener.local_addr().map_err(|e| e.to_string())?.port();
                let weak = Arc::downgrade(&inner);
                let accept = tokio::spawn(async move {
                    loop {
                        let Ok((stream, _)) = listener.accept().await else { continue };
                        let Some(inner) = weak.upgrade() else { return };
                        let connection = tokio::spawn(serve_connection(Arc::downgrade(&inner), stream));
                        let mut state = inner.state.lock().unwrap();
                        state.tasks.retain(|task| !task.is_finished());
                        if state.closed {
                            connection.abort();
                            return;
                        }
                        state.tasks.push(connection.abort_handle());
                    }
                });
                let mut state = inner.state.lock().unwrap();
                state.tasks.push(accept.abort_handle());
                state.port = port;
                state.opened_at = Some(Instant::now());
                Ok(port)
            })
            .await
            .clone()
    }

    /// `listener.redirectUri`.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}/auth/callback", self.0.state.lock().unwrap().port)
    }

    /// Hands the browser's requests to one sign-in until the function it returns is called. `take`
    /// gives what to answer a request it takes as its own (a page, or where to send the browser), or
    /// `None` for one that is not.
    pub fn attach(&self, take: Handler) -> impl FnOnce() + Send + 'static {
        let mut state = self.0.state.lock().unwrap();
        state.next_handler += 1;
        let id = state.next_handler;
        state.handler = Some((id, take));
        let inner = Arc::downgrade(&self.0);
        move || {
            if let Some(inner) = inner.upgrade() {
                let mut state = inner.state.lock().unwrap();
                if state.handler.as_ref().is_some_and(|(held, _)| *held == id) {
                    state.handler = None;
                }
            }
        }
    }

    /// Resolves true once a connection from this computer has got through to the listener, false when
    /// none has within `max_ms` (or the wait was aborted). The tries go on in the background either way.
    pub async fn ready(&self, max_ms: u64, signal: Option<&AbortSignal>) -> Result<bool, String> {
        self.open().await?;
        let mut warming = {
            let mut state = self.0.state.lock().unwrap();
            if state.reached {
                return Ok(true);
            }
            if state.warming.is_none() {
                state.warming = Some(self.start_warming());
            }
            state.warming.clone().unwrap()
        };
        // `addEventListener("abort")` on a signal that is aborted already never fires.
        let abort = signal.filter(|s| !s.aborted()).cloned();
        let answer = tokio::select! {
            answer = async {
                let answer = warming.wait_for(|v| v.is_some()).await.ok().map(|v| v.unwrap());
                match answer {
                    Some(answer) => answer,
                    None => std::future::pending().await,
                }
            } => answer,
            () = tokio::time::sleep(Duration::from_millis(max_ms)) => false,
            () = async {
                match &abort {
                    Some(signal) => signal.cancelled().await,
                    None => std::future::pending().await,
                }
            } => false,
        };
        Ok(answer)
    }

    fn start_warming(&self) -> watch::Receiver<Option<bool>> {
        let (tx, rx) = watch::channel(None);
        let tx = Arc::new(tx);
        let inner = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            let started = Instant::now();
            let tries = Arc::new(AtomicU32::new(0));
            let mut timer = tokio::time::interval(Duration::from_millis(WARM_UP_EVERY_MS));
            loop {
                timer.tick().await;
                // `stop()` was called (a try got through, or the wait gave up).
                if tx.borrow().is_some() {
                    return;
                }
                let Some(this) = inner.upgrade() else { return };
                let (reached, closed, port) = {
                    let state = this.state.lock().unwrap();
                    (state.reached, state.closed, state.port)
                };
                if reached {
                    continue;
                }
                if closed {
                    // The original's interval goes on ticking (doing nothing) after close: see PORT_NOTES.md.
                    return;
                }
                if started.elapsed() > Duration::from_millis(WARM_UP_GIVE_UP_MS) {
                    (this.log)(&format!(
                        "Brawlback's sign-in: no connection got through to the listener in {} tries; giving up",
                        tries.load(Ordering::SeqCst)
                    ));
                    tx.send_replace(Some(false));
                    return;
                }
                tries.fetch_add(1, Ordering::SeqCst);
                let attempt = (this.try_once.lock().unwrap().clone())(port);
                let (tx, tries, inner) = (tx.clone(), tries.clone(), Arc::downgrade(&this));
                tokio::spawn(async move {
                    let ok = attempt.await;
                    let Some(this) = inner.upgrade() else { return };
                    let waited = {
                        let mut state = this.state.lock().unwrap();
                        if !ok || state.reached {
                            return;
                        }
                        state.reached = true;
                        let since = state.opened_at.map(|t| t.elapsed().as_millis() as f64).unwrap_or(0.0);
                        ppo_common::js::math_round(since / 1000.0)
                    };
                    let tries = tries.load(Ordering::SeqCst);
                    // Said only when it took a while: on most computers the first try gets through at once.
                    if tries > 1 || waited >= 3.0 {
                        (this.log)(&format!(
                            "Brawlback's sign-in: the listener can be reached ({} s after it opened, try {tries})",
                            ppo_common::js::number_to_string(waited)
                        ));
                    }
                    tx.send_replace(Some(true));
                });
            }
        });
        rx
    }

    pub fn close(&self) {
        let mut state = self.0.state.lock().unwrap();
        state.closed = true;
        for task in state.tasks.drain(..) {
            task.abort();
        }
    }
}

/// One connection to the listener from this computer (`http.get` with `agent: false` and a 25 s
/// timeout); whether it got through.
async fn try_once(port: u16) -> bool {
    // `http.get({ host: "127.0.0.1", port, path, agent: false, timeout: WARM_UP_TRY_MS })` (ppo-http's Node http:
    // `Host`, `Connection: close`, as Node writes them); a response of any kind is a connection that got through.
    use ppo_http::node_http::{Agent, NodeHttp, Options, Outcome};
    static HTTP: std::sync::OnceLock<NodeHttp> = std::sync::OnceLock::new();
    let http = HTTP.get_or_init(|| NodeHttp::new(ppo_http::Trust::default()));
    let options = Options {
        secure: false,
        host: "127.0.0.1".into(),
        port: Some(port),
        method: None,
        path: WARM_UP_PATH.into(),
        headers: Vec::new(),
        agent: Agent::None,
        timeout: Some(Duration::from_millis(WARM_UP_TRY_MS)),
        body: None,
        head_only: false,
    };
    matches!(http.request(&options).await, Ok(Outcome::Response { .. }))
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Node's `utcDate()` (`new Date().toUTCString()`), as its responses' `Date`.
fn utc_date() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Days to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        WEEKDAYS[days.rem_euclid(7) as usize],
        day,
        MONTHS[(month - 1) as usize],
        year,
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// One request's head, as Node's parser reads what the listener needs of it.
struct RequestHead {
    method: String,
    target: String,
    keep_alive: bool,
    content_length: usize,
    /// An HTTP/1.1 request without `Host` (Node's `requireHostHeader`).
    missing_host: bool,
}

fn parse_head(head: &[u8]) -> Option<RequestHead> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    // llhttp takes more than one space between the parts.
    let mut parts = lines.next()?.split(' ').filter(|p| !p.is_empty());
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || method.is_empty() || target.is_empty() {
        return None;
    }
    if !method.bytes().all(|b| b.is_ascii_uppercase() || b == b'-') {
        return None;
    }
    let (major, minor) = version.strip_prefix("HTTP/")?.split_once('.')?;
    let digit = |s: &str| (s.len() == 1 && s.as_bytes()[0].is_ascii_digit()).then(|| s.as_bytes()[0] - b'0');
    let (major, minor) = (digit(major)?, digit(minor)?);
    // llhttp_should_keep_alive: a version past 1.0 keeps the connection unless told to close.
    let http11 = major > 0 && minor > 0;
    let mut connection = String::new();
    let mut host = false;
    let mut content_length = 0usize;
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':')?;
        if name.is_empty() || name.contains(' ') {
            return None;
        }
        let value = value.trim_matches([' ', '\t']);
        if name.eq_ignore_ascii_case("connection") {
            connection = value.to_ascii_lowercase();
        } else if name.eq_ignore_ascii_case("host") {
            host = true;
        } else if name.eq_ignore_ascii_case("content-length") {
            content_length = value.parse().ok()?;
        }
    }
    let tokens: Vec<&str> = connection.split(',').map(str::trim).collect();
    let keep_alive = if http11 { !tokens.contains(&"close") } else { tokens.contains(&"keep-alive") };
    let missing_host = major == 1 && minor == 1 && !host;
    Some(RequestHead { method: method.to_string(), target: target.to_string(), keep_alive, content_length, missing_host })
}

/// What the listener answers one request (`answer(request, response)`), with whether the connection
/// stays open after it.
fn respond(inner: &Inner, head: &RequestHead) -> (Vec<u8>, bool) {
    let url = head.target.as_str();
    let date = utc_date();
    let keep = |keep_alive: bool| {
        if keep_alive {
            format!("Connection: keep-alive\r\nKeep-Alive: timeout={}\r\n", KEEP_ALIVE_MS / 1000)
        } else {
            "Connection: close\r\n".to_string()
        }
    };
    if head.missing_host {
        return (
            format!("HTTP/1.1 400 Bad Request\r\nConnection: close\r\nDate: {date}\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n").into_bytes(),
            false,
        );
    }
    if url == WARM_UP_PATH {
        return (format!("HTTP/1.1 204 No Content\r\nConnection: close\r\nDate: {date}\r\n\r\n").into_bytes(), false);
    }
    let handler = inner.state.lock().unwrap().handler.as_ref().map(|(_, h)| h.clone());
    let answer = handler.and_then(|take| take(url));
    let (mut bytes, body) = match answer {
        // The browser's own asks (its icon), and an answer nobody waits for.
        None => (format!("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nDate: {date}\r\n{}\r\n", keep(head.keep_alive)), None),
        Some(ListenerAnswer::Redirect(location)) => (
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nCache-Control: no-store\r\nDate: {date}\r\n{}\r\n",
                keep(head.keep_alive)
            ),
            None,
        ),
        Some(ListenerAnswer::Page(page)) => (
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nDate: {date}\r\n{}\r\n",
                page.len(),
                keep(head.keep_alive)
            ),
            Some(page),
        ),
    };
    let mut out = std::mem::take(&mut bytes).into_bytes();
    if let Some(page) = body.filter(|_| head.method != "HEAD") {
        out.extend_from_slice(page.as_bytes());
    }
    (out, head.keep_alive)
}

/// One connection to the listener: requests read one after the other, each answered, until the
/// connection is closed, an answer closes it, or it was idle `KEEP_ALIVE_MS` after an answer.
async fn serve_connection(inner: std::sync::Weak<Inner>, mut stream: TcpStream) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut piece = [0u8; 4096];
    let mut answered_one = false;
    loop {
        // Waiting for a request's first byte: idle.
        if buffer.is_empty() {
            let idle = if answered_one { KEEP_ALIVE_MS } else { HEADERS_TIMEOUT_MS };
            match tokio::time::timeout(Duration::from_millis(idle), stream.read(&mut piece)).await {
                Ok(Ok(n)) if n > 0 => buffer.extend_from_slice(&piece[..n]),
                _ => return,
            }
        }
        // The rest of its head.
        let head_end = loop {
            if let Some(at) = find(&buffer, b"\r\n\r\n") {
                break at;
            }
            match tokio::time::timeout(Duration::from_millis(HEADERS_TIMEOUT_MS), stream.read(&mut piece)).await {
                Ok(Ok(n)) if n > 0 => buffer.extend_from_slice(&piece[..n]),
                Ok(_) => return,
                Err(_) => {
                    let _ = stream.write_all(b"HTTP/1.1 408 Request Timeout\r\nConnection: close\r\n\r\n").await;
                    return;
                }
            }
        };
        // Leading empty lines before a request line are skipped, as Node's parser does.
        let start = buffer.iter().take(head_end).position(|b| *b != b'\r' && *b != b'\n').unwrap_or(0);
        let Some(head) = parse_head(&buffer[start..head_end]) else {
            let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n").await;
            return;
        };
        let mut rest = buffer.split_off(head_end + 4);
        while rest.len() < head.content_length {
            match stream.read(&mut piece).await {
                Ok(n) if n > 0 => rest.extend_from_slice(&piece[..n]),
                _ => return,
            }
        }
        buffer = rest.split_off(head.content_length);
        let Some(this) = inner.upgrade() else { return };
        let (bytes, keep_alive) = respond(&this, &head);
        drop(this);
        if stream.write_all(&bytes).await.is_err() {
            return;
        }
        answered_one = true;
        if !keep_alive {
            let _ = stream.shutdown().await;
            return;
        }
    }
}

/// The page the browser shows once the launcher has the answer.
pub type Page = Arc<dyn Fn(bool) -> String + Send + Sync>;
/// `openUrl`: opens the page in the browser.
pub type OpenUrl = Arc<dyn Fn(String) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

/// `signInWithBrowser`'s options.
#[derive(Clone)]
pub struct SignInOptions {
    /// "sign-in" or "sign-up".
    pub mode: String,
    pub open_url: OpenUrl,
    pub signal: Option<AbortSignal>,
    pub timeout_ms: Option<u64>,
    /// Brawlback's client id at WorkOS, when its release names another than the one known here.
    pub client_id: Option<String>,
    /// The page the browser shows once the launcher has the answer.
    pub page: Option<Page>,
    /// The launcher's own listener, open since its start; without one, a listener for this sign-in alone.
    pub listener: Option<SignInListener>,
    /// How long to wait for the listener to be reachable before the browser is opened anyway.
    pub warm_up_ms: Option<u64>,
    /// Each step, for the launcher's log: a sign-in that never comes back leaves nothing else to go by.
    /// Never the code or the state.
    pub log: Option<Log>,
}

impl SignInOptions {
    pub fn new(mode: &str, open_url: OpenUrl) -> Self {
        SignInOptions {
            mode: mode.into(),
            open_url,
            signal: None,
            timeout_ms: None,
            client_id: None,
            page: None,
            listener: None,
            warm_up_ms: None,
            log: None,
        }
    }
}

/// Opens the sign-in page (`open_url`) and waits for the browser to come back to the listener.
/// Fails with `Cancelled` when `signal` aborts, and after SIGN_IN_TIMEOUT_MS.
///
/// The browser is not sent to the sign-in page directly but to the listener (`/auth/start`), which
/// sends it on. So the browser has a connection to the listener before the player signs in, and it
/// comes back on that connection (browsers keep one open for a minute or two: Firefox 115 s) instead
/// of having to make a new one at the end, which is the moment a connection that does not get
/// through loses the whole sign-in (tried with Firefox: the answer came on the same connection 40 s
/// later). And a browser that can't reach the launcher at all shows so at once, not after the
/// player has signed in.
pub async fn sign_in_with_browser(opts: SignInOptions) -> Result<SignInResult, SignInError> {
    let state = url_token(32);
    let start = url_token(16);
    let code_verifier = url_token(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(code_verifier.as_bytes()));
    let page: Page = opts.page.clone().unwrap_or_else(|| {
        Arc::new(|ok| {
            if ok {
                "Authentication complete. You can return to the launcher.".into()
            } else {
                "Authentication failed. You can return to the launcher.".into()
            }
        })
    });
    let log: Log = opts.log.clone().unwrap_or_else(|| Arc::new(|_: &str| {}));
    let started = Instant::now();

    let listener = opts.listener.clone().unwrap_or_else(|| SignInListener::new(Some(log.clone())));
    let own_listener = opts.listener.is_none();
    let result = run_sign_in(&opts, &listener, &state, &start, &code_verifier, &challenge, page, log, started).await;
    if own_listener {
        listener.close();
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn run_sign_in(
    opts: &SignInOptions,
    listener: &SignInListener,
    state: &str,
    start: &str,
    code_verifier: &str,
    challenge: &str,
    page: Page,
    log: Log,
    started: Instant,
) -> Result<SignInResult, SignInError> {
    let since = move || since_text(started);
    listener.open().await.map_err(SignInError::Failed)?;
    let signal = opts.signal.as_ref();
    // The browser is opened once its way back works: see SignInListener.
    if signal.is_some_and(|s| s.aborted()) {
        return Err(SignInError::Cancelled);
    }
    if !listener.ready(opts.warm_up_ms.unwrap_or(WARM_UP_WAIT_MS), signal).await.map_err(SignInError::Failed)? {
        if signal.is_some_and(|s| s.aborted()) {
            log(&format!("Brawlback's sign-in: cancelled after {}, before the browser was opened", since()));
            return Err(SignInError::Cancelled);
        }
        log(&format!(
            "Brawlback's sign-in: the listener could not be reached from this computer in {}; opening the page anyway",
            since()
        ));
    }
    let redirect_uri = listener.redirect_uri();
    log(&format!("Brawlback's sign-in: the browser is opened on the listener, to come back to {redirect_uri}"));
    let authorize = authorize_url(&opts.mode, &redirect_uri, state, challenge, opts.client_id.as_deref().filter(|c| !c.is_empty()));

    let requests = Arc::new(AtomicU32::new(0));
    let cancelled = |requests: &AtomicU32| {
        log(&format!(
            "Brawlback's sign-in: cancelled after {}, the browser had not come back ({} request(s))",
            since(),
            requests.load(Ordering::SeqCst)
        ));
        Err(SignInError::Cancelled)
    };
    if signal.is_some_and(|s| s.aborted()) {
        return cancelled(&requests);
    }
    let (tx, rx) = oneshot::channel::<Result<SignInResult, SignInError>>();
    let settle = Arc::new(Mutex::new(Some(tx)));
    let settle_with = {
        let settle = settle.clone();
        move |result: Result<SignInResult, SignInError>| {
            if let Some(tx) = settle.lock().unwrap().take() {
                let _ = tx.send(result);
            }
        }
    };
    let release = {
        let (requests, log, settle_with) = (requests.clone(), log.clone(), settle_with.clone());
        let (start, state, code_verifier) = (start.to_string(), state.to_string(), code_verifier.to_string());
        listener.attach(Arc::new(move |url: &str| {
            requests.fetch_add(1, Ordering::SeqCst);
            if url == format!("{START_PATH}?n={start}") {
                log(&format!(
                    "Brawlback's sign-in: the browser reached the listener after {since} and goes on to the sign-in page",
                    since = since()
                ));
                return Some(ListenerAnswer::Redirect(authorize.clone()));
            }
            let Some(answer) = read_callback(url, &state) else {
                log(&format!(
                    "Brawlback's sign-in: the listener was asked for {}, not the answer",
                    url.split('?').next().unwrap_or("")
                ));
                return None;
            };
            let ok = matches!(answer, Callback::Code(_));
            match answer {
                Callback::Code(code) => {
                    log(&format!("Brawlback's sign-in: the browser came back with a code after {}", since()));
                    settle_with(Ok(SignInResult { code, code_verifier: code_verifier.clone() }));
                }
                Callback::Error(error) => {
                    log(&format!("Brawlback's sign-in: the browser came back after {} with: {error}", since()));
                    settle_with(Err(SignInError::Failed(error)));
                }
            }
            Some(ListenerAnswer::Page(page(ok)))
        }))
    };
    let port = url::Url::parse(&redirect_uri).ok().and_then(|u| u.port()).map(|p| p.to_string()).unwrap_or_default();
    let opening = (opts.open_url)(format!("http://127.0.0.1:{port}{START_PATH}?n={start}"));
    {
        let settle_with = settle_with.clone();
        tokio::spawn(async move {
            if let Err(error) = opening.await {
                settle_with(Err(SignInError::Failed(error)));
            }
        });
    }
    let timeout_ms = opts.timeout_ms.unwrap_or(SIGN_IN_TIMEOUT_MS);
    let result = tokio::select! {
        biased;
        result = rx => result.unwrap_or(Err(SignInError::Cancelled)),
        () = async {
            match signal {
                Some(signal) => signal.cancelled().await,
                None => std::future::pending().await,
            }
        } => cancelled(&requests),
        () = tokio::time::sleep(Duration::from_millis(timeout_ms)) => {
            log(&format!(
                "Brawlback's sign-in: the browser never came back ({}, {} request(s) to the listener)",
                since(),
                requests.load(Ordering::SeqCst)
            ));
            Err(SignInError::Failed("Authentication timed out".into()))
        }
    };
    settle.lock().unwrap().take();
    release();
    result
}

/// `since()`: whole seconds since the sign-in began, `Math.round`ed.
fn since_text(started: Instant) -> String {
    format!("{} s", ppo_common::js::number_to_string(ppo_common::js::math_round(started.elapsed().as_millis() as f64 / 1000.0)))
}
