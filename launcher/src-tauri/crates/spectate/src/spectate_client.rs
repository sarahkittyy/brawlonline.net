//! Watching a live game (docs/design/spectating.md §3.3, §6.2; docs/spectate-protocol.md §3).
//!
//! The launcher holds the watch stream (server-sent events from accounts) and writes each game of
//! the stream to `<playback User folder>/Spectate/<stream>/<place>.brep` as its chunks come
//! (LiveGameFile). The playback Dolphin follows those files in `mirror` mode through its comm
//! file: the games so far, whether the stream is over, and what to do at its end. The files are
//! the spectator's cache: seeking back reads them, never the server.
//!
//! Joining starts at the game being played (`?game=<place>`); a dropped stream reconnects from
//! the chunk after the newest one. At the stream's end the playback Dolphin holds the last frame
//! and, with "Close Dolphin after a spectated game ends", counts down and asks to be closed. Auto
//! play takes the place of both: it switches to the newest live game at once, or waits for one; a game the Spectate
//! page's games filter left out is never picked.
//!
//! Spectator chat (spectator_chat.rs) rides on the same watch stream: its events go to the playback Dolphin's chat
//! window, and what the spectator does there comes back in playback's status.
//!
//! The client works as one thread would: every stretch of work that runs without waiting holds the
//! client's lock (a [`Section`]), so no two of them mix; the state's listeners are told once the
//! stretch is over, in the order of the updates, with no lock held. The comm
//! (`ReplayCommunication`) and playback's status (`ReplayPlaybackStatus`) are JSON values, the
//! comm's keys in the order Dolphin has always been given them.

use crate::chain::{detach, remember_runtime, Chain};
use crate::js::{
    array_for, buffer_from_base64, member, member_of, mkdir_recursive, number_value, optional_member, path_join, sort_by, strict_equals, string_of_maybe,
    to_number, to_string_36, truthy, JsError,
};
use crate::live_game_file::LiveGameFile;
use crate::spectator_chat::{error_message, json_of, SpectatorChat};
use crate::types::{live_game_of, Message, SpectateState, SpectateStatus, WatchResult};
use crate::uid::Uid;
use futures::future::BoxFuture;
use indexmap::IndexMap;
use ppo_common::node_fetch::{AbortController, HeadersInit, RequestInit};
use ppo_core::Scope;
use ppo_http::undici::Fetch;
use ppo_ipc::{IpcError, IpcResult};
use ppo_social::js::{date_now, date_parse, integer, string_of};
pub use ppo_social::social_client::{AbortSignal, Sleep};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

const LOG: Scope = Scope::new("");

/// No event (not even the server's 15 s ping) for this long: reconnect.
const IDLE_TIMEOUT_MS: f64 = 45_000.0;
const BACKOFF_MS: [f64; 4] = [1000.0, 2000.0, 5000.0, 10_000.0];
/// How often playback's status is read while watching (spectator chat's lines typed come in it).
const STATUS_POLL_MS: f64 = 250.0;
/// Auto play with no live game: how often the list is asked again.
const WAIT_POLL_MS: f64 = 3000.0;
/// A watch event is at most a chunk's base64 (64 KiB → ~88 KiB) and its JSON.
const MAX_EVENT_BYTES: usize = 256 * 1024;

/// What the client waits for with a clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Timer {
    /// A watch stream that says nothing (IDLE_TIMEOUT_MS).
    Idle,
    /// The next reading of playback's status (STATUS_POLL_MS).
    Status,
    /// Auto play's next look at the list (WAIT_POLL_MS).
    Wait,
}

pub struct SpectateClientDeps {
    pub base_url: String,
    pub user_agent: String,
    pub get_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync>,
    /// `<playback User folder>/Spectate`.
    pub spectate_dir: Arc<dyn Fn() -> IpcResult<String> + Send + Sync>,
    /// Plays (or updates, under the same commandId) a request in the playback Dolphin.
    /// The second: the watched game's build (a mod's, mm's id), played on its card; absent: Project+
    /// (`state.entry?.build`, whatever the server sent for it).
    pub play: Arc<dyn Fn(Value, Option<Value>) -> BoxFuture<'static, IpcResult<()>> + Send + Sync>,
    pub playback_status: Arc<dyn Fn() -> BoxFuture<'static, Option<Value>> + Send + Sync>,
    pub is_playback_open: Arc<dyn Fn() -> bool + Send + Sync>,
    pub close_playback: Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync>,
    /// The launcher setting "Close Dolphin after a spectated game ends".
    pub close_on_end: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Spectator chat in the playback Dolphin's window.
    pub chat: Option<SpectatorChat>,
    /// The client the requests are made with (none: the Node-fetch client,
    /// `ppo_common::node_fetch::global()`, whose connection pool every module's requests share).
    pub http: Option<Arc<Fetch>>,
    pub sleep: Option<Sleep>,
    /// `Date.now()` (none: the clock).
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
    /// `setTimeout` and `setInterval` (none: the clock): done when the time is up.
    #[allow(clippy::type_complexity)]
    pub timer: Option<Arc<dyn Fn(Timer, f64) -> BoxFuture<'static, ()> + Send + Sync>>,
}

/// Why a watch stream is over. `fatal`: for good.
struct StreamEnd {
    fatal: bool,
    message: String,
    /// The loop's part for it (the log line, the state) is done already.
    told: bool,
}

impl StreamEnd {
    fn new(fatal: bool, message: impl Into<String>) -> Self {
        Self { fatal, message: message.into(), told: false }
    }

    /// The fetch's own abort: the watch's, or nothing for IDLE_TIMEOUT_MS.
    fn aborted() -> Self {
        Self::new(false, "This operation was aborted")
    }
}

/// `g.players.some((p) => p.uid === uid)`; `said` is how V8 prints `g.players.some`.
fn plays_in(entry: &Value, uid: &Uid, said: &str) -> Result<bool, JsError> {
    for p in array_for(member(entry, "players")?, "some", said)? {
        if uid.is(member(p, "uid")?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `g.game.state`
fn game_state(entry: &Value) -> Result<Option<&Value>, JsError> {
    member_of(member(entry, "game")?, "state")
}

/// `Date.parse(g.game.startedAt)`
fn game_started(entry: &Value) -> f64 {
    match entry.get("game").and_then(|game| game.get("startedAt")) {
        Some(at) => date_parse(&string_of(at)),
        None => f64::NAN,
    }
}

/// The live game Auto play would watch: not `skip`, none `uid` plays in, not over, of a game in `games` when it
/// has any (the games Spectate's games filter picked; none is every game). The newest game being played; only if none is, the newest waiting for its
/// set's next game (which may be a while: stage striking, or a set that ended).
pub fn pick_auto_play(list: &Value, skip: Option<&str>, uid: impl Into<Uid>, games: &[Value]) -> Result<Option<Value>, JsError> {
    let uid: Uid = uid.into();
    let uid = &uid;
    let mut candidates: Vec<&Value> = Vec::new();
    for g in array_for(member(list, "games")?, "filter", "list.games.filter")? {
        if skip.is_some() && member(g, "id")?.and_then(Value::as_str) == skip {
            continue;
        }
        if skip.is_none() && member(g, "id")?.is_some_and(Value::is_null) {
            continue;
        }
        if game_state(g)?.and_then(Value::as_str) == Some("over") {
            continue;
        }
        if plays_in(g, uid, "g.players.some")? {
            continue;
        }
        if !games.is_empty() {
            let game = live_game_of(g);
            if !games.iter().any(|picked| strict_equals(picked, &game)) {
                continue;
            }
        }
        candidates.push(g);
    }
    let between = |g: &Value| f64::from(u8::from(g.get("game").and_then(|game| game.get("state")).and_then(Value::as_str) == Some("between")));
    sort_by(&mut candidates, |a, b| {
        let by_state = between(a) - between(b);
        if by_state != 0.0 {
            by_state
        } else {
            game_started(b) - game_started(a)
        }
    });
    Ok(candidates.first().map(|g| (*g).clone()))
}

/// The game to start watching from: the one being played, or the next one between games. An ended stream is
/// watched from its first game, like a set's replay (the server keeps it for 10 minutes).
///
/// A number for any entry the server makes; `place + 1` of a place that is not a number is what
/// JavaScript's `+` gives (a text).
pub fn start_place(entry: &Value) -> Result<Option<Value>, JsError> {
    let game = member(entry, "game")?;
    let place = match member_of(game, "place")? {
        None | Some(Value::Null) => Value::from(0),
        Some(place) => place.clone(),
    };
    let state = game.and_then(|game| game.get("state")).and_then(Value::as_str);
    if !truthy(Some(&place)) || state == Some("over") {
        return Ok(None); // from the stream's start
    }
    if state != Some("between") {
        return Ok(Some(place));
    }
    Ok(Some(match &place {
        Value::Number(_) | Value::Bool(_) => number_value(to_number(Some(&place)) + 1.0),
        other => Value::String(format!("{}1", string_of_maybe(Some(other)))),
    }))
}

/// One stream being watched.
pub struct Watch {
    uid: Uid,
    stream: String,
    dir: String,
    run: AbortSignal,
    /// Writes to the files and the comm file, one at a time.
    queue: Chain,
    /// The games' files, by their place in the stream. Only the queue's jobs touch them.
    files: tokio::sync::Mutex<IndexMap<u64, LiveGameFile>>,
    state: Mutex<WatchState>,
}

struct WatchState {
    command_id: String,
    /// The comm file's queue.
    paths: Vec<String>,
    /// Games whose rest won't come (the stream said `bad`, or it ended before them).
    cut: Vec<String>,
    /// The newest chunk received (where a reconnect continues).
    game: Option<Value>,
    chunk: f64,
    over: bool,
    /// Playback asked to be closed, or was closed.
    done: bool,
    /// Why the playback Dolphin could not be opened (the watch then stopped).
    failed: Option<String>,
    /// The first connection's outcome, for watch().
    first: Option<oneshot::Sender<WatchResult>>,
}

impl Watch {
    fn st(&self) -> MutexGuard<'_, WatchState> {
        self.state.lock().unwrap()
    }

    pub fn stream(&self) -> &str {
        &self.stream
    }

    pub fn command_id(&self) -> String {
        self.st().command_id.clone()
    }

    fn cut(&self, path: &str) {
        let mut st = self.st();
        if !st.cut.iter().any(|p| p == path) {
            st.cut.push(path.to_owned());
        }
    }
}

/// A file's key in `files`: a place as the `Map` keeps it (0 and -0 are one key).
fn place_key(place: f64) -> u64 {
    (place + 0.0).to_bits()
}

/// `w.queue = w.queue.then(job).catch((err) => log.warn(...))`
fn enqueue(w: &Arc<Watch>, job: impl std::future::Future<Output = Result<(), JsError>> + Send + 'static) {
    w.queue.then(async move {
        if let Err(err) = job.await {
            LOG.warn(format!("spectate: {}", err.message));
        }
    });
}

type StateListener = Arc<dyn Fn(&SpectateState) + Send + Sync>;

#[derive(Default)]
struct Listeners {
    next: u64,
    state: Vec<(u64, StateListener)>,
}

#[derive(Default)]
struct Outbox {
    queue: VecDeque<Arc<SpectateState>>,
    /// Someone is telling the listeners: they tell these too.
    telling: bool,
}

struct Inner {
    state: Arc<SpectateState>,
    current: Option<Arc<Watch>>,
    /// The status timer, and the newest wait timer: aborted when it is cleared.
    status_timer: Option<AbortSignal>,
    wait_timer: Option<AbortSignal>,
    playback_seen: bool,
    /// The games Spectate's filter picked (none: every game): Auto play waits for one of theirs.
    auto_play_games: Vec<Value>,
}

/// What playback's status says, each time it is read (a Multiview cell's own buttons, multiview.rs).
pub type StatusHook = Arc<dyn Fn(Option<&Value>) + Send + Sync>;
/// A game of the stream `stream` that ended whole, written at `path` (Multiview Replays, multiview.rs).
pub type GameEndedHook = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Default)]
struct Hooks {
    status: Option<StatusHook>,
    game_ended: Option<GameEndedHook>,
}

/// The live games list another part of the launcher keeps for a uid (the social stream's live games feed), when it has one.
pub type LiveList = Arc<dyn Fn(&str) -> Option<Value> + Send + Sync>;

struct Shared {
    deps: SpectateClientDeps,
    http: Option<Arc<Fetch>>,
    /// Where a game to watch is looked up before the list is fetched (set_live_list).
    live_list: Mutex<Option<LiveList>>,
    hooks: Mutex<Hooks>,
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
        if outbox.telling || outbox.queue.is_empty() {
            return;
        }
        outbox.telling = true;
    }
    let _telling = Telling(shared);
    loop {
        let Some(state) = shared.outbox.lock().unwrap().queue.pop_front() else {
            return;
        };
        let listeners: Vec<StateListener> = shared.listeners.lock().unwrap().state.iter().map(|(_, f)| f.clone()).collect();
        for listener in listeners {
            listener(&state);
        }
    }
}

/// A stretch of work that runs without waiting: the client's state, locked. When it is over, what
/// comes next without anything in between follows (watch() going on after its stream's welcome),
/// and the state's listeners are told.
struct Section<'a> {
    inner: Option<MutexGuard<'a, Inner>>,
    shared: &'a Arc<Shared>,
    /// The watches welcomed in this stretch for the first time, where each one's watch() waits, and
    /// the chat's disk held until its playback request is made.
    welcomed: Vec<(Arc<Watch>, oneshot::Sender<WatchResult>, Option<crate::chain::Hold>)>,
}

impl std::ops::Deref for Section<'_> {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        self.inner.as_ref().expect("held until the section ends")
    }
}

impl std::ops::DerefMut for Section<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        self.inner.as_mut().expect("held until the section ends")
    }
}

impl Drop for Section<'_> {
    fn drop(&mut self) {
        for (w, first, disk) in std::mem::take(&mut self.welcomed) {
            // The playback Dolphin starts (or switches) now, while the game's first chunks arrive: it
            // waits for them. The click waits for it too, so a Dolphin that can't open is said there
            // (bug report #19: the tab said Watching while every start failed).
            let this = self.client();
            let watch = w.clone();
            enqueue(&w, async move {
                this.write_comm_holding(&watch, disk).await;
                let failed = watch.st().failed.clone();
                let result = match failed {
                    Some(message) => WatchResult::refused(message),
                    None => {
                        this.section().watch_status();
                        WatchResult::Ok
                    }
                };
                let _ = first.send(result);
                Ok(())
            });
        }
        drop(self.inner.take());
        tell(self.shared);
    }
}

impl Section<'_> {
    fn client(&self) -> SpectateClient {
        SpectateClient { shared: self.shared.clone() }
    }

    fn chat(&self) -> Option<&SpectatorChat> {
        self.shared.deps.chat.as_ref()
    }

    fn is_current(&self, w: &Arc<Watch>) -> bool {
        self.current.as_ref().is_some_and(|current| Arc::ptr_eq(current, w))
    }

    /// `this.update(patch)`: a new state, and the listeners told of it when this stretch is over.
    fn update(&mut self, patch: impl FnOnce(&mut SpectateState)) {
        patch(Arc::make_mut(&mut self.state));
        // Queued with the client's lock held: in the order the states were made.
        self.shared.outbox.lock().unwrap().queue.push_back(self.state.clone());
    }

    /// `this.enqueue(w, () => this.writeComm(w))`
    fn enqueue_write_comm(&self, w: &Arc<Watch>) {
        let this = self.client();
        let watch = w.clone();
        enqueue(w, async move {
            this.write_comm(&watch).await;
            Ok(())
        });
    }

    /// Stops watching (the playback Dolphin stays as it is).
    fn stop(&mut self) {
        self.stop_watching();
        self.clear_wait();
        if let Some(chat) = self.chat() {
            chat.stop();
        }
        self.update(|st| {
            st.status = SpectateStatus::Idle;
            st.stream = None;
            st.entry = Value::Null;
            st.spectators = Value::from(0);
            st.waiting_for_game = false;
        });
    }

    fn stop_watching(&mut self) {
        let Some(w) = self.current.take() else {
            return;
        };
        w.run.abort();
        let first = w.st().first.take();
        if let Some(first) = first {
            let _ = first.send(WatchResult::refused("Stopped."));
        }
        let watch = w.clone();
        enqueue(&w, async move {
            for f in watch.files.lock().await.values_mut() {
                let _ = f.close().await;
            }
            Ok(())
        });
    }

    fn comm(&self, w: &Arc<Watch>, close_on_end: bool) -> Value {
        let ws = w.st();
        let auto_play = self.state.auto_play.clone().filter(|on| truthy(Some(on)));
        let mut comm = Map::new();
        comm.insert("mode".into(), "mirror".into());
        comm.insert("commandId".into(), ws.command_id.clone().into());
        let queue = ws.paths.iter().map(|p| if ws.cut.contains(p) { json!({ "path": p, "cut": true }) } else { json!({ "path": p }) });
        comm.insert("queue".into(), Value::Array(queue.collect()));
        comm.insert("streamOver".into(), ws.over.into());
        // Auto play overrides "Close Dolphin after a spectated game ends" (the user, 2026-10-13).
        comm.insert("closeOnEnd".into(), (close_on_end && auto_play.is_none()).into());
        // At the stream's end Dolphin counts down "Next game in N s." (its X stays, clip mode holds it), then says
        // `next` (2026-11-20: a player who is clipping is not dragged away).
        if let Some(on) = auto_play {
            comm.insert("autoPlay".into(), on);
        }
        if self.state.waiting_for_game {
            comm.insert("banner".into(), "Waiting for the next live game...".into());
        }
        Value::Object(comm)
    }

    /// The loop's part for a stream that failed and is tried again.
    fn stream_failed(&mut self, w: &Arc<Watch>, message: &str) {
        LOG.info(format!("spectate: watch stream failed: {message}"));
        self.reconnecting(w);
    }

    fn reconnecting(&mut self, w: &Arc<Watch>) {
        if self.is_current(w) {
            self.update(|st| st.status = SpectateStatus::Reconnecting);
        }
    }

    /// One watch event.
    fn handle(&mut self, w: &Arc<Watch>, ev: &Value) {
        let live = self.is_current(w);
        // A first welcome: watch() goes on to the playback request without waiting, while the chat's
        // file for this welcome waits for the disk (its ignore list) before it is written. In Node
        // the request comes first whatever the disk does; so it does here (bug: the chat file was
        // at times written to a playback Dolphin not open yet, and once more after it opened).
        let disk = match (ev.get("type").and_then(Value::as_str), self.chat()) {
            (Some("welcome"), Some(chat)) if w.st().first.is_some() => Some(chat.hold_disk()),
            _ => None,
        };
        if live {
            if let Some(chat) = self.chat() {
                chat.on_event(&w.stream, ev);
            }
        }
        match ev.get("type").and_then(Value::as_str) {
            Some("welcome") => {
                let first = w.st().first.take();
                if let Some(first) = first {
                    self.welcomed.push((w.clone(), first, disk));
                }
                if live {
                    let entry = match ev.get("stream") {
                        Some(stream @ (Value::Object(_) | Value::Array(_))) => stream.clone(),
                        _ => self.state.entry.clone(),
                    };
                    let spectators = match optional_member(Some(&entry), "spectators") {
                        Some(spectators) if !spectators.is_null() => spectators.clone(),
                        _ => self.state.spectators.clone(),
                    };
                    self.update(|st| {
                        st.status = SpectateStatus::Watching;
                        st.entry = entry;
                        st.spectators = spectators;
                    });
                }
            }
            Some("spectators") => {
                if live && integer(ev.get("count")).is_some() {
                    let count = ev["count"].clone();
                    self.update(|st| st.spectators = count);
                }
            }
            Some("game") => {
                let Some(place) = integer(ev.get("game")).filter(|place| *place >= 1.0) else {
                    return;
                };
                let Some(uid) = ev.get("uid").and_then(Value::as_str).map(str::to_owned) else {
                    return;
                };
                {
                    let mut ws = w.st();
                    ws.game = Some(number_value(place));
                    ws.chunk = -1.0;
                }
                let file = path_join(&[&w.dir, &format!("{}.brep", string_of(&number_value(place)))]);
                let this = self.client();
                let watch = w.clone();
                enqueue(w, async move {
                    let mut files = watch.files.lock().await;
                    // A game before it that never ended was cut short (its uploader left).
                    for (n, f) in files.iter_mut() {
                        if f64::from_bits(*n) < place && !f.ended() {
                            f.close().await?;
                            watch.cut(f.path());
                        }
                    }
                    let created = LiveGameFile::create(&file, &uid).await?;
                    files.insert(place_key(place), created);
                    let games = files.len();
                    drop(files);
                    let added = {
                        let mut ws = watch.st();
                        if ws.paths.contains(&file) {
                            false
                        } else {
                            if games == 1 && ws.paths.len() == 1 {
                                // The first game isn't the one expected (the list was a second old): start over
                                // with it under a new request.
                                ws.paths = vec![file];
                                ws.command_id = format!("{}-r", ws.command_id);
                            } else {
                                ws.paths.push(file);
                            }
                            true
                        }
                    };
                    if added {
                        this.write_comm(&watch).await;
                    }
                    Ok(())
                });
            }
            Some("chunk") => {
                let (Some(game), Some(i)) = (integer(ev.get("game")), integer(ev.get("i"))) else {
                    return;
                };
                let Some(b) = ev.get("b").and_then(Value::as_str) else {
                    return;
                };
                {
                    let mut ws = w.st();
                    ws.game = Some(number_value(game));
                    ws.chunk = i;
                }
                let bytes = buffer_from_base64(b);
                let watch = w.clone();
                enqueue(w, async move {
                    if let Some(f) = watch.files.lock().await.get_mut(&place_key(game)) {
                        f.append(&bytes).await?;
                    }
                    Ok(())
                });
            }
            Some("end") => {
                let game = ev.get("game").and_then(Value::as_f64);
                let watch = w.clone();
                let shared = self.shared.clone();
                enqueue(w, async move {
                    let Some(game) = game else {
                        return Ok(());
                    };
                    let ended = match watch.files.lock().await.get_mut(&place_key(game)) {
                        Some(f) if !f.ended() => {
                            f.end().await?;
                            Some(f.path().to_owned())
                        }
                        _ => None,
                    };
                    let hook = shared.hooks.lock().unwrap().game_ended.clone();
                    if let (Some(path), Some(hook)) = (ended, hook) {
                        hook(&watch.stream, &path);
                    }
                    Ok(())
                });
            }
            Some("bad") => {
                // The rest of the game won't come: playback plays what there is, then the next game.
                LOG.warn(format!(
                    "spectate: game {} can't be shown further: {}",
                    string_of_maybe(ev.get("game")),
                    string_of_maybe(ev.get("error"))
                ));
                let game = ev.get("game").and_then(Value::as_f64);
                let this = self.client();
                let watch = w.clone();
                enqueue(w, async move {
                    let Some(game) = game else {
                        return Ok(());
                    };
                    let mut files = watch.files.lock().await;
                    let Some(f) = files.get_mut(&place_key(game)).filter(|f| !f.ended()) else {
                        return Ok(());
                    };
                    f.close().await?;
                    watch.cut(f.path());
                    drop(files);
                    this.write_comm(&watch).await;
                    Ok(())
                });
            }
            Some("over") => self.end_stream(w, None),
            _ => {}
        }
    }

    fn end_stream(&mut self, w: &Arc<Watch>, message: Option<String>) {
        w.st().over = true;
        w.run.abort();
        let live = self.is_current(w);
        if live {
            if let Some(chat) = self.chat() {
                chat.end();
            }
        }
        let this = self.client();
        let watch = w.clone();
        enqueue(w, async move {
            {
                let mut files = watch.files.lock().await;
                for f in files.values_mut() {
                    if !f.ended() {
                        f.close().await?;
                        watch.cut(f.path());
                    }
                }
                // A game the set never played won't come either: the next game of a set watched between its games
                // has a path but no file until it starts. Uncut, Dolphin showed "Game found, waiting for data..."
                // for ever on the title screen (bug report #909: a set whose players had left).
                let paths = watch.st().paths.clone();
                for path in paths {
                    if !files.values().any(|f| f.path() == path) {
                        watch.cut(&path);
                    }
                }
            }
            this.write_comm(&watch).await;
            Ok(())
        });
        if live {
            self.update(|st| {
                st.status = SpectateStatus::Over;
                st.message = Message::of(message);
            });
        }
    }

    // ------------------------------------------------------------- playback

    fn watch_status(&mut self) {
        if self.status_timer.is_some() {
            return;
        }
        let cleared = AbortSignal::new();
        self.status_timer = Some(cleared.clone());
        let this = self.client();
        detach(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = cleared.wait() => return,
                    _ = this.timer(Timer::Status, STATUS_POLL_MS) => {}
                }
                detach(this.check_playback());
            }
        });
    }

    fn stop_status(&mut self) {
        if let Some(cleared) = self.status_timer.take() {
            cleared.abort();
        }
    }

    fn clear_wait(&mut self) {
        if let Some(cleared) = self.wait_timer.take() {
            cleared.abort();
        }
    }

    /// `this.waitTimer = setTimeout(...)`: the timer before it, if it was not cleared, still runs out.
    fn set_wait_timer(&mut self, w: &Arc<Watch>) {
        let cleared = AbortSignal::new();
        self.wait_timer = Some(cleared.clone());
        let this = self.client();
        let watch = w.clone();
        detach(async move {
            tokio::select! {
                biased;
                _ = cleared.wait() => return,
                _ = this.timer(Timer::Wait, WAIT_POLL_MS) => {}
            }
            {
                let mut s = this.section();
                if cleared.aborted() {
                    return;
                }
                s.wait_timer = None;
                if !(s.is_current(&watch) && s.state.auto_play_on()) {
                    if s.state.waiting_for_game {
                        s.update(|st| st.waiting_for_game = false);
                    }
                    return;
                }
            }
            this.check_playback().await;
        });
    }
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

#[derive(Clone)]
pub struct SpectateClient {
    shared: Arc<Shared>,
}

impl SpectateClient {
    pub fn new(mut deps: SpectateClientDeps) -> Self {
        remember_runtime();
        let http = deps.http.take();
        let inner = Inner {
            state: Arc::new(SpectateState::idle()),
            current: None,
            status_timer: None,
            wait_timer: None,
            playback_seen: false,
            auto_play_games: Vec::new(),
        };
        let (listeners, outbox) = Default::default();
        Self { shared: Arc::new(Shared { deps, http, live_list: Mutex::new(None), hooks: Mutex::default(), inner: Mutex::new(inner), listeners, outbox }) }
    }

    /// A list of the live games kept up to date elsewhere (the social stream's feed while Spectate shows): a game to
    /// watch is looked up in it first, and the whole list is fetched only when it has not that game (board card,
    /// 2026-12-15: every watch fetched all of `/v1/live`, about 120 KB at 500 online, to find one game).
    pub fn set_live_list(&self, list: LiveList) {
        *self.shared.live_list.lock().unwrap() = Some(list);
    }

    /// Told what playback's status says each time it is read (none: nobody).
    pub fn set_on_status(&self, hook: Option<StatusHook>) {
        self.shared.hooks.lock().unwrap().status = hook;
    }

    /// Told of each game that ended whole (its trailer written), with its stream and file.
    pub fn set_on_game_ended(&self, hook: Option<GameEndedHook>) {
        self.shared.hooks.lock().unwrap().game_ended = hook;
    }

    fn section(&self) -> Section<'_> {
        Section { inner: Some(self.shared.inner.lock().unwrap()), shared: &self.shared, welcomed: Vec::new() }
    }

    fn deps(&self) -> &SpectateClientDeps {
        &self.shared.deps
    }

    /// The fetch the requests are made with: the deps' one, or the shared Node-fetch client.
    fn fetch(&self) -> &Fetch {
        self.shared.http.as_deref().unwrap_or_else(|| ppo_common::node_fetch::global())
    }

    fn timer(&self, kind: Timer, ms: f64) -> BoxFuture<'static, ()> {
        match &self.deps().timer {
            Some(timer) => timer(kind, ms),
            None => Box::pin(tokio::time::sleep(Duration::from_millis(ms as u64))),
        }
    }

    /// The state as it is now; an update makes a new one.
    pub fn get_state(&self) -> Arc<SpectateState> {
        self.shared.inner.lock().unwrap().state.clone()
    }

    /// Returns what takes the listener off again.
    pub fn on_state(&self, handle: impl Fn(&SpectateState) + Send + Sync + 'static) -> impl FnOnce() {
        let mut listeners = self.shared.listeners.lock().unwrap();
        listeners.next += 1;
        let id = listeners.next;
        listeners.state.push((id, Arc::new(handle)));
        let shared = Arc::downgrade(&self.shared);
        move || {
            if let Some(shared) = shared.upgrade() {
                shared.listeners.lock().unwrap().state.retain(|(had, _)| *had != id);
            }
        }
    }

    /// The watch going on (exposed for tests).
    pub fn current(&self) -> Option<Arc<Watch>> {
        self.shared.inner.lock().unwrap().current.clone()
    }

    /// `on`: what the page sent (`None`: `undefined`).
    pub fn set_auto_play(&self, on: Option<Value>) {
        let mut s = self.section();
        s.update(|st| st.auto_play = on);
        if let Some(w) = s.current.clone() {
            // "Close Dolphin…" applies again (or not) from the stream's next comm update.
            s.enqueue_write_comm(&w);
        }
    }

    /// Spectate's games filter, for Auto play (the page sends it as it changes; every game when it opens again).
    /// `[...games]` of what the page sent: a list's items, a text's characters, a Set's or a Map's,
    /// a typed array's; anything else is not iterable, in the words of the launcher's bundle
    /// (app.js `setAutoPlayGames(e){this.autoPlayGames=[...e]`: V8 names the minified variable).
    pub fn set_auto_play_games(&self, games: Option<&Value>) -> Result<(), JsError> {
        let Some(games) = games.and_then(ppo_social::payload::spread) else {
            return Err(IpcError::named("TypeError", "e is not iterable"));
        };
        self.section().auto_play_games = games;
        Ok(())
    }

    pub async fn list(&self, uid: impl Into<Uid>) -> Result<Value, JsError> {
        let uid: Uid = uid.into();
        // builds=1: this launcher plays a mod's stream on that build's card, so the server lists mods' games too.
        self.get(&uid, "/v1/live?builds=1").await
    }

    async fn get(&self, uid: &Uid, p: &str) -> Result<Value, JsError> {
        // accountsManager.sessionToken(uid): the store's `sessions[uid]`, by `String(uid)`.
        let Some(token) = (self.deps().get_token)(uid.key()).await.filter(|t| !t.is_empty()) else {
            return Err(IpcError::new("Log in to see live games."));
        };
        let base = &self.deps().base_url;
        let headers = vec![("Authorization".to_owned(), format!("Bearer {token}")), ("User-Agent".to_owned(), self.deps().user_agent.clone())];
        let init = RequestInit { headers: HeadersInit::List(headers), ..RequestInit::default() };
        // What fetch throws (`TypeError: fetch failed`).
        let mut resp = Box::pin(self.fetch().fetch(&format!("{base}{p}"), init)).await.map_err(|err| IpcError::named(err.name, err.message))?;
        let status = resp.status;
        let body = resp.bytes().await.ok().map(|b| json_of(&b)).unwrap_or(Value::Null);
        if !(200..300).contains(&status) {
            return Err(IpcError::new(string_of(&error_message(&body, status))));
        }
        Ok(body)
    }

    /// Watches `stream`: switches the playback Dolphin to it (opening it if needed).
    pub async fn watch(&self, uid: impl Into<Uid>, stream: &str) -> Result<WatchResult, JsError> {
        self.watch_value(uid, Some(&Value::String(stream.to_owned()))).await
    }

    /// watch() with what the page sent for the stream (`None`: `undefined`). It goes on to its end
    /// whether or not the caller waits for it, as a promise does.
    pub async fn watch_value(&self, uid: impl Into<Uid>, stream: Option<&Value>) -> Result<WatchResult, JsError> {
        self.watch_known(uid, stream, None).await
    }

    /// watch_value() of a game whose list entry is `known` already.
    async fn watch_known(&self, uid: impl Into<Uid>, stream: Option<&Value>, known: Option<Value>) -> Result<WatchResult, JsError> {
        let (this, uid, stream) = (self.clone(), uid.into(), stream.cloned());
        let (tx, rx) = oneshot::channel();
        detach(async move {
            let _ = tx.send(this.watch_now(uid, stream, known).await);
        });
        rx.await.unwrap_or_else(|_| Ok(WatchResult::refused("Stopped.")))
    }

    /// `known`: the game's entry as a list just read has it (auto play's pick), so it is not looked up again.
    async fn watch_now(&self, uid: Uid, stream: Option<Value>, known: Option<Value>) -> Result<WatchResult, JsError> {
        // /^[0-9a-f]{12}$/.test(stream)
        let said = string_of_maybe(stream.as_ref());
        if !(said.len() == 12 && said.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))) {
            return Ok(WatchResult::refused("That isn't a live game."));
        }
        let stream = stream.expect("it has a text");
        let find = |list: &Value| -> Result<Option<Value>, JsError> {
            for g in array_for(member(list, "games")?, "find", "(intermediate value).games.find")? {
                if member(g, "id")?.is_some_and(|id| strict_equals(id, &stream)) {
                    return Ok(Some(g.clone()));
                }
            }
            Ok(None)
        };
        // The entry auto play just picked, else the feed's copy; the list is fetched when neither has the game.
        let kept = known.or_else(|| {
            let live_list = self.shared.live_list.lock().unwrap().clone()?;
            find(&live_list(&uid.key())?).ok().flatten()
        });
        let found = match kept {
            Some(entry) => Ok(Some(entry)),
            None => self.list(&uid).await.and_then(|list| find(&list)),
        };
        let entry = match found {
            Ok(Some(entry)) => entry,
            Ok(None) => return Ok(WatchResult::refused("This game has ended.")),
            Err(err) => return Ok(WatchResult::refused(err.message)),
        };
        if plays_in(&entry, &uid, "entry.players.some")? {
            return Ok(WatchResult::refused("You're playing in this game."));
        }
        let spectate_dir = (self.deps().spectate_dir)();
        let dir = {
            let mut s = self.section();
            s.stop_watching();
            s.clear_wait();
            let spectate_dir = spectate_dir?;
            let Value::String(stream) = &stream else {
                // (A list whose game has a number for its id, asked for by that number.)
                let message = format!("The \"path\" argument must be of type string. Received type number ({said})");
                return Err(IpcError::named("TypeError", message));
            };
            path_join(&[&spectate_dir, stream])
        };
        let stream = said;
        mkdir_recursive(&dir).await?;
        let from = start_place(&entry)?;
        let now = self.deps().now.as_ref().map(|now| now()).unwrap_or_else(date_now);
        let first_place = from.as_ref().map(string_of).unwrap_or_else(|| "1".into());
        let (first, result) = oneshot::channel();
        let w = Arc::new(Watch {
            uid: uid.clone(),
            stream: stream.clone(),
            run: AbortSignal::new(),
            queue: Chain::new(),
            files: Default::default(),
            state: Mutex::new(WatchState {
                command_id: format!("spectate-{stream}-{}", to_string_36(now)),
                paths: vec![path_join(&[&dir, &format!("{first_place}.brep")])],
                cut: Vec::new(),
                game: from,
                chunk: -1.0,
                over: false,
                done: false,
                failed: None,
                first: Some(first),
            }),
            dir,
        });
        {
            let mut s = self.section();
            s.current = Some(w.clone());
            s.playback_seen = false;
            let spectators = match entry.get("spectators") {
                None | Some(Value::Null) => Value::from(0),
                Some(spectators) => spectators.clone(),
            };
            if let Some(chat) = s.chat() {
                chat.start(&uid, &stream, spectators.clone());
            }
            s.update(|st| {
                st.status = SpectateStatus::Connecting;
                st.stream = Some(stream);
                st.entry = entry;
                st.spectators = spectators;
                st.message = Message::Undefined;
                st.waiting_for_game = false;
            });
        }
        detach(self.clone().run_loop(w));
        // The first connection's outcome; of a stream that was welcomed, how the playback Dolphin's
        // start went (see where a Section ends).
        Ok(result.await.unwrap_or_else(|_| WatchResult::refused("Stopped.")))
    }

    /// Stops watching (the playback Dolphin stays as it is).
    pub fn stop(&self) {
        self.section().stop();
    }

    async fn write_comm(&self, w: &Arc<Watch>) {
        self.write_comm_holding(w, None).await
    }

    /// write_comm, with `disk` let go once the request is made (or not made).
    async fn write_comm_holding(&self, w: &Arc<Watch>, disk: Option<crate::chain::Hold>) {
        let open = (self.deps().is_playback_open)();
        let close_on_end = (self.deps().close_on_end)();
        let (comm, build) = {
            let s = self.section();
            if w.st().done || !s.is_current(w) {
                return; // stopped, or another stream is watched: it must not open or switch playback
            }
            if s.playback_seen && !open {
                return; // closed: a comm write would open it again
            }
            (s.comm(w, close_on_end), optional_member(Some(&s.state.entry), "build").cloned())
        };
        let playing = (self.deps().play)(comm, build);
        drop(disk);
        let message = match playing.await {
            Ok(()) => {
                // (The first play opens the playback Dolphin: the chat waited for it.)
                if let Some(chat) = &self.deps().chat {
                    chat.flush().await;
                }
                return;
            }
            Err(err) => err.message,
        };
        // Stop: each later event would only try to open it again.
        LOG.warn(format!("spectate: could not open the playback Dolphin: {message}"));
        let mut s = self.section();
        if s.is_current(w) {
            // Not for a watch another click already replaced: that click says how its own went.
            w.st().failed = Some(message.clone());
            s.stop_watching();
            s.update(|st| {
                st.status = SpectateStatus::Error;
                st.message = Message::Text(message);
            });
        }
    }

    // ------------------------------------------------------------- the watch stream

    async fn run_loop(self, w: Arc<Watch>) {
        let mut attempt = 0usize;
        loop {
            if w.run.aborted() || w.st().over {
                return;
            }
            let ended = self.stream_once(&w, &mut attempt).await;
            {
                let mut s = self.section();
                match ended {
                    Ok(()) => {
                        if w.run.aborted() || w.st().over {
                            return;
                        }
                        LOG.info("spectate: watch stream ended; reconnecting");
                        s.reconnecting(&w);
                    }
                    Err(err) if err.told => {}
                    Err(err) => {
                        if w.run.aborted() {
                            return;
                        }
                        if err.fatal {
                            LOG.info(format!("spectate: {}", err.message));
                            let first = w.st().first.take();
                            if let Some(first) = first {
                                let _ = first.send(WatchResult::refused(err.message.clone()));
                                if s.is_current(&w) {
                                    s.current = None;
                                    s.update(|st| {
                                        st.status = SpectateStatus::Error;
                                        st.message = Message::Text(err.message);
                                    });
                                }
                                return;
                            }
                            // Gone after it was watched: what arrived is all there is.
                            s.end_stream(&w, Some(err.message));
                            return;
                        }
                        s.stream_failed(&w, &err.message);
                    }
                }
            }
            let wait = BACKOFF_MS[attempt.min(BACKOFF_MS.len() - 1)];
            attempt += 1;
            match &self.deps().sleep {
                Some(sleep) => sleep(wait, w.run.clone()).await,
                None => {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(wait as u64)) => {}
                        _ = w.run.wait() => {}
                    }
                }
            }
        }
    }

    async fn stream_once(&self, w: &Arc<Watch>, attempt: &mut usize) -> Result<(), StreamEnd> {
        let Some(token) = (self.deps().get_token)(w.uid.key()).await.filter(|t| !t.is_empty()) else {
            return Err(StreamEnd::new(true, "Log in to watch live games."));
        };
        let query = {
            let ws = w.st();
            match &ws.game {
                None => "?builds=1".to_owned(),
                Some(game) => format!("?game={}&chunk={}&builds=1", string_of(game), string_of(&number_value(ws.chunk + 1.0))),
            }
        };
        // A watch stopped before this point is not heard of here (an abort listener added after the
        // abort is never called): this connection then goes on to its own end.
        let listening = !w.run.aborted();
        let stopped = || {
            let run = w.run.clone();
            async move {
                if listening {
                    run.wait().await
                } else {
                    futures::future::pending::<()>().await
                }
            }
        };
        let base = &self.deps().base_url;
        let mut idle = self.timer(Timer::Idle, IDLE_TIMEOUT_MS);
        // `ctl`: aborted by the watch's stop, the idle timer, and in `finally` (dropping the answer
        // closes its connection as the abort does).
        let ctl = AbortController::new();
        let aborted = |ctl: &AbortController| {
            ctl.abort();
            StreamEnd::aborted()
        };
        let headers = vec![
            ("Authorization".to_owned(), format!("Bearer {token}")),
            ("Accept".to_owned(), "text/event-stream".to_owned()),
            ("User-Agent".to_owned(), self.deps().user_agent.clone()),
        ];
        let init = RequestInit { headers: HeadersInit::List(headers), signal: Some(ctl.signal()), ..RequestInit::default() };
        let url = format!("{base}/v1/live/{}/watch{query}", w.stream);
        let mut resp = tokio::select! {
            biased;
            _ = stopped() => return Err(aborted(&ctl)),
            _ = &mut idle => return Err(aborted(&ctl)),
            resp = Box::pin(self.fetch().fetch(&url, init)) => resp.map_err(|err| StreamEnd::new(false, err.message))?,
        };
        let status = resp.status;
        if !resp.ok() {
            let body = tokio::select! {
                biased;
                _ = stopped() => Value::Null,
                _ = &mut idle => Value::Null,
                body = resp.bytes() => body.ok().map(|b| json_of(&b)).unwrap_or(Value::Null),
            };
            return Err(StreamEnd::new(matches!(status, 401 | 403 | 404), string_of(&error_message(&body, status))));
        }
        // `!resp.body`: a status that has no body (204, 205).
        if !resp.has_body() {
            return Err(StreamEnd::new(false, "No stream"));
        }
        let mut decoder = Utf8Stream::default();
        let mut buf = String::new();
        loop {
            let chunk = tokio::select! {
                biased;
                _ = stopped() => return Err(aborted(&ctl)),
                _ = &mut idle => return Err(aborted(&ctl)),
                chunk = resp.chunk() => chunk.map_err(|err| StreamEnd::new(false, err.message))?,
            };
            let Some(chunk) = chunk else {
                return Ok(());
            };
            idle = self.timer(Timer::Idle, IDLE_TIMEOUT_MS);
            buf.push_str(&decoder.decode(&chunk).replace("\r\n", "\n").replace('\r', "\n"));
            // Everything this read brought is handled in one go, as one turn of the read loop.
            let mut s = self.section();
            if listening && w.run.aborted() {
                return Err(StreamEnd::aborted());
            }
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
                if ev.get("type").and_then(Value::as_str) == Some("welcome") {
                    *attempt = 0;
                }
                s.handle(w, &ev);
                if w.st().over {
                    return Ok(());
                }
            }
            // `buf.length`, in UTF-16 units: never more than its bytes.
            if buf.len() > MAX_EVENT_BYTES && ppo_common::js::length(&buf) > MAX_EVENT_BYTES {
                s.stream_failed(w, "Event too large");
                return Err(StreamEnd { fatal: false, message: "Event too large".into(), told: true });
            }
        }
    }

    /// One watch event (exposed for tests).
    pub fn handle(&self, w: &Arc<Watch>, ev: &Value) {
        self.section().handle(w, ev);
    }

    // ------------------------------------------------------------- playback

    /// `void this.checkPlayback()`
    fn check_playback(&self) -> BoxFuture<'static, ()> {
        let this = self.clone();
        Box::pin(async move {
            let open = (this.deps().is_playback_open)();
            let w = {
                let mut s = this.section();
                let Some(w) = s.current.clone() else {
                    s.stop_status();
                    return;
                };
                if open {
                    s.playback_seen = true;
                } else if s.playback_seen {
                    // The spectator closed the playback Dolphin: nothing more to download.
                    LOG.info("spectate: playback closed; stopped watching");
                    s.stop();
                    return;
                }
                w
            };
            let st = (this.deps().playback_status)().await;
            let hook = this.shared.hooks.lock().unwrap().status.clone();
            if let Some(hook) = hook {
                hook(st.as_ref());
            }
            if let Some(chat) = &this.deps().chat {
                chat.flush().await;
                detach(chat.on_outbox(optional_member(st.as_ref(), "chat")));
            }
            let Some(st) = st.filter(|st| truthy(Some(st))) else {
                return;
            };
            let state = st.get("state").and_then(Value::as_str);
            // (The chat's file is written after this stretch and what it calls, as its promise's turn was.)
            let chat_held = this.deps().chat.as_ref().map(SpectatorChat::hold);
            enum Next {
                Nothing,
                Close,
                AutoPlay,
            }
            let next = {
                let mut s = this.section();
                let (command_id, over) = {
                    let ws = w.st();
                    (ws.command_id.clone(), ws.over)
                };
                if st.get("commandId").and_then(Value::as_str) != Some(&command_id) {
                    return;
                }
                if state == Some("close") {
                    w.st().done = true;
                    s.stop();
                    Next::Close
                } else if over && state == Some("next") && s.state.auto_play_on() && s.wait_timer.is_none() {
                    Next::AutoPlay
                } else if state != Some("next") && s.state.waiting_for_game {
                    // The countdown's X (or a seek back from the end) while waiting for a live game: it stays on this one.
                    s.clear_wait();
                    s.update(|st| st.waiting_for_game = false);
                    s.enqueue_write_comm(&w);
                    Next::Nothing
                } else {
                    Next::Nothing
                }
            };
            match next {
                Next::Nothing => {}
                Next::Close => {
                    let closing = (this.deps().close_playback)();
                    drop(chat_held);
                    closing.await
                }
                Next::AutoPlay => {
                    // Let go first: the next game's watch() waits for its welcome's write, which waits
                    // for the chat file (chat.flush). Held, nothing more was written to any watched
                    // game until the launcher restarted (bug report #829).
                    drop(chat_held);
                    this.auto_play(&w).await
                }
            }
        })
    }

    /// Auto play at the stream's end: the newest live game at once, or wait for one.
    async fn auto_play(&self, w: &Arc<Watch>) {
        let kept = self.shared.live_list.lock().unwrap().clone().and_then(|live_list| live_list(&w.uid.key()));
        let list = match kept {
            Some(list) => Ok(list),
            None => self.list(&w.uid).await,
        };
        let picked = list.and_then(|list| {
            let games = self.shared.inner.lock().unwrap().auto_play_games.clone();
            pick_auto_play(&list, Some(&w.stream), &w.uid, &games)
        });
        let next = match picked {
            Ok(next) => next,
            Err(err) => {
                LOG.warn(format!("spectate: auto play: {}", err.message));
                None
            }
        };
        if let Some(next) = next {
            LOG.info(format!("spectate: auto play: {}", string_of_maybe(next.get("id"))));
            match self.watch_known(&w.uid, next.get("id"), Some(next.clone())).await {
                Ok(r) if r.ok() => return,
                Ok(_) => {}
                // (The failure ends this here, and nobody hears of it.)
                Err(_) => return,
            }
        }
        let mut s = self.section();
        if !s.state.waiting_for_game {
            s.update(|st| st.waiting_for_game = true);
            s.enqueue_write_comm(w);
        }
        s.set_wait_timer(w);
    }
}
