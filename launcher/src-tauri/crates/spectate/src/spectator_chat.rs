//! spectate/spectator_chat.ts.
//!
//! Spectator chat (docs/design/spectating.md §6.4; docs/spectate-protocol.md §3, §4.1): everyone watching a live
//! game chats in the playback Dolphin's chat window. The players of that game never see it (accounts never sends it
//! to a game), and spectators never see the players' chat. It isn't end-to-end encrypted, so the window has no
//! padlock: an eye with how many watch instead, which lists them.
//!
//! The playback Dolphin has no account and no internet connection, so the launcher is the chat's client: the watch
//! stream's `welcome`, `chat` and `spectators` events become `<comm>.chat.json`, which Dolphin follows; what the
//! spectator types, ignores or reports comes back in Dolphin's status (`chat`), and the launcher sends it and says
//! in the file which it took (`done`). A refused line comes back as a notice with the server's message.
//!
//! The two files (`SpectatorChatFile`, `SpectatorListFile` of dolphin/types.ts) are given to `write` and
//! `write_list` as the JSON values the TypeScript's objects are, keys in its order; Dolphin's outbox
//! (`SpectatorChatOutbox`) is taken as the JSON it wrote, and read as the TypeScript reads it.

use crate::chain::{detach, remember_runtime, Chain, Gate, Hold};
use crate::js::{encode_uri_component, number_value, optional_member, to_number, truthy, JsError};
use crate::uid::Uid;
use futures::future::BoxFuture;
use ppo_common::node_fetch::{HeadersInit, RequestBody, RequestInit};
use ppo_core::Scope;
use ppo_http::undici::Fetch;
use ppo_ipc::IpcResult;
use ppo_social::js::{integer, json_stringify};
use serde_json::{json, Map, Value};
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};

const LOG: Scope = Scope::new("");

/// The lines the file keeps (Dolphin's window keeps as many).
pub const MAX_LINES: usize = 100;
/// The Spectators window's page (the server's largest), and how many names it loads at most.
pub const LIST_PAGE: usize = 200;
pub const MAX_LISTED: usize = 20_000;

/// `{ uid, name, code }`
#[derive(Debug, Clone, PartialEq, Eq)]
struct Name {
    uid: String,
    name: String,
    code: String,
}

impl Name {
    fn value(&self) -> Value {
        json!({ "uid": self.uid, "name": self.name, "code": self.code })
    }
}

#[derive(Debug, Clone)]
enum Line {
    /// Someone's line, with the server's id of it.
    Said { server_id: f64, uid: String, name: String, code: String, text: String },
    /// The launcher's (a send refused): the server's message, whatever it is.
    Notice(Value),
}

#[derive(Debug, Clone)]
struct FileLine {
    id: f64,
    line: Line,
}

pub struct SpectatorChatDeps {
    pub base_url: String,
    pub user_agent: String,
    pub get_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    /// Writes the file for the playback Dolphin (null: no spectator chat); false when it isn't open.
    pub write: Arc<dyn Fn(Option<Value>) -> BoxFuture<'static, IpcResult<bool>> + Send + Sync>,
    /// Writes the Spectators window's list (null: none).
    pub write_list: Arc<dyn Fn(Option<Value>) -> BoxFuture<'static, IpcResult<bool>> + Send + Sync>,
    /// The ignore list shared with the game and the account (`chat-hidden.json` in the netplay User folder).
    /// An error of the call itself is one the TypeScript's function threw before it had a promise
    /// (the chat file is then not written); an error of the future is a rejected promise (no list).
    #[allow(clippy::type_complexity)]
    pub read_hidden: Arc<dyn Fn() -> IpcResult<BoxFuture<'static, IpcResult<Vec<String>>>> + Send + Sync>,
    pub set_hidden: Arc<dyn Fn(String, bool) -> BoxFuture<'static, IpcResult<()>> + Send + Sync>,
    /// The launcher's Disable Chat.
    pub disabled: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The TypeScript's `fetch`: the client the requests are made with (none: Node's fetch,
    /// `ppo_common::node_fetch::global()`, whose connection pool every module's requests share).
    pub http: Option<Arc<Fetch>>,
}

struct Inner {
    account: Option<Uid>,
    stream: Option<String>,
    /// As the file has it (`None`: left out, as JSON.stringify leaves `undefined`).
    you: Option<Value>,
    over: bool,
    /// A number, unless the list's entry had something else for `spectators`.
    count: Value,
    spectators: Vec<Name>,
    lines: Vec<FileLine>,
    /// The launcher's line ids: increasing over every stream (Dolphin numbers them in its own run).
    next_id: f64,
    /// The outbox items taken, of Dolphin's run `run`.
    done: Option<(String, f64)>,
    busy: bool,
    /// The Spectators window's list so far, and where its next page starts (null: no more).
    listed: Vec<Name>,
    list_next: Option<String>,
    list_loaded: bool,
    dirty: bool,
}

struct Shared {
    deps: SpectatorChatDeps,
    http: Option<Arc<Fetch>>,
    inner: Mutex<Inner>,
    writing: Chain,
    /// The ignore list read from disk is not taken while this is held (see `hold_disk`).
    disk: Gate,
}

#[derive(Clone)]
pub struct SpectatorChat {
    shared: Arc<Shared>,
}

/// An answer: its body, or why not (the server's message, whatever it is).
enum Answer {
    Ok(Value),
    Refused(Value),
}

fn is_server_line(l: &Value) -> bool {
    l.is_object()
        && integer(l.get("id")).is_some()
        && l.get("uid").is_some_and(Value::is_string)
        && l.get("text").is_some_and(Value::is_string)
        && l.get("displayName").is_some_and(Value::is_string)
}

fn names(list: Option<&Value>) -> Option<Vec<Name>> {
    let list = list?.as_array()?;
    Some(
        list.iter()
            .filter_map(|n| {
                let uid = n.get("uid")?.as_str()?;
                let name = n.get("displayName")?.as_str()?;
                let code = n.get("connectCode").and_then(Value::as_str).unwrap_or("");
                Some(Name { uid: uid.to_owned(), name: name.to_owned(), code: code.to_owned() })
            })
            .collect(),
    )
}

/// `Math.max(count, length)`
fn at_least(count: &Value, length: usize) -> Value {
    let count = to_number(Some(count));
    number_value(if count.is_nan() { f64::NAN } else { count.max(length as f64) })
}

/// `await resp.json().catch(() => null)`: the body as JSON, or null.
pub(crate) fn json_of(body: &[u8]) -> Value {
    let text = String::from_utf8_lossy(body);
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).unwrap_or(Value::Null)
}

/// `body?.error?.message ?? fallback`
pub(crate) fn error_message(body: &Value, status: u16) -> Value {
    match optional_member(optional_member(Some(body), "error"), "message") {
        Some(message) if !message.is_null() => message.clone(),
        _ => Value::String(format!("HTTP {status}")),
    }
}

impl Inner {
    fn forget_list(&mut self) -> bool {
        let had = self.list_loaded;
        self.listed = Vec::new();
        self.list_next = None;
        self.list_loaded = false;
        had
    }

    fn add_line(&mut self, line: Option<&Value>) -> bool {
        let Some(line) = line.filter(|l| is_server_line(l)) else {
            return false;
        };
        let server_id = integer(line.get("id")).expect("checked");
        if self.lines.iter().any(|l| matches!(&l.line, Line::Said { server_id: had, .. } if *had == server_id)) {
            return false;
        }
        let text = |key: &str| line.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let id = self.next_id;
        self.next_id += 1.0;
        self.lines.push(FileLine {
            id,
            line: Line::Said { server_id, uid: text("uid"), name: text("displayName"), code: text("connectCode"), text: text("text") },
        });
        self.trim();
        true
    }

    fn notice(&mut self, text: Value) {
        let id = self.next_id;
        self.next_id += 1.0;
        self.lines.push(FileLine { id, line: Line::Notice(text) });
        self.trim();
    }

    fn trim(&mut self) {
        if self.lines.len() > MAX_LINES {
            let over = self.lines.len() - MAX_LINES;
            self.lines.drain(..over);
        }
    }
}

impl SpectatorChat {
    pub fn new(mut deps: SpectatorChatDeps) -> Self {
        remember_runtime();
        let http = deps.http.take();
        let inner = Inner {
            account: None,
            stream: None,
            you: Some(Value::String(String::new())),
            over: false,
            count: Value::from(0),
            spectators: Vec::new(),
            lines: Vec::new(),
            next_id: 1.0,
            done: None,
            busy: false,
            listed: Vec::new(),
            list_next: None,
            list_loaded: false,
            dirty: false,
        };
        Self { shared: Arc::new(Shared { deps, http, inner: Mutex::new(inner), writing: Chain::new(), disk: Gate::default() }) }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.shared.inner.lock().unwrap()
    }

    fn deps(&self) -> &SpectatorChatDeps {
        &self.shared.deps
    }

    /// `void this.deps.writeList(null).catch(() => undefined)`
    fn drop_list_file(&self) {
        let written = (self.deps().write_list)(None);
        detach(async move {
            let _ = written.await;
        });
    }

    /// Watching `stream` as `account` (a new stream: its own chat). `count`: how many watch (0 when not said).
    pub fn start(&self, account: impl Into<Uid>, stream: &str, count: Value) {
        let account: Uid = account.into();
        let had = {
            let mut s = self.inner();
            if s.stream.as_deref() == Some(stream) && s.account.as_ref().is_some_and(|a| a.same(&account)) {
                return;
            }
            s.you = account.json();
            s.account = Some(account);
            s.stream = Some(stream.to_owned());
            s.over = false;
            s.count = count;
            s.spectators = Vec::new();
            s.lines = Vec::new();
            s.forget_list()
        };
        if had {
            self.drop_list_file();
        }
        self.changed();
    }

    /// Not watching any more: the window goes.
    pub fn stop(&self) {
        let had = {
            let mut s = self.inner();
            if s.stream.is_none() {
                return;
            }
            s.stream = None;
            s.account = None;
            s.lines = Vec::new();
            s.spectators = Vec::new();
            s.forget_list()
        };
        if had {
            self.drop_list_file();
        }
        self.changed();
    }

    /// The stream is over: the lines stay, nothing more can be sent.
    pub fn end(&self) {
        {
            let mut s = self.inner();
            if s.stream.is_none() || s.over {
                return;
            }
            s.over = true;
        }
        self.changed();
    }

    /// A watch event of the stream watched (`welcome`, `chat`, `spectators`; the others are ignored).
    pub fn on_event(&self, stream: &str, ev: &Value) {
        {
            let mut s = self.inner();
            if s.stream.as_deref() != Some(stream) {
                return;
            }
            match ev.get("type").and_then(Value::as_str) {
                Some("welcome") => {
                    if let Some(you) = ev.get("you").and_then(Value::as_str) {
                        s.you = Some(Value::String(you.to_owned()));
                    }
                    let count = optional_member(ev.get("stream"), "spectators");
                    if integer(count).is_some() {
                        s.count = count.expect("checked").clone();
                    }
                    if let Some(listed) = names(ev.get("spectators")) {
                        s.spectators = listed;
                    }
                    // A reconnect's welcome has lines already shown.
                    for line in ev.get("chat").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
                        s.add_line(Some(line));
                    }
                }
                Some("chat") => {
                    if !s.add_line(ev.get("line")) {
                        return;
                    }
                }
                Some("spectators") => {
                    if integer(ev.get("count")).is_some() {
                        s.count = ev.get("count").expect("checked").clone();
                    }
                    if let Some(listed) = names(ev.get("names")) {
                        s.spectators = listed;
                    }
                }
                _ => return,
            }
        }
        self.changed();
    }

    /// The file as it is now (exposed for tests).
    pub async fn file(&self) -> Result<Option<Value>, JsError> {
        let watching = self.inner().stream.is_some();
        if !watching || (self.deps().disabled)() {
            return Ok(None);
        }
        let hidden = (self.deps().read_hidden)()?.await.unwrap_or_default();
        // (readHidden waits for the disk: its answer comes after the stretch that runs now.)
        self.shared.disk.passed().await;
        let s = self.inner();
        let mut file = Map::new();
        // (As it is now: a chat stopped while the ignore list was read has no stream.)
        file.insert("stream".into(), s.stream.clone().map(Value::String).unwrap_or(Value::Null));
        if let Some(you) = &s.you {
            file.insert("you".into(), you.clone());
        }
        file.insert("over".into(), Value::Bool(s.over));
        file.insert("count".into(), at_least(&s.count, s.spectators.len()));
        file.insert("spectators".into(), Value::Array(s.spectators.iter().map(Name::value).collect()));
        let lines = s.lines.iter().map(|l| match &l.line {
            Line::Said { uid, name, code, text, .. } => {
                json!({ "id": number_value(l.id), "uid": uid, "name": name, "code": code, "text": text })
            }
            Line::Notice(notice) => json!({ "id": number_value(l.id), "notice": notice }),
        });
        file.insert("lines".into(), Value::Array(lines.collect()));
        file.insert("hidden".into(), Value::Array(hidden.into_iter().map(Value::String).collect()));
        if let Some((run, seq)) = &s.done {
            file.insert("done".into(), json!({ "run": run, "seq": number_value(*seq) }));
        }
        Ok(Some(Value::Object(file)))
    }

    fn changed(&self) {
        self.inner().dirty = true;
        let this = self.clone();
        self.shared.writing.then(async move {
            if let Err(err) = this.write_now().await {
                LOG.warn(format!("spectator chat: {}", err.message));
            }
        });
    }

    async fn write_now(&self) -> Result<(), JsError> {
        {
            let mut s = self.inner();
            if !s.dirty {
                return Ok(());
            }
            s.dirty = false;
        }
        let file = self.file().await?;
        if !(self.deps().write)(file).await? {
            // The playback Dolphin isn't open yet: written again by the next flush().
            self.inner().dirty = true;
        }
        Ok(())
    }

    /// Writes the file if it changed since (or couldn't be written yet). Runs to the TypeScript's
    /// first `await` when called; the future it gives is done when the file is written.
    pub fn flush(&self) -> impl Future<Output = ()> + Send + 'static {
        if self.inner().dirty {
            self.changed();
        }
        self.shared.writing.settled()
    }

    /// The file is not written until what this gives is dropped.
    pub(crate) fn hold(&self) -> crate::chain::Hold {
        self.shared.writing.hold()
    }

    /// The ignore list's reading (which waits for the disk in the TypeScript) does not end until
    /// what this gives is dropped: a stretch of the client that ran without waiting comes first.
    pub(crate) fn hold_disk(&self) -> Hold {
        self.shared.disk.hold()
    }

    /// Written again (Disable Chat changed, or the ignore list).
    pub fn refresh(&self) {
        self.changed();
    }

    /// Dolphin's outbox from its status: does what is new, in order, then says so in the file.
    /// What it will do is decided when this is called (the TypeScript's method up to its first
    /// `await`); the future it gives does it.
    pub fn on_outbox(&self, outbox: Option<&Value>) -> impl Future<Output = ()> + Send + 'static {
        let plan = (|| {
            let outbox = outbox.filter(|o| truthy(Some(o)))?;
            let run = outbox.get("run")?.as_str()?;
            let out = outbox.get("out")?.as_array()?;
            let mut s = self.inner();
            if s.busy {
                return None;
            }
            let after = match &s.done {
                Some((had, seq)) if had == run => *seq,
                _ => 0.0,
            };
            let mut todo: Vec<(f64, Value)> = out
                .iter()
                .filter_map(|item| Some((integer(item.as_object()?.get("seq"))?, item)))
                .filter(|(seq, _)| *seq > after)
                .map(|(seq, item)| (seq, item.clone()))
                .collect();
            if todo.is_empty() {
                return None;
            }
            todo.sort_by(|a, b| a.0.partial_cmp(&b.0).expect("whole numbers"));
            s.busy = true;
            Some((run.to_owned(), todo))
        })();
        let this = self.clone();
        async move {
            let Some((run, todo)) = plan else {
                return;
            };
            /// `finally { this.busy = false }`
            struct Busy(SpectatorChat);
            impl Drop for Busy {
                fn drop(&mut self) {
                    self.0.shared.inner.lock().unwrap_or_else(|e| e.into_inner()).busy = false;
                }
            }
            {
                let _busy = Busy(this.clone());
                for (seq, item) in todo {
                    if let Err(err) = this.take(&item).await {
                        LOG.warn(format!("spectator chat: {}", err.message));
                    }
                    this.inner().done = Some((run.clone(), seq));
                }
            }
            this.changed();
        }
    }

    async fn take(&self, item: &Value) -> Result<(), JsError> {
        let (stream, account) = {
            let s = self.inner();
            (s.stream.clone(), s.account.clone())
        };
        // Typed for a game no longer watched: dropped.
        let (Some(stream), Some(account)) = (stream.filter(|s| !s.is_empty()), account.filter(Uid::truthy)) else {
            return Ok(());
        };
        if item.get("stream").and_then(Value::as_str) != Some(&stream) {
            return Ok(());
        }
        let still = |this: &Self| this.inner().stream.as_deref() == Some(&stream);
        if let Some(send) = item.get("send").and_then(Value::as_str) {
            let r = self.post(&account, &format!("/v1/live/{stream}/chat"), json!({ "text": send })).await;
            if !still(self) {
                return Ok(());
            }
            match r {
                Answer::Ok(body) => {
                    self.inner().add_line(optional_member(Some(&body), "line"));
                }
                Answer::Refused(message) => self.inner().notice(message),
            }
            return Ok(());
        }
        if let Some(hide) = item.get("hide").and_then(Value::as_str) {
            (self.deps().set_hidden)(hide.to_owned(), item.get("hidden") == Some(&Value::Bool(true))).await?;
            return Ok(());
        }
        if let Some(report) = integer(item.get("report")) {
            let line = self.inner().lines.iter().find(|l| l.id == report).cloned();
            let Some(FileLine { line: Line::Said { server_id, name, .. }, .. }) = line else {
                return Ok(());
            };
            let r = self.post(&account, &format!("/v1/live/{stream}/report"), json!({ "line": number_value(server_id), "reason": "" })).await;
            if still(self) {
                // The game's own words for it (Online/Chat.cpp).
                self.inner().notice(match r {
                    Answer::Ok(_) => Value::String(format!("Reported {name}.")),
                    Answer::Refused(message) => message,
                });
            }
            return Ok(());
        }
        match item.get("list").and_then(Value::as_str) {
            Some(list @ ("first" | "next")) => self.load_list(&account, &stream, list == "first").await,
            _ => Ok(()),
        }
    }

    /// The Spectators window's first page (again), or its next one: written for Dolphin before `done` says so.
    async fn load_list(&self, account: &Uid, stream: &str, first: bool) -> Result<(), JsError> {
        let after = {
            let mut s = self.inner();
            if first {
                s.listed = Vec::new();
                s.list_next = None;
                String::new()
            } else {
                if !s.list_loaded || s.listed.len() >= MAX_LISTED {
                    return Ok(());
                }
                let Some(next) = &s.list_next else {
                    return Ok(());
                };
                format!("&after={}", encode_uri_component(next))
            }
        };
        let r = self.request(account, "GET", &format!("/v1/live/{stream}/spectators?limit={LIST_PAGE}{after}"), None).await;
        let list = {
            let mut s = self.inner();
            if s.stream.as_deref() != Some(stream) {
                return Ok(());
            }
            let body = match r {
                Answer::Ok(body) => body,
                Answer::Refused(message) => {
                    s.notice(message);
                    return Ok(());
                }
            };
            let page = names(optional_member(Some(&body), "spectators")).unwrap_or_default();
            let known: std::collections::HashSet<String> = s.listed.iter().map(|n| n.uid.clone()).collect();
            s.listed.extend(page.into_iter().filter(|n| !known.contains(&n.uid)));
            s.list_next = optional_member(Some(&body), "next").and_then(Value::as_str).map(str::to_owned);
            let count = optional_member(Some(&body), "count");
            if integer(count).is_some() {
                s.count = count.expect("checked").clone();
            }
            s.list_loaded = true;
            json!({
                "stream": stream,
                "count": at_least(&s.count, s.listed.len()),
                "names": s.listed.iter().map(Name::value).collect::<Vec<_>>(),
                "more": s.list_next.is_some() && s.listed.len() < MAX_LISTED,
            })
        };
        (self.deps().write_list)(Some(list)).await?;
        Ok(())
    }

    async fn post(&self, account: &Uid, p: &str, body: Value) -> Answer {
        self.request(account, "POST", p, Some(body)).await
    }

    async fn request(&self, account: &Uid, method: &str, p: &str, body: Option<Value>) -> Answer {
        let Some(token) = (self.deps().get_token)(account.key()).await.filter(|t| !t.is_empty()) else {
            return Answer::Refused("Log in to watch live games.".into());
        };
        let base = &self.deps().base_url;
        // `{ Authorization, "User-Agent" }`, then `headers["Content-Type"]` with a body.
        let mut headers = vec![("Authorization".to_owned(), format!("Bearer {token}")), ("User-Agent".to_owned(), self.deps().user_agent.clone())];
        if body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        let init = RequestInit {
            method: Some(method.to_owned()),
            headers: HeadersInit::List(headers),
            body: body.as_ref().map(|body| RequestBody::Text(json_stringify(body))),
            ..RequestInit::default()
        };
        let fetch = self.shared.http.as_deref().unwrap_or_else(|| ppo_common::node_fetch::global());
        let mut resp = match Box::pin(fetch.fetch(&format!("{base}{p}"), init)).await {
            Ok(resp) => resp,
            // What fetch threw (`TypeError: fetch failed`), its message.
            Err(err) => return Answer::Refused(err.message.into()),
        };
        let status = resp.status;
        // `resp.json().catch(() => null)`
        let json = resp.bytes().await.ok().map(|b| json_of(&b)).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            return Answer::Refused(error_message(&json, status));
        }
        Answer::Ok(json)
    }
}
