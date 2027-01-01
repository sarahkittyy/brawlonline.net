//! The launcher's social connection (docs/social-protocol.md): one server-sent event
//! stream from accounts (`GET /v1/social/stream`) for the active account, which is the player's
//! presence and carries everything for them; sending is plain requests.
//!
//! Everything that arrives is hostile until checked: the server's lists and events are validated
//! field by field, a DM must come from a listed player with the session key it was listed with,
//! open with the pair key, carry a sequence number above the last one from that key and a valid
//! signature by the player's identity key, and its text goes through the chat cleaner. The renderer
//! only ever sees cleaned text.
//!
//! The order of things: each stretch of work that runs without waiting runs whole, and the state's
//! listeners are told once after it. Such a stretch is a [`Section`]: the client's lock held, and
//! the listeners told when it is let go.
//! Listeners are called with no lock held, one at a time and in the order things happened (the
//! events of a stretch, then its state), so a listener may ask the client anything.

use crate::chat_history::{parse_proof, ChatHistory, MAX_CONVERSATIONS, MAX_SIGNED_TEXT_BYTES};
use crate::chat_text::{clean_bytes, clean_text, MAX_NAME_CODE_POINTS, MAX_TEXT_CODE_POINTS};
use crate::crypto::{
    box_ad, dm_group, encode_plaintext, from_hex_value, identity_public, is_valid_identity_key, kx_public, open, pair_key,
    parse_plaintext, random_nonce, random_secret, seal, session_group, sign_kx, sign_message, to_hex, verify_kx,
    verify_message, MAX_BOX_BYTES,
};
use crate::feeds::{apply_feed_event, diff_feed, Obj};
use crate::payload;
use crate::js::{date_parse, integer, json_stringify, safe_integer, slice_whole, string_of};
use crate::search_found::parse_search_found;
use crate::shared_files::{
    hidden_stamp, is_uid, load_identity_seed, read_hidden, read_hidden_file, synced_hidden_file, uid_of, unique_uids,
    write_hidden, HIDDEN_FILE, MAX_HIDDEN,
};
use crate::types::*;
use futures::future::BoxFuture;
use indexmap::IndexMap;
use ppo_common::badges::{is_icon_id, parse_badges};
use ppo_common::js::timeout_duration;
use ppo_common::node_fetch::{AbortController, HeadersInit, RequestBody, RequestInit, Signal};
use ppo_http::error::ABORT_MESSAGE;
use ppo_http::undici::Fetch;
use ppo_common::profile::{character_name, country_name};
use ppo_core::Scope;
use ppo_ipc::{IpcError, IpcResult};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::Notify;

const LOG: Scope = Scope::new("social");

/// Lines kept per conversation.
pub const MAX_LINES: usize = 200;
/// Players listed at most.
pub const MAX_ONLINE: usize = 5000;
/// The server comments every 15 s; nothing for this long means the stream is dead.
pub const IDLE_TIMEOUT_MS: u64 = 45_000;
/// How long an invite is shown (the server lets it be answered for 120 s).
pub const INVITE_SHOWN_MS: f64 = 110_000.0;
/// How often the ignore list file is checked for the game's changes.
const HIDDEN_POLL_MS: u64 = 2000;
/// Players in each of the friend lists at most (the server keeps 500 friends, 100 sent requests).
pub const MAX_FRIEND_LIST: usize = 2000;
/// Profiles looked up per messages list or Ignored Users read (players this launcher can't name).
pub const MAX_PLAYER_LOOKUPS: usize = 10;
/// Ignore list changes sent to the server in one go (the rest wait for the next look).
const MAX_IGNORE_CALLS: usize = 100;
/// An event's size at most: the feeds' whole lists (feeds.rs) are the largest, the live games about 120 KB at 500
/// players online.
const MAX_EVENT_BYTES: usize = 4 * 1024 * 1024;
/// A feed's list goes to the renderer at most this often (the server sends changes every second).
pub const FEED_EMIT_MS: f64 = 2000.0;
/// Asking for the stream again while another launcher of the account has it (bug report #835), unless the server
/// says when.
pub const ELSEWHERE_RETRY_MS: f64 = 60_000.0;
const ELSEWHERE_MESSAGE: &str = "You're signed in on another launcher.";
/// Asking for the feeds again after the server refused (an older server has no feeds: the lists are polled).
const FEED_RETRY_MS: f64 = 60_000.0;
/// Messages in a DM report at most (the server's, as mm's `chat-report`).
pub const MAX_REPORT_MESSAGES: usize = 20;

/// A received DM's signature, kept for a report; `raw` only when the cleaner changed the signed text.
fn proof_of(seq: u64, sig: &[u8], signed: &[u8], cleaned: &str) -> Option<ChatProof> {
    // A text JSON can't carry as signed (the server reads it as a string) can't be proven.
    let raw = std::str::from_utf8(signed).ok()?;
    Some(ChatProof { seq: seq.to_string(), sig: to_hex(sig), raw: (raw != cleaned).then(|| raw.to_owned()) })
}

const MAX_WELCOME_BYTES: usize = 4 * 1024 * 1024;
const BACKOFF_MS: [f64; 6] = [1000.0, 2000.0, 5000.0, 10_000.0, 20_000.0, 30_000.0];

struct Peer {
    player: SocialPlayer,
    id_key: Vec<u8>,
    kx: Vec<u8>,
    kx_sig: Vec<u8>,
    /// `None` until checked; false: the session key isn't signed by the identity key.
    verified: Option<bool>,
    key: Option<[u8; 32]>,
}

/// An `AbortController` and its signal in one.
#[derive(Clone, Default)]
pub struct AbortSignal(Arc<(AtomicBool, Notify)>);

impl AbortSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn abort(&self) {
        self.0 .0.store(true, Ordering::SeqCst);
        self.0 .1.notify_waiters();
    }

    pub fn aborted(&self) -> bool {
        self.0 .0.load(Ordering::SeqCst)
    }

    /// Returns once aborted.
    pub async fn wait(&self) {
        loop {
            let notified = self.0 .1.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.aborted() {
                return;
            }
            notified.await;
        }
    }
}

pub type Sleep = Arc<dyn Fn(f64, AbortSignal) -> BoxFuture<'static, ()> + Send + Sync>;

pub struct SocialClientDeps {
    pub base_url: String,
    pub user_agent: String,
    pub get_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    /// Dolphin's online folder, or the error that there is none.
    pub online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync>,
    /// Where conversations are kept across launches (none: they last as long as the client).
    pub history: Option<Arc<ChatHistory>>,
    /// The client the requests are made with (none: the Node-fetch client,
    /// `ppo_common::node_fetch::global()`, whose connection pool every module's requests share).
    pub http: Option<Arc<Fetch>>,
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
    pub sleep: Option<Sleep>,
    /// `Math.random` (a test pins it).
    pub random: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
}

/// Why a stream is over. `fatal`: for good (until the next `connect`). `elsewhere`: another launcher of the account
/// has the stream; this one asks again later, as a resume, which the server holds while that one is there.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamEnd {
    pub fatal: bool,
    pub elsewhere: bool,
    pub message: String,
    pub retry_after_ms: Option<f64>,
}

impl StreamEnd {
    fn new(fatal: bool, message: impl Into<String>) -> Self {
        Self { fatal, elsewhere: false, message: message.into(), retry_after_ms: None }
    }

    fn elsewhere(retry_after_ms: Option<f64>) -> Self {
        Self { fatal: false, elsewhere: true, message: ELSEWHERE_MESSAGE.into(), retry_after_ms }
    }
}

async fn abortable_sleep(ms: f64, signal: AbortSignal) {
    tokio::select! {
        _ = tokio::time::sleep(timeout_duration(ms)) => {}
        _ = signal.wait() => {}
    }
}

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.as_object()?.get(key)
}

fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    get(v, key)?.as_str()
}

/// `cleanText(s.slice(0, units), max)`
fn clean_cut(s: &str, units: usize, max_code_points: usize) -> Option<String> {
    clean_text(slice_whole(s, units)?, max_code_points)
}

/// `/^[A-Z]{1,4}#[0-9]{1,4}$/`
fn is_connect_code(s: &str) -> bool {
    let Some((tag, number)) = s.split_once('#') else {
        return false;
    };
    (1..=4).contains(&tag.len())
        && tag.bytes().all(|c| c.is_ascii_uppercase())
        && (1..=4).contains(&number.len())
        && number.bytes().all(|c| c.is_ascii_digit())
}

/// `/^[BCDFGHJKLMNPQRSTVWXZ]{4}$/`
fn is_room_code(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|c| b"BCDFGHJKLMNPQRSTVWXZ".contains(&c))
}

/// A time string the server may send: at most 40 characters that `Date.parse` reads.
fn time_of(v: Option<&Value>) -> Option<(&str, f64)> {
    let s = v?.as_str()?;
    let at = if ppo_common::js::length(s) <= 40 { date_parse(s) } else { f64::NAN };
    (!at.is_nan()).then_some((s, at))
}

pub fn parse_player(v: &Value) -> Option<SocialPlayer> {
    let uid = uid_of(get(v, "uid"))?;
    let display_name = clean_cut(get_str(v, "displayName")?, 256, MAX_NAME_CODE_POINTS)?;
    let code = get_str(v, "connectCode").filter(|c| is_connect_code(c)).unwrap_or("");
    let country = get_str(v, "country").filter(|c| country_name(c).is_some());
    let main = get_str(v, "main").filter(|m| character_name(m).is_some());
    let main_icon = get(v, "mainIcon").filter(|i| is_icon_id(i)).and_then(Value::as_str);
    let main_icon_label = match (main_icon, get_str(v, "mainIconLabel")) {
        (Some(_), Some(label)) => clean_cut(label, 256, 60),
        _ => None,
    };
    Some(SocialPlayer {
        uid: uid.to_owned(),
        display_name,
        connect_code: code.to_owned(),
        wii: get(v, "wii").and_then(Value::as_bool) == Some(true),
        country: country.map(str::to_owned),
        main: main.map(str::to_owned),
        main_icon: main_icon.map(str::to_owned),
        main_icon_label,
        badges: get(v, "badges").and_then(parse_badges),
    })
}

/// Global chat lines kept in memory: scrolling up reads older ones until this many.
pub const MAX_GLOBAL_LINES: usize = 1000;
/// Lines a page of `GET /v1/social/chat` (or a welcome) has at most.
const GLOBAL_PAGE: usize = 50;

/// A global chat line from the server (`chat {line}`, a welcome's `chat`, a history page).
fn parse_global_line(v: Option<&Value>) -> Option<GlobalChatLine> {
    let v = v?;
    let id = safe_integer(get(v, "id")).filter(|id| *id > 0)?;
    let author = parse_player(v);
    let text = get_str(v, "text").and_then(|t| clean_cut(t, 2000, MAX_TEXT_CODE_POINTS));
    let at = time_of(get(v, "at"));
    Some(GlobalChatLine { key: format!("g{id}"), id, author: author?, text: text?, at: at?.1, pending: None })
}

fn parse_global_lines(v: Option<&Value>) -> Vec<GlobalChatLine> {
    let Some(list) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut lines: Vec<GlobalChatLine> = Vec::new();
    for item in list.iter().take(GLOBAL_PAGE * 2) {
        if let Some(line) = parse_global_line(Some(item)) {
            if !lines.iter().any(|l| l.id == line.id) {
                lines.push(line);
            }
        }
    }
    lines
}

/// Longest notification, in code points (the server's limit).
const MAX_NOTICE_CODE_POINTS: usize = 1000;
/// Notifications kept.
const MAX_NOTICES: usize = 20;

/// A notification to every launcher (`notice {notice}`, a welcome's `notices`), and whether it plays the invite sound.
fn parse_notice(v: &Value) -> Option<(Notice, bool)> {
    let id = safe_integer(get(v, "id")).filter(|id| *id > 0)?;
    let text: String =
        get_str(v, "text")?.chars().filter(|c| *c == '\n' || !c.is_control()).take(MAX_NOTICE_CODE_POINTS).collect();
    let text = text.trim();
    let at = time_of(get(v, "at"))?.1;
    let sound = get(v, "sound") == Some(&Value::Bool(true));
    (!text.is_empty()).then(|| (Notice { id, text: text.to_owned(), at }, sound))
}

fn parse_friend(v: Option<&Value>) -> Option<Friend> {
    let v = v?;
    let player = parse_player(v).filter(|p| !p.connect_code.is_empty())?;
    let since = time_of(get(v, "since")).map(|(s, _)| s).unwrap_or("");
    Some(Friend { player, since: since.to_owned() })
}

fn parse_friend_list(v: Option<&Value>) -> Vec<Friend> {
    let Some(list) = v.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out: Vec<Friend> = Vec::new();
    for item in list.iter().take(MAX_FRIEND_LIST) {
        if let Some(f) = parse_friend(Some(item)) {
            if !out.iter().any(|had| had.player.uid == f.player.uid) {
                out.push(f);
            }
        }
    }
    out
}

/// `GET /v1/friends` (and the answers of the friend requests), checked.
pub fn parse_friends(v: &Value) -> Option<FriendsState> {
    get(v, "friends")?.as_array()?;
    Some(FriendsState {
        loaded: true,
        friends: parse_friend_list(get(v, "friends")),
        incoming: parse_friend_list(get(v, "incoming")),
        outgoing: parse_friend_list(get(v, "outgoing")),
    })
}

fn parse_uid_list(v: Option<&Value>) -> Option<Vec<String>> {
    Some(unique_uids(v?.as_array()?.iter().filter_map(Value::as_str)))
}

fn parse_peer(v: Option<&Value>) -> Option<Peer> {
    let v = v?;
    let player = parse_player(v);
    let id_key = from_hex_value(get(v, "idKey"), Some(32));
    let kx = from_hex_value(get(v, "kx"), Some(32));
    let kx_sig = from_hex_value(get(v, "kxSig"), Some(64));
    Some(Peer { player: player?, id_key: id_key?, kx: kx?, kx_sig: kx_sig?, verified: None, key: None })
}

const ROOM_MODES: [&str; 3] = ["1v1", "ffa", "teams"];
const ROOM_STATUSES: [&str; 4] = ["waiting", "starting", "in-game", "searching"];

/// `Number.isInteger(n) && n >= 0 && n <= max`
fn count(v: Option<&Value>, max: f64) -> Option<u32> {
    integer(v).filter(|n| *n >= 0.0 && *n <= max).map(|n| n as u32)
}

/// What a parser of a value that may be `null` found: `Some(None)` is `null` (none),
/// `None` its `undefined` (not one).
type Nullable<T> = Option<Option<T>>;

fn parse_room(v: Option<&Value>) -> Nullable<SocialRoom> {
    let v = v?;
    if v.is_null() {
        return Some(None);
    }
    Some(Some(SocialRoom {
        code: get_str(v, "code").filter(|c| is_room_code(c))?.to_owned(),
        players: count(get(v, "players"), 4.0)? as u8,
        open_slots: count(get(v, "openSlots"), 4.0)? as u8,
        mode: get_str(v, "mode").filter(|m| ROOM_MODES.contains(m))?.to_owned(),
        status: get_str(v, "status").filter(|s| ROOM_STATUSES.contains(s))?.to_owned(),
        joinable: get(v, "joinable")?.as_bool()?,
        twos: (get(v, "twos") == Some(&Value::Bool(true))).then_some(true),
    }))
}

/// Longest game name shown (the server's `MAX_BUILD_NAME`).
const MAX_GAME_NAME_CODE_POINTS: usize = 64;

/// An Other Games room (`modsRoom`, `mods-room`, a `mods` invite); `Some(None)`: none; `None`: not one.
pub fn parse_mods_room(v: Option<&Value>) -> Nullable<SocialModsRoom> {
    let v = v?;
    if v.is_null() {
        return Some(None);
    }
    let code = get_str(v, "code").filter(|c| is_room_code(c))?;
    let game = get_str(v, "game")?;
    let players = count(get(v, "players"), 4.0)? as u8;
    let open = count(get(v, "open"), 4.0)? as u8;
    let joinable = get(v, "joinable")?.as_bool()?;
    let game = clean_cut(game, 1024, MAX_GAME_NAME_CODE_POINTS)?;
    Some(Some(SocialModsRoom { code: code.to_owned(), game, players, open, joinable }))
}

const INVITE_KINDS: [(&str, InviteKind); 3] = [("room", InviteKind::Room), ("mods", InviteKind::Mods), ("direct", InviteKind::Direct)];

const QUEUE_MODES: [&str; 4] = ["unranked", "ranked", "twos", "direct"];

/// The player's own search or match (`queue`); `Some(None)`: neither; `None`: not one.
pub fn parse_queue(v: Option<&Value>) -> Nullable<QueueState> {
    let v = v?;
    if v.is_null() {
        return Some(None);
    }
    let mode = get_str(v, "mode").filter(|m| QUEUE_MODES.contains(m))?.to_owned();
    match get_str(v, "state")? {
        "searching" => {
            let (since, _) = time_of(get(v, "since"))?;
            // `v.partner == null`: none.
            let partner = get(v, "partner").filter(|p| !p.is_null()).and_then(parse_player);
            Some(Some(QueueState::Searching { mode, since: since.to_owned(), partner }))
        }
        "playing" => {
            let opponents = get(v, "opponents")?.as_array()?;
            let game = count(get(v, "game"), 999.0).filter(|g| *g >= 1)?;
            let wins = get(v, "wins")?.as_array().filter(|w| w.len() == 2)?;
            let wins = [count(wins.first(), 99.0)?, count(wins.get(1), 99.0)?];
            let opponents = opponents.iter().take(3).filter_map(parse_player).collect();
            let live_id = get_str(v, "liveId")
                .filter(|id| id.len() == 12 && id.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
                .map(str::to_owned);
            Some(Some(QueueState::Playing { mode, opponents, game, wins, live_id }))
        }
        _ => None,
    }
}

/// What a request with the session came to; a refusal keeps the server's error code too.
enum Answer {
    Ok(Value),
    Refused { message: Value, code: Option<String> },
}

impl Answer {
    /// `res.json` of an answer that is ok.
    fn json(&self) -> Option<&Value> {
        match self {
            Answer::Ok(json) => Some(json),
            Answer::Refused { .. } => None,
        }
    }

    fn refusal(self) -> Option<Value> {
        match self {
            Answer::Ok(_) => None,
            Answer::Refused { message, .. } => Some(message),
        }
    }
}

type StateListener = Arc<dyn Fn(&SocialState) + Send + Sync>;
type EventListener = Arc<dyn Fn(&SocialEvent) + Send + Sync>;

#[derive(Default)]
struct FeedEmit {
    /// The timer that will send, by its number.
    timer: Option<u64>,
    at: f64,
}

struct Inner {
    /// Never changed in place once a listener or a caller of `get_state` has it (JavaScript made a new object per
    /// update).
    state: Arc<SocialState>,
    uid: Option<String>,
    seed: Option<[u8; 32]>,
    kx_secret: Option<[u8; 32]>,
    peers: IndexMap<String, Peer>,
    /// Each online player's place in this launcher's list: a random number drawn when they come
    /// online, so names like "_a" or "1x" can't sort to the top. Kept across reconnects while the
    /// player stays online, so the list doesn't reshuffle under the viewer; a player who leaves and
    /// comes back gets a new place.
    list_order: HashMap<String, f64>,
    /// Next sequence number per conversation, for this stream's session key.
    send_seq: HashMap<String, u64>,
    /// Highest sequence number accepted per `<uid>:<their kx hex>`.
    recv_seq: HashMap<String, u64>,
    run: Option<AbortSignal>,
    stamp: String,
    /// The intervals of this connection stop when this number moves on.
    timers: u64,
    emit_queued: bool,
    /// The player as the others see them (the welcome's `self`): their own global chat lines' author.
    self_player: Option<SocialPlayer>,
    pending_seq: u64,
    /// The ignore list as the account has it, once read this connection (docs/design/friends.md):
    /// until then (or without the server) the game's file is the list, and its changes wait.
    account_ignores: Option<Vec<String>>,
    /// Ignore list work, one at a time: the end of the work queued last.
    ignore_ops: Option<tokio::sync::oneshot::Receiver<()>>,
    /// The feeds the renderer wants (feeds.rs): the room list while logged in, the live games while Spectate shows.
    feed_want: [Value; 2],
    /// Each feed's list as the server sent it this connection.
    feed_copies: [Option<Obj>; 2],
    /// Each feed's list as the renderer has it (the last one sent to it), which the next send's changes go from.
    feed_sent: [Option<Obj>; 2],
    /// Each feed's next send to the renderer (FEED_EMIT_MS apart).
    feed_emits: [Option<FeedEmit>; 2],
    /// The timer that will ask for the feeds, by its number.
    feed_ask: Option<u64>,
    next_timer: u64,
}

#[derive(Default)]
struct Listeners {
    next: u64,
    state: Vec<(u64, StateListener)>,
    event: Vec<(u64, EventListener)>,
}

/// Something the listeners are to be told.
enum Told {
    State(Arc<SocialState>),
    Event(SocialEvent),
}

/// What the listeners are still to be told, in order.
#[derive(Default)]
struct Outbox {
    queue: VecDeque<Told>,
    /// Someone is telling the listeners: they tell these too.
    telling: bool,
}

struct Shared {
    deps: SocialClientDeps,
    /// None: Node's global fetch.
    http: Option<Arc<Fetch>>,
    inner: Mutex<Inner>,
    listeners: Mutex<Listeners>,
    outbox: Mutex<Outbox>,
}

/// Tells the listeners what is in the outbox, with no lock held while a listener runs.
fn tell(shared: &Shared) {
    struct Telling<'a>(&'a Shared);
    impl Drop for Telling<'_> {
        fn drop(&mut self) {
            self.0.outbox.lock().unwrap_or_else(|e| e.into_inner()).telling = false;
        }
    }
    {
        let mut outbox = shared.outbox.lock().unwrap();
        if outbox.telling {
            return;
        }
        outbox.telling = true;
    }
    let telling = Telling(shared);
    loop {
        let next = {
            let mut outbox = shared.outbox.lock().unwrap();
            let Some(next) = outbox.queue.pop_front() else {
                // Under the same lock as the look at the queue: what another thread put in between the two was left
                // there until the next change.
                outbox.telling = false;
                std::mem::forget(telling);
                return;
            };
            next
        };
        match next {
            Told::State(state) => {
                let listeners: Vec<StateListener> = shared.listeners.lock().unwrap().state.iter().map(|(_, f)| f.clone()).collect();
                for listener in listeners {
                    listener(&state);
                }
            }
            Told::Event(event) => {
                let listeners: Vec<EventListener> = shared.listeners.lock().unwrap().event.iter().map(|(_, f)| f.clone()).collect();
                for listener in listeners {
                    listener(&event);
                }
            }
        }
    }
}

/// The client's lock, held.
struct Held<'a>(Option<MutexGuard<'a, Inner>>);

impl std::ops::Deref for Held<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        self.0.as_ref().expect("held until the section ends")
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        self.0.as_mut().expect("held until the section ends")
    }
}

/// A stretch of work that runs without waiting: the client's state, locked. Dropping it tells the
/// state's listeners if the state was updated.
struct Section<'a> {
    inner: Held<'a>,
    shared: &'a Arc<Shared>,
}

impl<'a> Section<'a> {
    fn of(shared: &'a Arc<Shared>) -> Self {
        Section { inner: Held(Some(shared.inner.lock().unwrap())), shared }
    }
}

impl std::ops::Deref for Section<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.inner
    }
}

impl std::ops::DerefMut for Section<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.inner
    }
}

impl Drop for Section<'_> {
    fn drop(&mut self) {
        if self.inner.emit_queued {
            self.inner.emit_queued = false;
            // Queued with the client's lock still held: in the order the states were made.
            self.shared.outbox.lock().unwrap().queue.push_back(Told::State(self.inner.state.clone()));
        }
        drop(self.inner.0.take());
        tell(self.shared);
    }
}

fn feed_index(feed: Feed) -> usize {
    match feed {
        Feed::Rooms => 0,
        Feed::Live => 1,
    }
}

#[derive(Clone)]
pub struct SocialClient {
    shared: Arc<Shared>,
}

impl SocialClient {
    pub fn new(mut deps: SocialClientDeps) -> Self {
        let http = deps.http.take();
        let inner = Inner {
            state: Arc::new(SocialState::empty()),
            uid: None,
            seed: None,
            kx_secret: None,
            peers: IndexMap::new(),
            list_order: HashMap::new(),
            send_seq: HashMap::new(),
            recv_seq: HashMap::new(),
            run: None,
            stamp: String::new(),
            timers: 0,
            emit_queued: false,
            self_player: None,
            pending_seq: 0,
            account_ignores: None,
            ignore_ops: None,
            feed_want: [Value::Bool(true), Value::Bool(false)],
            feed_copies: [None, None],
            feed_sent: [None, None],
            feed_emits: [None, None],
            feed_ask: None,
            next_timer: 0,
        };
        let (listeners, outbox) = Default::default();
        Self { shared: Arc::new(Shared { deps, http, inner: Mutex::new(inner), listeners, outbox }) }
    }

    fn section(&self) -> Section<'_> {
        Section::of(&self.shared)
    }

    fn deps(&self) -> &SocialClientDeps {
        &self.shared.deps
    }

    /// `this.fetch`: the deps' fetch, or Node's global one.
    fn fetch(&self) -> &Fetch {
        self.shared.http.as_deref().unwrap_or_else(|| ppo_common::node_fetch::global())
    }

    fn random(&self) -> f64 {
        self.deps().random.as_ref().map(|f| f()).unwrap_or_else(crate::js::math_random)
    }

    /// The state as it is now; an update makes a new one.
    pub fn get_state(&self) -> Arc<SocialState> {
        self.shared.inner.lock().unwrap().state.clone()
    }

    /// Reads the state where it is.
    pub fn with_state<T>(&self, read: impl FnOnce(&SocialState) -> T) -> T {
        read(&self.get_state())
    }

    /// Returns what takes the listener off again.
    pub fn on_state(&self, f: impl Fn(&SocialState) + Send + Sync + 'static) -> impl FnOnce() {
        let mut listeners = self.shared.listeners.lock().unwrap();
        listeners.next += 1;
        let id = listeners.next;
        listeners.state.push((id, Arc::new(f)));
        let shared = Arc::downgrade(&self.shared);
        move || {
            if let Some(shared) = shared.upgrade() {
                shared.listeners.lock().unwrap().state.retain(|(had, _)| *had != id);
            }
        }
    }

    /// Returns what takes the listener off again.
    pub fn on_event(&self, f: impl Fn(&SocialEvent) + Send + Sync + 'static) -> impl FnOnce() {
        let mut listeners = self.shared.listeners.lock().unwrap();
        listeners.next += 1;
        let id = listeners.next;
        listeners.event.push((id, Arc::new(f)));
        let shared = Arc::downgrade(&self.shared);
        move || {
            if let Some(shared) = shared.upgrade() {
                shared.listeners.lock().unwrap().event.retain(|(had, _)| *had != id);
            }
        }
    }

    // ---------------------------------------------------------------- connection

    /// Connects for this account (the active one); a different uid replaces the connection.
    pub async fn connect(&self, uid: &str) -> IpcResult<()> {
        if !is_uid(uid) {
            return Err(IpcError::new("Not a uid"));
        }
        let run = AbortSignal::new();
        {
            let mut s = self.section();
            if s.uid.as_deref() == Some(uid) && s.run.as_ref().is_some_and(|r| !r.aborted()) {
                return Ok(());
            }
            s.disconnect();
            s.uid = Some(uid.to_owned());
            s.run = Some(run.clone());
        }
        let dir = (self.deps().online_dir)()?;
        match load_identity_seed(&dir) {
            Ok(seed) => self.section().seed = Some(seed),
            Err(err) => {
                LOG.error(format!("chat identity key {err}"));
                let mut s = self.section();
                s.update(|st| {
                    st.status = SocialStatus::Off;
                    st.set_message(Some("Can't read the chat key file.".into()));
                });
                return Ok(());
            }
        }
        if run.aborted() {
            return Ok(());
        }
        let stamp = hidden_stamp(&dir);
        self.section().stamp = stamp;
        let ignored = read_hidden(&dir);
        {
            let mut s = self.section();
            s.update(|st| {
                st.reset();
                st.status = SocialStatus::Connecting;
                st.ignored = ignored;
            });
            s.timers += 1;
            let timers = s.timers;
            self.every(HIDDEN_POLL_MS, timers, |client| {
                tokio::spawn(async move {
                    // Nothing else catches it: it is logged on the unscoped log as an unhandled
                    // rejection.
                    if let Err(err) = client.poll_hidden().await {
                        Scope::new("").error(format!("Unhandled rejection {}", err.js_string()));
                    }
                });
            });
            self.every(5000, timers, |client| client.expire_invites());
        }
        let client = self.clone();
        tokio::spawn(async move { client.run_loop(run).await });
        Ok(())
    }

    /// `setInterval(tick, ms)`, until the connection's timers are cleared.
    fn every(&self, ms: u64, timers: u64, tick: impl Fn(SocialClient) + Send + 'static) {
        let shared = Arc::downgrade(&self.shared);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                let Some(shared) = shared.upgrade() else { return };
                if shared.inner.lock().unwrap().timers != timers {
                    return;
                }
                tick(SocialClient { shared });
            }
        });
    }

    pub fn disconnect(&self) {
        self.section().disconnect();
    }

    async fn run_loop(&self, run: AbortSignal) {
        let mut attempt: usize = 0;
        // After the first stream (or another launcher's), the stream is asked for as a resume: a launcher started or
        // logged in takes the account's stream, one that only lost its own does not take it from another launcher.
        let mut resume = false;
        while !run.aborted() {
            let ended = self.stream_once(&run, &mut attempt, &mut resume).await;
            if run.aborted() {
                return;
            }
            let retry_after = match ended {
                Ok(()) => {
                    LOG.info("social stream ended; reconnecting");
                    None
                }
                Err(err) if err.fatal || err.elsewhere => {
                    LOG.info(format!("social stream stopped: {}", err.message));
                    {
                        let mut s = self.section();
                        s.peers.clear();
                        s.reset_feeds();
                        s.update(|st| {
                            st.status = SocialStatus::Off;
                            st.set_message(Some(err.message.clone().into()));
                            st.online = Vec::new();
                            st.room = None;
                            st.mods_room = None;
                            st.queue = None;
                            st.wii = false;
                            st.set_feeds(None);
                        });
                        s.mark_all_offline();
                        if err.fatal {
                            if let Some(run) = &s.run {
                                run.abort();
                            }
                            return;
                        }
                    }
                    resume = true;
                    attempt = 0;
                    let wait = err.retry_after_ms.unwrap_or(ELSEWHERE_RETRY_MS);
                    match &self.deps().sleep {
                        Some(sleep) => sleep(wait, run.clone()).await,
                        None => abortable_sleep(wait, run.clone()).await,
                    }
                    continue;
                }
                Err(err) => {
                    LOG.info(format!("social stream failed: {}", err.message));
                    err.retry_after_ms
                }
            };
            {
                let mut s = self.section();
                s.peers.clear();
                s.mark_all_offline();
                // What the player's game is doing is unknown until the next `welcome`.
                s.reset_feeds();
                s.update(|st| {
                    st.status = SocialStatus::Reconnecting;
                    st.online = Vec::new();
                    st.queue = None;
                    st.set_feeds(None);
                });
            }
            let wait =
                retry_after.unwrap_or_else(|| BACKOFF_MS[attempt.min(BACKOFF_MS.len() - 1)] * (0.75 + self.random() / 2.0));
            attempt += 1;
            match &self.deps().sleep {
                Some(sleep) => sleep(wait, run.clone()).await,
                None => abortable_sleep(wait, run.clone()).await,
            }
        }
    }

    async fn stream_once(&self, run: &AbortSignal, attempt: &mut usize, resume: &mut bool) -> Result<(), StreamEnd> {
        let Some(uid) = self.section().uid.clone() else {
            return Ok(());
        };
        let Some(token) = (self.deps().get_token)(uid.clone()).await else {
            return Err(StreamEnd::new(true, "Log in to see who's online."));
        };
        let (seed, kx) = {
            let mut s = self.section();
            let Some(seed) = s.seed else { return Ok(()) };
            let secret = random_secret();
            s.kx_secret = Some(secret);
            s.send_seq.clear();
            (seed, kx_public(&secret))
        };
        // The fetch's own abort (`ctl`): the connection's, or nothing for IDLE_TIMEOUT_MS. The idle timer starts
        // before the fetch and starts again after each piece of the body. Either way the fetch, or the read of
        // its body, rejects with the AbortError (dropping the answer ends the connection, as `ctl.abort()` in
        // the `finally` does).
        let ctl = AbortController::new();
        let aborted = |ctl: &AbortController| {
            ctl.abort();
            StreamEnd::new(false, ABORT_MESSAGE)
        };
        let mut idle_at = tokio::time::Instant::now() + Duration::from_millis(IDLE_TIMEOUT_MS);
        let mut headers = vec![
            ("Authorization".to_owned(), format!("Bearer {token}")),
            ("Accept".to_owned(), "text/event-stream".to_owned()),
            ("User-Agent".to_owned(), self.deps().user_agent.clone()),
            ("X-Chat-Key".to_owned(), to_hex(&identity_public(&seed))),
            ("X-Chat-Kx".to_owned(), to_hex(&kx)),
            ("X-Chat-Kx-Sig".to_owned(), to_hex(&sign_kx(&seed, &session_group(&uid), &kx))),
        ];
        if *resume {
            headers.push(("X-Social-Resume".to_owned(), "1".to_owned()));
        }
        let init = RequestInit { headers: HeadersInit::List(headers), signal: Some(ctl.signal()), ..RequestInit::default() };
        let url = format!("{}/v1/social/stream", self.deps().base_url);
        let mut resp = tokio::select! {
            resp = self.fetch().fetch(&url, init) => resp.map_err(|err| StreamEnd::new(false, err.message))?,
            _ = run.wait() => return Err(aborted(&ctl)),
            _ = tokio::time::sleep_until(idle_at) => return Err(aborted(&ctl)),
        };
        let status = resp.status;
        if !resp.ok() {
            // `Number(resp.headers.get("retry-after"))`: Number(null) is 0.
            let retry = resp.header("retry-after").map_or(0.0, crate::js::number);
            let body = tokio::select! {
                body = resp.bytes() => body.ok().map(|b| json_of(&b)).unwrap_or(Value::Null),
                _ = run.wait() => Value::Null,
                _ = tokio::time::sleep_until(idle_at) => Value::Null,
            };
            let message = match get(&body, "error").and_then(|e| get(e, "message")).filter(|m| !m.is_null()) {
                Some(message) => string_of(message),
                None => format!("HTTP {status}"),
            };
            if status == 401 {
                return Err(StreamEnd::new(true, "Log in again to see who's online."));
            }
            if status == 403 || status == 400 {
                return Err(StreamEnd::new(true, message));
            }
            let retry_after_ms = (retry.is_finite() && retry > 0.0).then_some(retry * 1000.0);
            if status == 409 && get(&body, "error").and_then(|e| get_str(e, "code")) == Some("elsewhere") {
                return Err(StreamEnd::elsewhere(retry_after_ms));
            }
            return Err(StreamEnd { fatal: false, elsewhere: false, message, retry_after_ms });
        }
        // A 204 or 205 has no body (`resp.body` is null).
        if !resp.has_body() {
            return Err(StreamEnd::new(false, "No stream"));
        }
        let mut decoder = Utf8Stream::default();
        let mut buf = String::new();
        let mut welcomed = false;
        // The server holds resumes for another launcher that is there: being replaced then is not for good.
        let mut server_resumes = false;
        loop {
            let chunk = tokio::select! {
                chunk = resp.chunk() => chunk.map_err(|err| StreamEnd::new(false, err.message))?,
                _ = run.wait() => return Err(aborted(&ctl)),
                _ = tokio::time::sleep_until(idle_at) => return Err(aborted(&ctl)),
            };
            let Some(chunk) = chunk else {
                return Ok(());
            };
            idle_at = tokio::time::Instant::now() + Duration::from_millis(IDLE_TIMEOUT_MS);
            buf.push_str(&decoder.decode(&chunk).replace("\r\n", "\n").replace('\r', "\n"));
            // Everything this read brought is handled in one go, as one turn of the read loop.
            let mut s = self.section();
            while let Some(end) = buf.find("\n\n") {
                let data = buf[..end]
                    .split('\n')
                    .filter_map(|l| l.strip_prefix("data:"))
                    .map(|l| l.strip_prefix(' ').unwrap_or(l))
                    .collect::<Vec<_>>()
                    .join("\n");
                buf.drain(..end + 2);
                if data.is_empty() {
                    continue;
                }
                let Ok(ev) = serde_json::from_str::<Value>(&data) else {
                    continue;
                };
                if !welcomed {
                    if get_str(&ev, "type") != Some("welcome") {
                        continue;
                    }
                    welcomed = true;
                    *attempt = 0;
                    *resume = true;
                    server_resumes = get(&ev, "resume") == Some(&Value::Bool(true));
                }
                s.handle(&ev).map_err(|end| match end.elsewhere && !server_resumes {
                    true => StreamEnd::new(true, end.message),
                    false => end,
                })?;
            }
            // `buf.length`, in UTF-16 units: never more than its bytes.
            let limit = if welcomed { MAX_EVENT_BYTES } else { MAX_WELCOME_BYTES };
            if buf.len() > limit && ppo_common::js::length(&buf) > limit {
                return Err(StreamEnd::new(false, "Event too large"));
            }
        }
    }

    // ---------------------------------------------------------------- events

    /// Exposed for tests.
    pub fn handle(&self, ev: &Value) -> Result<(), StreamEnd> {
        self.section().handle(ev)
    }

    // ---------------------------------------------------------------- feeds

    /// The live games feed's list (`GET /v1/live?builds=1`'s answer, kept by the server's changes) while it comes on
    /// `uid`'s stream; `None` otherwise. Spectate looks a game up in it instead of fetching the whole list (board card,
    /// 2026-12-15).
    pub fn live_feed_list(&self, uid: &str) -> Option<Value> {
        let s = self.section();
        if s.uid.as_deref() != Some(uid) || !s.state.feeds.is_some_and(|f| f.get(Feed::Live)) {
            return None;
        }
        s.feed_copies[feed_index(Feed::Live)].clone().map(Value::Object)
    }

    /// Which feeds the renderer wants (feeds.rs); a field left out stays. A feed turned on sends its whole list within a
    /// second or two; one turned off is dropped at once (its list is polled again). A feed asked for that is on already
    /// sends the renderer its whole list again (a renderer that has no copy to apply the changes to).
    ///
    /// `want`: `[rooms, live]`, each `None` when left out (`undefined`), else the value the page gave.
    pub fn set_feeds(&self, want: [Option<Value>; 2]) {
        let mut s = self.section();
        let mut changed = false;
        for (feed, on) in Feed::ALL.into_iter().zip(want) {
            let Some(on) = on else { continue };
            let i = feed_index(feed);
            // `on === true && this.feedWant[feed] === true && this.feedCopies[feed]`.
            if on == Value::Bool(true) && s.feed_want[i] == Value::Bool(true) && s.feed_copies[i].is_some() {
                s.feed_sent[i] = None;
                s.emit_feed(feed);
                continue;
            }
            // `on === this.feedWant[feed]` (an object is only ever itself), `!on`: of the page's values.
            if payload::is_tagged(&on) && payload::tag_is_undefined(&on) {
                continue;
            }
            if payload::strict_equals(&on, &s.feed_want[feed_index(feed)]) {
                continue;
            }
            changed = true;
            let off = !payload::truthy(&on);
            s.feed_want[feed_index(feed)] = on;
            if off {
                s.drop_feed(feed);
            }
        }
        if changed && s.state.feeds.is_some() {
            s.ask_feeds(250.0);
        }
    }

    /// What the timer of `ask_feeds` does when it fires.
    async fn send_feeds(&self, timer: u64) {
        let (uid, want) = {
            let mut s = self.section();
            if s.feed_ask != Some(timer) {
                return;
            }
            s.feed_ask = None;
            if s.state.feeds.is_none() {
                return;
            }
            // `{ ...this.feedWant }` as JSON.stringify writes it (a BigInt fails inside the request).
            let want = payload::to_json(&json!({ "rooms": s.feed_want[0], "live": s.feed_want[1] }));
            (s.uid.clone(), want.map(Option::unwrap_or_default))
        };
        let res = self.request_body_as(uid, "POST", "/v1/social/feeds", Some(want)).await;
        if let Answer::Refused { message, .. } = res {
            let mut s = self.section();
            if s.state.feeds.is_some() {
                LOG.info(format!("feeds refused: {}", string_of(&message)));
                s.ask_feeds(FEED_RETRY_MS);
            }
        }
    }

    fn expire_invites(&self) {
        let now = self.now();
        let mut s = self.section();
        let before = s.state.invites.len();
        let invites: Vec<Invite> = s.state.invites.iter().filter(|i| now - i.received_at < INVITE_SHOWN_MS).cloned().collect();
        if invites.len() != before {
            s.update(|st| st.invites = invites);
        }
    }

    fn now(&self) -> f64 {
        now_of(&self.shared)
    }

    // ---------------------------------------------------------------- ignore list

    /*
     * The list lives on the account (docs/design/friends.md); the game reads and writes its own file
     * (`chat-hidden.json`). On connecting, the launcher uploads the file once per account, or sends
     * what the game changed since the last time the two were in step (the per-account copy,
     * `syncedHiddenFile`), and writes the account's list back to the file. While connected, the
     * game's changes go to the account as they are seen.
     */

    /// Queues ignore list work behind the work queued before it. The place in the queue is taken
    /// now; the future does the waiting and the work.
    fn queue_ignore_work<Fut>(&self, work: impl FnOnce() -> Fut + Send + 'static) -> impl Future<Output = IpcResult<()>> + Send
    where
        Fut: Future<Output = IpcResult<()>> + Send,
    {
        let (done, next) = tokio::sync::oneshot::channel();
        let before = self.shared.inner.lock().unwrap().ignore_ops.replace(next);
        async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let result = work().await;
            if let Err(err) = &result {
                LOG.warn(format!("ignore list {err}"));
            }
            let _ = done.send(());
            result
        }
    }

    async fn sync_ignores(&self) -> IpcResult<()> {
        let Some(uid) = self.section().uid.clone() else {
            return Ok(());
        };
        let got = self.call("GET", "/v1/me/ignores", None).await;
        let account = got.json().and_then(|j| parse_uid_list(get(j, "ignored")));
        let Some(account) = account else {
            return Ok(());
        };
        if self.section().uid.as_deref() != Some(&uid) {
            return Ok(());
        }
        let dir = (self.deps().online_dir)()?;
        let file = read_hidden(&dir);
        let list;
        if got.json().and_then(|j| get(j, "imported")) != Some(&Value::Bool(true)) {
            let res = self.call("POST", "/v1/me/ignores/import", Some(json!({ "uids": file }))).await;
            list = res.json().and_then(|j| parse_uid_list(get(j, "ignored"))).unwrap_or(account);
        } else {
            // What the game changed since the two were last in step; with no copy (another computer, or
            // the first look since updating), only what this file adds.
            let synced = read_hidden_file(&dir, &synced_hidden_file(&uid));
            let base = synced.as_ref().unwrap_or(&account);
            let added: Vec<String> = file.iter().filter(|u| !base.contains(u)).cloned().collect();
            let removed: Vec<String> =
                synced.as_ref().map(|s| s.iter().filter(|u| !file.contains(u)).cloned().collect()).unwrap_or_default();
            list = self.send_ignore_changes(added, removed, account).await;
        }
        if self.section().uid.as_deref() != Some(&uid) {
            return Ok(());
        }
        self.adopt_account_ignores(&uid, list).await
    }

    /// Sends ignores added and removed (those that change the account's list) and returns the list after them.
    async fn send_ignore_changes(&self, added: Vec<String>, removed: Vec<String>, account: Vec<String>) -> Vec<String> {
        let changes: Vec<(String, bool)> = added
            .into_iter()
            .filter(|u| !account.contains(u))
            .map(|u| (u, true))
            .chain(removed.into_iter().filter(|u| account.contains(u)).map(|u| (u, false)))
            .collect();
        let mut list = account;
        for (uid, add) in changes.into_iter().take(MAX_IGNORE_CALLS) {
            if self.section().uid.as_deref() == Some(&uid) {
                continue;
            }
            let res = self.call(if add { "PUT" } else { "DELETE" }, &format!("/v1/me/ignores/{uid}"), None).await;
            if let Some(next) = res.json().and_then(|j| parse_uid_list(get(j, "ignored"))) {
                list = next;
            }
        }
        list
    }

    /// The account's list is the list: written to the game's file and to the copy.
    async fn adopt_account_ignores(&self, uid: &str, list: Vec<String>) -> IpcResult<()> {
        let dir = (self.deps().online_dir)()?;
        self.section().account_ignores = Some(list.clone());
        let current = read_hidden(&dir);
        let io = |err: ppo_common::node_error::NodeError| IpcError::new(err.to_string());
        if current.len() != list.len() || current.iter().any(|u| !list.contains(u)) {
            write_hidden(&dir, &list, HIDDEN_FILE).await.map_err(io)?;
        }
        write_hidden(&dir, &list, &synced_hidden_file(uid)).await.map_err(io)?;
        let stamp = hidden_stamp(&dir);
        let mut s = self.section();
        s.stamp = stamp;
        s.apply_ignored(list[list.len().saturating_sub(MAX_HIDDEN)..].to_vec());
        Ok(())
    }

    async fn poll_hidden(&self) -> IpcResult<()> {
        let dir = (self.deps().online_dir)()?;
        let stamp = hidden_stamp(&dir);
        {
            let mut s = self.section();
            if stamp == s.stamp {
                return Ok(());
            }
            s.stamp = stamp;
        }
        let file = read_hidden(&dir);
        let uid = {
            let mut s = self.section();
            s.apply_ignored(file);
            // The game ignored or unignored someone: the account follows.
            match (&s.uid, &s.account_ignores) {
                (Some(uid), Some(_)) => uid.clone(),
                _ => return Ok(()),
            }
        };
        let client = self.clone();
        tokio::spawn(self.queue_ignore_work(move || async move {
            let before = {
                let s = client.section();
                match &s.account_ignores {
                    Some(before) if s.uid.as_deref() == Some(&uid) => before.clone(),
                    _ => return Ok(()),
                }
            };
            let file = read_hidden(&dir);
            let added: Vec<String> = file.iter().filter(|u| !before.contains(u)).cloned().collect();
            let removed: Vec<String> = before.iter().filter(|u| !file.contains(u)).cloned().collect();
            let list = client.send_ignore_changes(added, removed, before).await;
            if client.section().uid.as_deref() == Some(&uid) {
                client.adopt_account_ignores(&uid, list).await?;
                client.spawn_load_friends();
            }
            Ok(())
        }));
        Ok(())
    }

    pub async fn set_ignored(&self, uid: &str, ignored: bool) -> IpcResult<()> {
        let me = self.section().uid.clone();
        if !is_uid(uid) || me.as_deref() == Some(uid) {
            return Ok(());
        }
        let (client, uid) = (self.clone(), uid.to_owned());
        self.queue_ignore_work(move || async move {
            let on_account = {
                let s = client.section();
                me.as_ref().filter(|me| s.account_ignores.is_some() && s.uid.as_ref() == Some(me)).cloned()
            };
            if let Some(me) = on_account {
                let res = client.call(if ignored { "PUT" } else { "DELETE" }, &format!("/v1/me/ignores/{uid}"), None).await;
                if let Some(list) = res.json().and_then(|j| parse_uid_list(get(j, "ignored"))) {
                    client.adopt_account_ignores(&me, list).await?;
                    // Ignoring a friend ends the friendship.
                    client.spawn_load_friends();
                    return Ok(());
                }
            }
            // Offline (or the server didn't answer): the file only; the change goes to the account the
            // next time the two are put in step.
            let dir = (client.deps().online_dir)()?;
            // The game may have changed the file since the last look.
            let mut next: Vec<String> = read_hidden(&dir).into_iter().filter(|u| *u != uid).collect();
            if ignored {
                next.push(uid);
                next.drain(..next.len().saturating_sub(MAX_HIDDEN));
            }
            write_hidden(&dir, &next, HIDDEN_FILE).await.map_err(|err| IpcError::new(err.to_string()))?;
            let stamp = hidden_stamp(&dir);
            let mut s = client.section();
            s.stamp = stamp;
            s.apply_ignored(next);
            Ok(())
        })
        .await
    }

    // ---------------------------------------------------------------- friends

    /// Reads `GET /v1/friends` again.
    pub async fn load_friends(&self) {
        let uid = self.section().uid.clone();
        self.load_friends_as(uid).await
    }

    /// `void this.loadFriends()`: the account is the one of now, the reading goes on by itself.
    fn spawn_load_friends(&self) {
        let uid = self.section().uid.clone();
        spawn_load_friends(&self.shared, uid);
    }

    async fn load_friends_as(&self, uid: Option<String>) {
        let res = self.call_as(uid.clone(), "GET", "/v1/friends", None).await;
        if let Some(friends) = res.json().and_then(parse_friends) {
            let mut s = self.section();
            if s.uid == uid {
                s.apply_friends(friends);
            }
        }
    }

    /// A friends call that answers with the lists.
    async fn friends_call(&self, method: &str, path: &str, popup: Option<&str>) -> SendResult {
        if let Some(popup) = popup {
            self.dismiss_request_popup(popup);
        }
        let res = self.call(method, path, (method == "POST").then(|| json!({}))).await;
        match res {
            Answer::Refused { message, .. } => {
                self.spawn_load_friends();
                SendResult::Refused(message)
            }
            Answer::Ok(json) => {
                if let Some(friends) = parse_friends(&json) {
                    self.section().apply_friends(friends);
                }
                SendResult::Ok
            }
        }
    }

    /// `to`: what was typed, or `None` when the page gave something that is not a string.
    pub async fn send_friend_request(&self, to: Option<&str>) -> FriendRequestResult {
        let typed = to.map(|to| ppo_common::js::slice(ppo_common::js::trim(to), 0, Some(200))).unwrap_or_default();
        if typed.is_empty() {
            return FriendRequestResult::Refused("Type a player's code.".into());
        }
        let json = match self.call("POST", "/v1/friends/requests", Some(json!({ "to": typed }))).await {
            Answer::Refused { message, .. } => return FriendRequestResult::Refused(message),
            Answer::Ok(json) => json,
        };
        let friends = parse_friends(&json);
        let player = parse_friend(get(&json, "player"));
        if let Some(friends) = friends {
            self.section().apply_friends(friends);
        }
        let Some(player) = player else {
            return FriendRequestResult::Refused("Something went wrong.".into());
        };
        let status = if get_str(&json, "status") == Some("friends") { "friends" } else { "sent" };
        FriendRequestResult::Ok { status, player }
    }

    pub async fn accept_friend(&self, uid: &str) -> SendResult {
        if !is_uid(uid) {
            return SendResult::refused("Not a player.");
        }
        self.friends_call("POST", &format!("/v1/friends/requests/{uid}/accept"), Some(uid)).await
    }

    pub async fn decline_friend(&self, uid: &str) -> SendResult {
        if !is_uid(uid) {
            return SendResult::refused("Not a player.");
        }
        self.friends_call("POST", &format!("/v1/friends/requests/{uid}/decline"), Some(uid)).await
    }

    pub async fn cancel_friend_request(&self, uid: &str) -> SendResult {
        if !is_uid(uid) {
            return SendResult::refused("Not a player.");
        }
        self.friends_call("DELETE", &format!("/v1/friends/requests/{uid}"), None).await
    }

    pub async fn remove_friend(&self, uid: &str) -> SendResult {
        if !is_uid(uid) {
            return SendResult::refused("Not a player.");
        }
        self.friends_call("DELETE", &format!("/v1/friends/{uid}"), None).await
    }

    pub fn dismiss_request_popup(&self, uid: &str) {
        let mut s = self.section();
        if s.state.request_popups.iter().any(|p| p.player.uid == uid) {
            s.update(|st| st.request_popups.retain(|p| p.player.uid != uid));
        }
    }

    pub fn mark_read(&self, uid: &str) {
        let mut s = self.section();
        if s.state.conversations.get(uid).is_some_and(|c| c.unread != 0) {
            s.update(|st| st.conversations[uid].unread = 0);
        }
    }

    /// A page of a conversation's history on disk, without the lines the conversation has now.
    /// `before`: `None` for the newest page; `Err(())` when the page gave something that is neither
    /// null nor a string.
    pub async fn history(&self, uid: &str, before: Result<Option<&str>, ()>) -> HistoryPage {
        let me = self.section().uid.clone();
        let (Some(me), Some(history), true, Ok(before)) = (me, &self.deps().history, is_uid(uid), before) else {
            return HistoryPage::empty();
        };
        let (shared, account, them) = (self.shared.clone(), me.clone(), uid.to_owned());
        let exclude = move || {
            // Read once the writes before it are done, so lines that arrived meanwhile are left out too.
            let s = shared.inner.lock().unwrap();
            if s.uid.as_deref() != Some(&account) {
                return HashSet::new();
            }
            s.state.conversations.get(&them).map(|c| c.lines.iter().map(|l| l.id.clone()).collect()).unwrap_or_default()
        };
        history.page(&me, uid, before, exclude, None).await
    }

    /// A player by uid from their public profile (`GET /v1/profiles/<uid>`), as the lists show them.
    async fn look_up_player(&self, uid: &str) -> Option<SocialPlayer> {
        let res = self.call("GET", &format!("/v1/profiles/{uid}"), None).await;
        let p = res.json()?;
        if get_str(p, "uid") != Some(uid) {
            return None;
        }
        let mut v = serde_json::Map::new();
        let mut copy = |to: &str, from: Option<&Value>| {
            if let Some(value) = from {
                v.insert(to.into(), value.clone());
            }
        };
        copy("uid", get(p, "uid"));
        copy("displayName", get(p, "displayName"));
        copy("connectCode", get(p, "connectCode"));
        if get(p, "showCountry") == Some(&Value::Bool(true)) {
            copy("country", get(p, "country"));
        }
        if get(p, "showMain") == Some(&Value::Bool(true)) {
            if let Some(mains) = get(p, "mains").and_then(Value::as_array) {
                copy("main", mains.first());
            }
        }
        copy("mainIcon", get(p, "mainIcon"));
        copy("mainIconLabel", get(p, "mainIconLabel"));
        copy("badges", get(p, "badges"));
        parse_player(&Value::Object(v))
    }

    /// The messages list (the chat bar's pinned button): every conversation on disk, with this
    /// launch's newer lines, the newest first. A player is named as they are known now, else as their
    /// conversation last saw them (`player.json`), else from their profile (a conversation from before
    /// player.json, a few per call; found ones are saved).
    pub async fn conversations(&self) -> Vec<ConversationSummary> {
        let Some(me) = self.section().uid.clone() else {
            return Vec::new();
        };
        let history = self.deps().history.clone();
        let stored = match &history {
            Some(history) => history.conversations(&me, None).await,
            None => Vec::new(),
        };
        let known = {
            let s = self.section();
            if s.uid.as_deref() != Some(&me) {
                return Vec::new();
            }
            s.known_players()
        };
        let mut by_uid: IndexMap<String, ConversationSummary> = IndexMap::new();
        let mut lookups = 0;
        for c in stored {
            let mut player = known.get(&c.uid).cloned().or_else(|| c.player.as_ref().and_then(parse_player));
            if player.as_ref().is_some_and(|p| p.uid != c.uid) {
                player = None;
            }
            if player.is_none() && lookups < MAX_PLAYER_LOOKUPS {
                lookups += 1;
                player = self.look_up_player(&c.uid).await;
                if let (Some(player), Some(history)) = (&player, &history) {
                    if self.section().uid.as_deref() == Some(&me) {
                        history.set_player(&me, &c.uid, &serde_json::to_value(player).expect("a player is JSON"));
                    }
                }
            }
            if let Some(player) = player {
                by_uid.insert(c.uid, ConversationSummary { player, last: c.last });
            }
        }
        {
            let s = self.section();
            for (uid, c) in &s.state.conversations {
                let Some(last) = c.lines.last() else { continue };
                if by_uid.get(uid).is_none_or(|had| last.at > had.last.at) {
                    let player = known.get(uid).cloned().unwrap_or_else(|| c.player.clone());
                    by_uid.insert(uid.clone(), ConversationSummary { player, last: last.clone() });
                }
            }
        }
        let mut list: Vec<ConversationSummary> = by_uid.into_values().collect();
        list.sort_by(|a, b| b.last.at.total_cmp(&a.last.at));
        list.truncate(MAX_CONVERSATIONS);
        list
    }

    /// The ignored players, named (Settings > Social's Ignored Users): the account's list as
    /// `GET /v1/me/ignores` names it, the most recently ignored first; an ignored uid it doesn't name
    /// (a change the account doesn't have yet, an older server) after them, as this launcher knows
    /// the player, or by profile.
    pub async fn ignored_players(&self) -> Vec<SocialPlayer> {
        let Some(me) = self.section().uid.clone() else {
            return Vec::new();
        };
        let res = self.call("GET", "/v1/me/ignores", None).await;
        let (ignored, known) = {
            let s = self.section();
            (s.state.ignored.clone(), s.known_players())
        };
        let mut out: Vec<SocialPlayer> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        if let Some(players) = res.json().and_then(|j| get(j, "players")).and_then(Value::as_array) {
            for item in players.iter().take(MAX_HIDDEN * 2) {
                if let Some(p) = parse_player(item) {
                    if ignored.contains(&p.uid) && seen.insert(p.uid.clone()) {
                        out.push(p);
                    }
                }
            }
        }
        let mut lookups = 0;
        // `state.ignored` is read again here: it may have changed while the request was out.
        let ignored = self.section().state.ignored.clone();
        for uid in ignored.iter().rev() {
            if seen.contains(uid) {
                continue;
            }
            let mut player = known.get(uid).cloned();
            if player.is_none() && lookups < MAX_PLAYER_LOOKUPS {
                lookups += 1;
                player = self.look_up_player(uid).await;
            }
            seen.insert(uid.clone());
            out.push(player.unwrap_or_else(|| SocialPlayer::bare(uid, &uid[..8], "")));
        }
        if self.section().uid.as_deref() == Some(&me) {
            out
        } else {
            Vec::new()
        }
    }

    // ---------------------------------------------------------------- global chat

    /// A line to the global chat (`POST /v1/social/chat`): shown at once as pending, then the server's line in its place.
    /// A line the server refuses goes again; one the name filter flags goes without a word (removed, on the client side
    /// too).
    pub async fn send_global(&self, typed: &str) -> SendResult {
        let (uid, key, text) = {
            let mut s = self.section();
            let Some(me) = s.uid.clone().filter(|_| s.state.status == SocialStatus::Online) else {
                return SendResult::refused("You're not connected.");
            };
            let Some(text) = clean_text(typed, MAX_TEXT_CODE_POINTS) else {
                return SendResult::refused("Nothing to send.");
            };
            s.pending_seq += 1;
            let key = format!("p{}", s.pending_seq);
            let author = s.self_player.clone().unwrap_or_else(|| SocialPlayer::bare(&me, "", ""));
            let at = now_of(s.shared);
            let mut lines = s.global().lines;
            lines.push(GlobalChatLine { key: key.clone(), id: 0, author, text: text.clone(), at, pending: Some(true) });
            s.set_global(|g| g.lines = lines);
            (Some(me), key, text)
        };
        let res = self.request_as(uid, "POST", "/v1/social/chat", Some(json!({ "text": text }))).await;
        let mut s = self.section();
        let mut lines = s.global().lines;
        let line = res.json().and_then(|j| parse_global_line(get(j, "line")));
        match line.filter(|line| !lines.iter().any(|l| l.id == line.id)) {
            None => lines.retain(|l| l.key != key),
            Some(line) => {
                for l in lines.iter_mut().filter(|l| l.key == key) {
                    *l = line.clone();
                }
            }
        }
        s.set_global(|g| g.lines = lines);
        match res {
            Answer::Refused { code, .. } if code.as_deref() == Some("filtered") => SendResult::Ok,
            Answer::Refused { message, .. } => SendResult::Refused(message),
            Answer::Ok(_) => SendResult::Ok,
        }
    }

    /// Reads the page of lines before the oldest one shown (`GET /v1/social/chat?before=`), as the player scrolls up.
    pub async fn load_older_global(&self) {
        let (uid, first) = {
            let mut s = self.section();
            let g = s.global();
            if s.uid.is_none() || s.state.status != SocialStatus::Online || g.loading_older || !g.more {
                return;
            }
            let first = g.lines.iter().find(|l| !l.is_pending()).map(|l| l.id);
            s.set_global(|g| g.loading_older = true);
            (s.uid.clone(), first)
        };
        let before = first.map(|id| format!("&before={id}")).unwrap_or_default();
        let res = self.call_as(uid, "GET", &format!("/v1/social/chat?limit={GLOBAL_PAGE}{before}"), None).await;
        let mut s = self.section();
        let now = s.global();
        let Some(json) = res.json() else {
            s.set_global(|g| g.loading_older = false);
            return;
        };
        let room = MAX_GLOBAL_LINES.saturating_sub(now.lines.len());
        let mut older: Vec<GlobalChatLine> =
            parse_global_lines(get(json, "lines")).into_iter().filter(|l| !now.lines.iter().any(|had| had.id == l.id)).collect();
        let mut lines = if room > 0 { older.split_off(older.len().saturating_sub(room)) } else { Vec::new() };
        lines.extend(now.lines);
        let more = get(json, "more") == Some(&Value::Bool(true)) && lines.len() < MAX_GLOBAL_LINES;
        s.update(|st| st.set_global_chat(GlobalChatState { lines, more, loading_older: false }));
    }

    /// An admin removes a line for everyone (`DELETE /v1/admin/chat/<id>`); every launcher gets `chat-delete`.
    /// `id`: `None` when it is not a whole number.
    pub async fn delete_global(&self, id: Option<i64>) -> SendResult {
        let Some(id) = id.filter(|id| *id > 0) else {
            return SendResult::refused("Invalid message.");
        };
        if let Some(message) = self.call("DELETE", &format!("/v1/admin/chat/{id}"), None).await.refusal() {
            return SendResult::Refused(message);
        }
        let mut s = self.section();
        let mut lines = s.global().lines;
        lines.retain(|l| l.id != id);
        s.set_global(|g| g.lines = lines);
        SendResult::Ok
    }

    /// An admin sends a notification to every launcher (`POST /v1/admin/notices`), this one too, or only to the player
    /// `to`'s (a uid; the admin's own: a preview). It comes back on the stream.
    pub async fn send_notice(&self, text: &str, sound: bool, to: Option<&str>) -> SendResult {
        let mut body = json!({ "text": text, "sound": sound });
        if let Some(to) = to {
            body["to"] = json!(to);
        }
        match self.call("POST", "/v1/admin/notices", Some(body)).await.refusal() {
            Some(message) => SendResult::Refused(message),
            None => SendResult::Ok,
        }
    }

    /// Reports a global chat line (`POST /v1/social/chat/<id>/report`): the server stores it with the lines before it in
    /// its chat reports (2026-12-04).
    pub async fn report_global(&self, id: Option<i64>) -> SendResult {
        let Some(id) = id.filter(|id| *id > 0) else {
            return SendResult::refused("Invalid message.");
        };
        match self.call("POST", &format!("/v1/social/chat/{id}/report"), Some(json!({}))).await.refusal() {
            Some(message) => SendResult::Refused(message),
            None => SendResult::Ok,
        }
    }

    /// Reports `uid`'s DMs (`POST /v1/social/dm/report`): the newest MAX_REPORT_MESSAGES of `lines` they sent that kept
    /// their signature, which the server checks against their identity keys (docs/chat-protocol.md §3's `chat-report`).
    /// Lines saved before signatures were kept are left out; the report goes even with none.
    ///
    /// `lines`: as the page gave them (`None`: not a list).
    pub async fn report_dm(&self, uid: &str, lines: Option<&[Value]>) -> SendResult {
        let me = self.section().uid.clone();
        let (true, false, Some(lines)) = (is_uid(uid), me.as_deref() == Some(uid), lines) else {
            return SendResult::refused("Invalid message.");
        };
        let mut messages: Vec<Value> = lines
            .iter()
            .filter_map(|l| {
                // `l && !l.own && l.proof`, of the page's values.
                if !payload::truthy(l) || payload::is_tagged(l) {
                    return None;
                }
                let proof = get(l, "proof").filter(|p| payload::truthy(p) && !get(l, "own").is_some_and(payload::truthy))?;
                let p = parse_proof(get(proof, "seq"), get(proof, "sig"), get(proof, "raw"))?;
                let text = p.raw.as_deref().or_else(|| get_str(l, "text")).unwrap_or("");
                (1..=MAX_SIGNED_TEXT_BYTES)
                    .contains(&text.len())
                    .then(|| json!({ "seq": p.seq.parse::<u64>().expect("a checked number"), "text": text, "sig": p.sig }))
            })
            .collect();
        messages.drain(..messages.len().saturating_sub(MAX_REPORT_MESSAGES));
        match self.call_as(me, "POST", "/v1/social/dm/report", Some(json!({ "from": uid, "messages": messages }))).await.refusal() {
            Some(message) => SendResult::Refused(message),
            None => SendResult::Ok,
        }
    }

    // ---------------------------------------------------------------- sending

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Answer {
        let uid = self.section().uid.clone();
        self.request_as(uid, method, path, body).await
    }

    async fn call_as(&self, uid: Option<String>, method: &str, path: &str, body: Option<Value>) -> Answer {
        self.request_as(uid, method, path, body).await
    }

    /// A request with the session of `uid` (the account when the request was asked for).
    async fn request_as(&self, uid: Option<String>, method: &str, path: &str, body: Option<Value>) -> Answer {
        self.request_body_as(uid, method, path, body.map(Ok)).await
    }

    /// `request_as` with a body that `JSON.stringify` may have thrown for (inside the request's
    /// `try`, after the token: "Can't reach the server.").
    async fn request_body_as(&self, uid: Option<String>, method: &str, path: &str, body: Option<IpcResult<Value>>) -> Answer {
        let token = match uid {
            Some(uid) => (self.deps().get_token)(uid).await,
            None => None,
        };
        let Some(token) = token else {
            return Answer::Refused { message: "Log in again.".into(), code: None };
        };
        let unreachable = || Answer::Refused { message: "Can't reach the server.".into(), code: None };
        let body = match body {
            Some(Ok(body)) => Some(body),
            Some(Err(_)) => return unreachable(),
            None => None,
        };
        let base = &self.deps().base_url;
        let mut headers = vec![("Authorization".to_owned(), format!("Bearer {token}"))];
        if body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        headers.push(("User-Agent".to_owned(), self.deps().user_agent.clone()));
        let init = RequestInit {
            method: Some(method.to_owned()),
            headers: HeadersInit::List(headers),
            body: body.as_ref().map(|body| RequestBody::Text(json_stringify(body))),
            // `AbortSignal.timeout(10_000)`: the answer and its body.
            signal: Some(Signal::timeout(10_000)),
            ..RequestInit::default()
        };
        let Ok(mut resp) = self.fetch().fetch(&format!("{base}{path}"), init).await else {
            return unreachable();
        };
        let status = resp.status;
        let json = resp.bytes().await.ok().map(|b| json_of(&b)).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            let error = get(&json, "error");
            let code = error.and_then(|e| get_str(e, "code")).map(str::to_owned);
            let message = error
                .and_then(|e| get(e, "message"))
                .filter(|m| !m.is_null())
                .cloned()
                .unwrap_or_else(|| format!("Something went wrong (HTTP {status}).").into());
            return Answer::Refused { message, code };
        }
        Answer::Ok(json)
    }

    pub async fn send_message(&self, to: &str, typed: &str) -> SendResult {
        let (me, player, text, sealed) = {
            let mut s = self.section();
            let Some(me) = s.uid.clone().filter(|_| s.state.status == SocialStatus::Online) else {
                return SendResult::refused("You're not connected.");
            };
            if !is_uid(to) || !s.peers.contains_key(to) {
                return SendResult::refused("That player is offline.");
            }
            let Some(text) = clean_text(typed, MAX_TEXT_CODE_POINTS) else {
                return SendResult::refused("Nothing to send.");
            };
            let Some(key) = s.peer_key(to) else {
                return SendResult::refused("Can't message that player.");
            };
            let group = dm_group(&me, to);
            let seq = s.send_seq.get(to).copied().unwrap_or(0) + 1;
            s.send_seq.insert(to.to_owned(), seq);
            let seed = s.seed.expect("connected with the identity key");
            let sig = sign_message(&seed, &group, &me, seq, text.as_bytes());
            let sealed = seal(&key, &random_nonce(), &box_ad(&group, &me, to), &encode_plaintext(seq, &sig, text.as_bytes()));
            (me, s.peers[to].player.clone(), text, sealed)
        };
        let res = self.call_as(Some(me), "POST", "/v1/social/dm", Some(json!({ "to": to, "box": to_hex(&sealed) }))).await;
        if let Some(message) = res.refusal() {
            return SendResult::Refused(message);
        }
        let mut s = self.section();
        let line = ChatLine { id: uuid::Uuid::new_v4().to_string(), own: true, text, at: now_of(s.shared), proof: None };
        s.add_line(&player, line, false);
        SendResult::Ok
    }

    pub async fn invite(&self, to: &str) -> InviteResult {
        let uid = {
            let s = self.section();
            if !is_uid(to) || !s.peers.contains_key(to) {
                return InviteResult::Refused("That player is offline.".into());
            }
            s.uid.clone()
        };
        match self.call_as(uid, "POST", "/v1/social/invite", Some(json!({ "to": to }))).await {
            Answer::Refused { message, .. } => InviteResult::Refused(message),
            Answer::Ok(json) => InviteResult::Ok(match get_str(&json, "kind") {
                Some("room") => InviteKind::Room,
                Some("mods") => InviteKind::Mods,
                _ => InviteKind::Direct,
            }),
        }
    }

    /// Answers an invite (and drops it from the list). `accept`: as the page gave it (`None`: `undefined`).
    pub async fn answer_invite(&self, id: &str, accept: Option<Value>) -> SendResult {
        let (uid, from) = {
            let mut s = self.section();
            let Some(from) = s.state.invites.iter().find(|i| i.id == id).map(|i| i.from.uid.clone()) else {
                return SendResult::refused("That invite has expired.");
            };
            s.update(|st| st.invites.retain(|i| i.id != id));
            (s.uid.clone(), from)
        };
        // `{ from, accept }` as JSON.stringify writes it (a BigInt fails inside the request).
        let body = payload::to_json(&json!({ "from": from, "accept": accept.unwrap_or_else(ppo_ipc::js::undefined) }))
            .map(Option::unwrap_or_default);
        match self.request_body_as(uid, "POST", "/v1/social/invite/answer", Some(body)).await.refusal() {
            Some(message) => SendResult::Refused(message),
            None => SendResult::Ok,
        }
    }

    /// Drops an invite without telling the inviter (the notification's X).
    pub fn dismiss_invite(&self, id: &str) {
        self.section().update(|st| st.invites.retain(|i| i.id != id));
    }
}

fn now_of(shared: &Shared) -> f64 {
    shared.deps.now.as_ref().map(|f| f()).unwrap_or_else(crate::js::date_now)
}

fn spawn_load_friends(shared: &Arc<Shared>, uid: Option<String>) {
    let client = SocialClient { shared: shared.clone() };
    tokio::spawn(async move { client.load_friends_as(uid).await });
}

/// `await resp.json().catch(() => null)`: the body as JSON, or null.
fn json_of(body: &[u8]) -> Value {
    let text = String::from_utf8_lossy(body);
    serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text)).unwrap_or(Value::Null)
}

/// `new TextDecoder().decode(value, { stream: true })`: UTF-8 that may be cut anywhere between two
/// reads; bytes that are not UTF-8 become U+FFFD, a byte order mark at the very start is dropped.
#[derive(Default)]
struct Utf8Stream {
    pending: Vec<u8>,
    started: bool,
}

impl Utf8Stream {
    fn decode(&mut self, chunk: &[u8]) -> String {
        self.pending.extend_from_slice(chunk);
        let mut out = String::new();
        let mut input = self.pending.as_slice();
        loop {
            match std::str::from_utf8(input) {
                Ok(s) => {
                    out.push_str(s);
                    input = &[];
                    break;
                }
                Err(err) => {
                    let (valid, rest) = input.split_at(err.valid_up_to());
                    out.push_str(std::str::from_utf8(valid).expect("checked"));
                    match err.error_len() {
                        Some(n) => {
                            out.push('\u{fffd}');
                            input = &rest[n..];
                        }
                        // The start of a character: the rest comes with the next read.
                        None => {
                            input = rest;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = input.to_vec();
        if !self.started && !out.is_empty() {
            self.started = true;
            if let Some(rest) = out.strip_prefix('\u{feff}') {
                out = rest.to_owned();
            }
        }
        out
    }
}

impl Section<'_> {
    /// `this.update(patch)`: the change, and the listeners told once this stretch is over.
    fn update(&mut self, patch: impl FnOnce(&mut SocialState)) {
        patch(Arc::make_mut(&mut self.inner.state));
        self.inner.emit_queued = true;
    }

    /// The event's listeners are told before this stretch's state, when the stretch is over.
    fn emit(&self, e: SocialEvent) {
        self.shared.outbox.lock().unwrap().queue.push_back(Told::Event(e));
    }

    fn client(&self) -> SocialClient {
        SocialClient { shared: self.shared.clone() }
    }

    fn disconnect(&mut self) {
        if let Some(run) = self.run.take() {
            run.abort();
        }
        self.uid = None;
        self.timers += 1;
        self.peers.clear();
        self.send_seq.clear();
        self.recv_seq.clear();
        self.account_ignores = None;
        self.self_player = None;
        self.reset_feeds();
        self.update(SocialState::reset);
    }

    fn handle(&mut self, ev: &Value) -> Result<(), StreamEnd> {
        match get_str(ev, "type") {
            Some("welcome") => return self.on_welcome(ev),
            Some("online") => {
                if let Some(peer) = parse_peer(get(ev, "member")) {
                    if Some(&peer.player.uid) != self.uid.as_ref() {
                        self.peers.insert(peer.player.uid.clone(), peer);
                        self.sync_online();
                    }
                }
            }
            Some("offline") => {
                if uid_of(get(ev, "uid")).is_some_and(|uid| self.inner.peers.shift_remove(uid).is_some()) {
                    self.sync_online();
                }
            }
            Some("dm") => self.on_dm(ev),
            Some("invite") => self.on_invite(ev),
            Some("invite-answer") => self.on_invite_answer(ev),
            Some("room") => {
                if let Some(room) = parse_room(get(ev, "room")) {
                    self.update(|st| st.room = room);
                }
            }
            Some("mods-room") => {
                if let Some(mods_room) = parse_mods_room(get(ev, "room")) {
                    self.update(|st| st.mods_room = mods_room);
                }
            }
            Some("queue") => {
                if let Some(queue) = parse_queue(get(ev, "queue")) {
                    self.update(|st| st.queue = queue);
                }
            }
            Some("wii") => {
                if let Some(on) = get(ev, "on").and_then(Value::as_bool) {
                    self.update(|st| st.wii = on);
                }
            }
            Some("replaced") => {
                self.emit(SocialEvent::Replaced);
                return Err(StreamEnd::elsewhere(None));
            }
            Some("check") => {
                // Another launcher of the account asked for the stream as a resume: this one is here and keeps it.
                if let Some(id) = safe_integer(get(ev, "id")) {
                    let (client, uid) = (self.client(), self.uid.clone());
                    tokio::spawn(async move {
                        if let Answer::Refused { message, .. } =
                            client.call_as(uid, "POST", "/v1/social/alive", Some(json!({ "id": id }))).await
                        {
                            LOG.info(format!("social check not answered: {}", string_of(&message)));
                        }
                    });
                }
            }
            Some("account") => self.emit(SocialEvent::Account),
            Some("rating") => self.emit(SocialEvent::Rating),
            Some("banned") => {
                let message = get_str(ev, "message").map(str::to_owned);
                self.emit(SocialEvent::Banned { message });
                return Err(StreamEnd::new(true, "This account is banned."));
            }
            Some("search-found") => {
                if let Some(found) = parse_search_found(ev) {
                    self.emit(SocialEvent::SearchFound(found));
                }
            }
            Some("search-ended") => self.emit(SocialEvent::SearchEnded),
            Some("friends") => self.on_friends_event(ev),
            Some("tournament") => {
                let notice = ev.as_object().filter(|o| {
                    o.get("code").is_some_and(Value::is_string) && o.get("change").is_some_and(Value::is_string)
                });
                if let Some(notice) = notice {
                    let mut notice = notice.clone();
                    notice.remove("type");
                    self.emit(SocialEvent::Tournament { notice });
                }
            }
            Some("link") => {
                let platform = get(ev, "platform").and_then(Value::as_str).unwrap_or("").to_owned();
                self.emit(SocialEvent::Link { platform });
            }
            Some("chat") => self.on_global_line(ev),
            Some("rooms") => self.on_feed(Feed::Rooms, ev),
            Some("live") => self.on_feed(Feed::Live, ev),
            Some("notice") => {
                let mut notices = self.state.notices.clone().unwrap_or_default();
                if let Some((notice, sound)) = get(ev, "notice").and_then(parse_notice) {
                    if !notices.iter().any(|n| n.id == notice.id) {
                        notices.push(notice);
                        let extra = notices.len().saturating_sub(MAX_NOTICES);
                        notices.drain(..extra);
                        self.update(|st| st.set_notices(notices));
                        self.emit(SocialEvent::Notice { sound });
                    }
                }
            }
            Some("notice-gone") => {
                if let (Some(id), Some(notices)) = (safe_integer(get(ev, "id")), &self.state.notices) {
                    let left: Vec<Notice> = notices.iter().filter(|n| n.id != id).cloned().collect();
                    self.update(|st| st.set_notices(left));
                }
            }
            Some("chat-delete") => {
                if let Some(id) = safe_integer(get(ev, "id")) {
                    let mut lines = self.global().lines;
                    if lines.iter().any(|l| l.id == id) {
                        lines.retain(|l| l.id != id);
                        self.set_global(|g| g.lines = lines);
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn on_welcome(&mut self, ev: &Value) -> Result<(), StreamEnd> {
        // `ev.you !== this.uid`
        let same = match (get(ev, "you"), &self.uid) {
            (Some(Value::String(you)), Some(uid)) => you == uid,
            (None, None) => true,
            _ => false,
        };
        if !same {
            return Err(StreamEnd::new(false, "Welcome for another account"));
        }
        self.peers.clear();
        for m in get(ev, "online").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]).iter().take(MAX_ONLINE) {
            if let Some(peer) = parse_peer(Some(m)) {
                if Some(&peer.player.uid) != self.uid.as_ref() {
                    self.peers.insert(peer.player.uid.clone(), peer);
                }
            }
        }
        let room = parse_room(get(ev, "room")).flatten();
        // Absent from an older server: none.
        let mods_room = parse_mods_room(get(ev, "modsRoom")).flatten();
        let queue = parse_queue(get(ev, "queue")).flatten();
        let wii = get(ev, "wii").and_then(Value::as_bool) == Some(true);
        self.self_player = get(ev, "self").and_then(parse_player).filter(|p| Some(&p.uid) == self.inner.uid.as_ref());
        // The server's last lines, then the player's own still on their way.
        let mut lines = parse_global_lines(get(ev, "chat"));
        let more = !lines.is_empty();
        if let Some(chat) = &self.state.global_chat {
            lines.extend(chat.lines.iter().filter(|l| l.is_pending()).cloned());
        }
        // The server's current notifications (absent from an older one): one it no longer lists was withdrawn or
        // is over.
        let notices = get(ev, "notices").and_then(Value::as_array).map(|list| {
            let mut all: Vec<Notice> = list.iter().filter_map(parse_notice).map(|(n, _)| n).collect();
            all.drain(..all.len().saturating_sub(MAX_NOTICES));
            all
        });
        let you = self.uid.clone();
        self.update(|st| {
            if let Some(notices) = notices.filter(|n| !n.is_empty() || st.notices.is_some()) {
                st.set_notices(notices);
            }
            st.status = SocialStatus::Online;
            st.set_message(None);
            st.set_you(you);
            st.room = room;
            st.mods_room = mods_room;
            st.queue = queue;
            st.wii = wii;
            st.set_global_chat(GlobalChatState { lines, more, loading_older: false });
        });
        self.sync_online();
        spawn_load_friends(self.shared, self.uid.clone());
        let client = self.client();
        // The place in the queue is taken here, with the client's lock already held.
        let (done, next) = tokio::sync::oneshot::channel();
        let before = self.ignore_ops.replace(next);
        tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            if let Err(err) = client.sync_ignores().await {
                LOG.warn(format!("ignore list {err}"));
            }
            let _ = done.send(());
        });
        // The feeds last as long as the stream: asked for again on each one.
        self.reset_feeds();
        self.update(|st| st.set_feeds(Some(Feeds { rooms: false, live: false })));
        self.ask_feeds(0.0);
        Ok(())
    }

    /// Tells the server the feeds wanted, after `delay_ms` (changes close together go as one).
    fn ask_feeds(&mut self, delay_ms: f64) {
        self.next_timer += 1;
        let timer = self.next_timer;
        self.feed_ask = Some(timer);
        let shared = Arc::downgrade(self.shared);
        tokio::spawn(async move {
            tokio::time::sleep(timeout_duration(delay_ms)).await;
            if let Some(shared) = shared.upgrade() {
                SocialClient { shared }.send_feeds(timer).await;
            }
        });
    }

    fn on_feed(&mut self, feed: Feed, ev: &Value) {
        let i = feed_index(feed);
        let (true, Some(feeds)) = (payload::truthy(&self.feed_want[i]), self.state.feeds) else {
            return;
        };
        let Some(copy) = apply_feed_event(self.feed_copies[i].as_ref(), ev) else {
            return;
        };
        self.feed_copies[i] = Some(copy);
        if !feeds.get(feed) {
            self.update(|st| {
                let mut feeds = feeds;
                feeds.set(feed, true);
                st.set_feeds(Some(feeds));
            });
        }
        self.emit_feed(feed);
    }

    /// Sends the feed's list to the renderer now, or once FEED_EMIT_MS have gone by since the last time: the whole list the
    /// first time, then only what changed since the last send (feeds.rs diff_feed), and nothing when nothing did. The
    /// server's whole list every minute and changes that undo each other within FEED_EMIT_MS send nothing.
    fn emit_feed(&mut self, feed: Feed) {
        let i = feed_index(feed);
        let now = now_of(self.shared);
        let e = self.inner.feed_emits[i].get_or_insert_with(FeedEmit::default);
        if e.timer.is_some() {
            return;
        }
        let wait = e.at + FEED_EMIT_MS - now;
        if wait <= 0.0 {
            self.send_feed(feed);
            return;
        }
        self.next_timer += 1;
        let timer = self.next_timer;
        self.feed_emits[i].as_mut().expect("just made").timer = Some(timer);
        let shared = Arc::downgrade(self.shared);
        tokio::spawn(async move {
            tokio::time::sleep(timeout_duration(wait)).await;
            let Some(shared) = shared.upgrade() else { return };
            let mut s = Section::of(&shared);
            if s.feed_emits[i].as_ref().is_some_and(|e| e.timer == Some(timer)) {
                s.send_feed(feed);
            }
        });
    }

    fn send_feed(&mut self, feed: Feed) {
        let i = feed_index(feed);
        let now = now_of(self.shared);
        if let Some(e) = &mut self.feed_emits[i] {
            e.timer = None;
            e.at = now;
        }
        let Some(copy) = &self.feed_copies[i] else { return };
        let event = match &self.feed_sent[i] {
            None => Some(SocialEvent::FeedFull { feed, full: copy.clone() }),
            Some(sent) => diff_feed(sent, copy).map(|patch| SocialEvent::FeedPatch { feed, patch }),
        };
        self.feed_sent[i] = Some(copy.clone());
        if let Some(event) = event {
            self.emit(event);
        }
    }

    fn drop_feed(&mut self, feed: Feed) {
        let i = feed_index(feed);
        self.feed_copies[i] = None;
        self.feed_sent[i] = None;
        self.feed_emits[i] = None;
        if let Some(mut feeds) = self.state.feeds.filter(|f| f.get(feed)) {
            feeds.set(feed, false);
            self.update(|st| st.set_feeds(Some(feeds)));
        }
    }

    fn reset_feeds(&mut self) {
        self.feed_ask = None;
        self.drop_feed(Feed::Rooms);
        self.drop_feed(Feed::Live);
    }

    fn sync_online(&mut self) {
        let random = self.shared.deps.random.clone();
        let inner = &mut *self.inner;
        inner.list_order.retain(|uid, _| inner.peers.contains_key(uid));
        for uid in inner.peers.keys() {
            if !inner.list_order.contains_key(uid) {
                let place = random.as_ref().map(|f| f()).unwrap_or_else(crate::js::math_random);
                inner.list_order.insert(uid.clone(), place);
            }
        }
        let mut online: Vec<SocialPlayer> = inner.peers.values().map(|p| p.player.clone()).collect();
        online.sort_by(|a, b| inner.list_order[&a.uid].total_cmp(&inner.list_order[&b.uid]));
        let state = Arc::make_mut(&mut inner.state);
        for (uid, c) in state.conversations.iter_mut() {
            let peer = inner.peers.get(uid);
            c.online = peer.is_some();
            if let Some(peer) = peer {
                c.player = peer.player.clone();
            }
        }
        // Invites from players who left can't be answered.
        state.invites.retain(|i| inner.peers.contains_key(&i.from.uid));
        state.online = online;
        inner.emit_queued = true;
    }

    fn mark_all_offline(&mut self) {
        self.update(|st| {
            for c in st.conversations.values_mut() {
                c.online = false;
            }
            st.invites = Vec::new();
        });
    }

    fn peer_key(&mut self, uid: &str) -> Option<[u8; 32]> {
        let inner = &mut *self.inner;
        let peer = inner.peers.get_mut(uid)?;
        let verified = *peer.verified.get_or_insert_with(|| {
            is_valid_identity_key(&peer.id_key) && verify_kx(&peer.id_key, &session_group(&peer.player.uid), &peer.kx, &peer.kx_sig)
        });
        let (true, Some(secret), Some(me)) = (verified, &inner.kx_secret, &inner.uid) else {
            return None;
        };
        if peer.key.is_none() {
            peer.key = pair_key(&dm_group(me, &peer.player.uid), secret, &peer.kx);
        }
        peer.key
    }

    fn on_dm(&mut self, ev: &Value) {
        let Some(me) = self.uid.clone() else { return };
        let Some(from) = uid_of(get(ev, "from")).filter(|from| self.inner.peers.contains_key(*from)) else {
            return;
        };
        let (Some(kx), Some(sealed)) = (from_hex_value(get(ev, "kx"), Some(32)), from_hex_value(get(ev, "box"), None)) else {
            return;
        };
        if sealed.len() > MAX_BOX_BYTES || kx != self.peers[from].kx {
            return;
        }
        let Some(key) = self.peer_key(from) else { return };
        let group = dm_group(&me, from);
        let Some(parsed) = open(&key, &box_ad(&group, from, &me), &sealed).and_then(|plain| parse_plaintext(&plain)) else {
            return;
        };
        let peer = &self.inner.peers[from];
        let seq_key = format!("{from}:{}", to_hex(&peer.kx));
        if parsed.seq <= self.recv_seq.get(&seq_key).copied().unwrap_or(0) {
            return;
        }
        if !verify_message(&peer.id_key, &group, from, parsed.seq, &parsed.text, &parsed.sig) {
            return;
        }
        let player = peer.player.clone();
        self.recv_seq.insert(seq_key, parsed.seq);
        let Some(text) = clean_bytes(&parsed.text, MAX_TEXT_CODE_POINTS) else {
            return;
        };
        let ignored = self.state.ignored.iter().any(|u| u == from);
        let proof = proof_of(parsed.seq, &parsed.sig, &parsed.text, &text);
        let line = ChatLine { id: uuid::Uuid::new_v4().to_string(), own: false, text, at: now_of(self.shared), proof };
        self.add_line(&player, line, !ignored);
        if !ignored {
            self.emit(SocialEvent::Message { uid: from.to_owned() });
        }
    }

    fn add_line(&mut self, player: &SocialPlayer, line: ChatLine, unread: bool) {
        if let (Some(uid), Some(history)) = (&self.inner.uid, &self.shared.deps.history) {
            history.append(uid, &player.uid, &line);
            history.set_player(uid, &player.uid, &serde_json::to_value(player).expect("a player is JSON"));
        }
        let online = self.peers.contains_key(&player.uid);
        self.update(|st| {
            let prev = st.conversations.get(&player.uid);
            let mut lines = prev.map(|c| c.lines.clone()).unwrap_or_default();
            lines.push(line);
            lines.drain(..lines.len().saturating_sub(MAX_LINES));
            let unread = prev.map(|c| c.unread).unwrap_or(0) + unread as u32;
            st.conversations.insert(player.uid.clone(), Conversation { player: player.clone(), lines, unread, online });
        });
    }

    fn on_invite(&mut self, ev: &Value) {
        let Some(peer) = uid_of(get(ev, "from")).and_then(|from| self.inner.peers.get(from)) else {
            return;
        };
        let from = peer.player.clone();
        if self.state.ignored.contains(&from.uid) {
            return;
        }
        let (kind, room, mods_room) = match get_str(ev, "kind") {
            Some("room") => match parse_room(get(ev, "room")).flatten() {
                Some(room) => (InviteKind::Room, Some(room), None),
                None => return,
            },
            Some("mods") => match parse_mods_room(get(ev, "room")).flatten() {
                Some(mods_room) => (InviteKind::Mods, None, Some(mods_room)),
                None => return,
            },
            Some("direct") => {
                if get_str(ev, "connectCode") != Some(&from.connect_code) || from.connect_code.is_empty() {
                    return;
                }
                (InviteKind::Direct, None, None)
            }
            _ => return,
        };
        let invite =
            Invite { id: uuid::Uuid::new_v4().to_string(), from, kind, room, mods_room, received_at: now_of(self.shared) };
        self.update(|st| {
            st.invites.retain(|i| i.from.uid != invite.from.uid);
            st.invites.push(invite.clone());
        });
        self.emit(SocialEvent::Invite { invite });
    }

    fn on_invite_answer(&mut self, ev: &Value) {
        let Some(peer) = uid_of(get(ev, "by")).and_then(|by| self.inner.peers.get(by)) else {
            return;
        };
        let kind = get_str(ev, "kind").and_then(|k| INVITE_KINDS.iter().find(|(name, _)| *name == k));
        let (Some((_, kind)), Some(accept)) = (kind, get(ev, "accept").and_then(Value::as_bool)) else {
            return;
        };
        if get_str(ev, "connectCode") != Some(&peer.player.connect_code) {
            return;
        }
        self.emit(SocialEvent::InviteAnswer { player: peer.player.clone(), kind: *kind, accept });
    }

    fn apply_ignored(&mut self, ignored: Vec<String>) {
        self.update(|st| {
            st.invites.retain(|i| !ignored.contains(&i.from.uid));
            st.request_popups.retain(|p| !ignored.contains(&p.player.uid));
            for uid in &ignored {
                if let Some(c) = st.conversations.get_mut(uid) {
                    c.unread = 0;
                }
            }
            st.ignored = ignored;
        });
    }

    fn apply_friends(&mut self, friends: FriendsState) {
        self.update(|st| {
            st.request_popups.retain(|p| friends.incoming.iter().any(|f| f.player.uid == p.player.uid));
            st.friends = friends;
        });
    }

    fn on_friends_event(&mut self, ev: &Value) {
        let player = parse_friend(get(ev, "player")).filter(|p| Some(&p.player.uid) != self.inner.uid.as_ref());
        match (get_str(ev, "change"), player) {
            (Some("request"), Some(player)) if !self.state.ignored.contains(&player.player.uid) => {
                self.update(|st| {
                    st.request_popups.retain(|p| p.player.uid != player.player.uid);
                    st.request_popups.push(player.clone());
                });
                self.emit(SocialEvent::FriendRequest { player });
            }
            (Some("accepted"), Some(player)) => self.emit(SocialEvent::FriendAccepted { player }),
            _ => {}
        }
        spawn_load_friends(self.shared, self.uid.clone());
    }

    /// The players this launcher knows now: online, in the friends lists, in this launch's chats.
    fn known_players(&self) -> HashMap<String, SocialPlayer> {
        let mut known = HashMap::new();
        let friends = &self.state.friends;
        for p in friends.friends.iter().chain(&friends.incoming).chain(&friends.outgoing) {
            known.insert(p.player.uid.clone(), p.player.clone());
        }
        for c in self.state.conversations.values() {
            known.insert(c.player.uid.clone(), c.player.clone());
        }
        for peer in self.peers.values() {
            known.insert(peer.player.uid.clone(), peer.player.clone());
        }
        known
    }

    fn global(&self) -> GlobalChatState {
        self.state.global_chat.clone().unwrap_or_default()
    }

    fn set_global(&mut self, patch: impl FnOnce(&mut GlobalChatState)) {
        let mut next = self.global();
        patch(&mut next);
        if next.lines.len() > MAX_GLOBAL_LINES {
            // The oldest go; the server still has them.
            next.lines.drain(..next.lines.len() - MAX_GLOBAL_LINES);
            next.more = true;
        }
        self.update(|st| st.set_global_chat(next));
    }

    fn on_global_line(&mut self, ev: &Value) {
        let mut lines = self.global().lines;
        let Some(line) = parse_global_line(get(ev, "line")).filter(|line| !lines.iter().any(|l| l.id == line.id)) else {
            return;
        };
        // The player's own line, back before the answer to their request: it takes the pending one's place.
        let pending = if Some(&line.author.uid) == self.uid.as_ref() {
            lines.iter().position(|l| l.is_pending() && l.text == line.text)
        } else {
            None
        };
        match pending {
            Some(at) => lines[at] = line,
            None => lines.push(line),
        }
        self.set_global(|g| g.lines = lines);
    }
}
