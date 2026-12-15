//! brawlback.ts. Brawlback crossplay's state and its moves (docs/design/brawlback-crossplay.md): the
//! account, the set-up (Brawlback's Dolphin, Project+'s unchanged card, the disc's MD5), and the search
//! on Brawlback's side that runs while the game searches Unranked on ours.
//!
//! The rule both searches follow: the first match found cancels the other. Our own game is the one
//! that searches our matchmaking; the launcher only learns of it (`set_our_search`). So:
//!   - our search starts            -> after it has searched alone for OUR_QUEUE_HEAD_START_MS,
//!                                     connect to Brawlback's server and join its queue
//!   - our search ends or matches   -> leave its queue and disconnect
//!   - Brawlback finds a match      -> close our game (that ends our search), then start
//!                                     Brawlback's Dolphin on the match's ticket
//! The link to Brawlback's server is open only for a search and its match: the player is not
//! listed as online there in between, where its other players could challenge them in vain.
//!
//! How the class is held: one handle (`Brawlback`, an `Arc` inside) whose fields sit behind one lock,
//! taken only between two waits of the original. What the original does synchronously while it holds
//! the floor (its log lines, `onChange`, closing a socket, stopping a match) is collected while the
//! lock is held and done, in the same order, right after it is let go: listeners are never called with
//! the lock held. The original's `void this.x()` runs `x` up to its first wait at once: here that part
//! runs under the caller's lock and the rest is a spawned task. Messages of a link are handed on one
//! after another by a task of their own, started once the link is the manager's (`this.socket = socket`
//! comes before any message in the original).

use crate::auth::{sign_in_with_browser, OpenUrl, SignInError, SignInListener, SignInOptions, SignInResult, WARM_UP_WAIT_MS};
use crate::controls::{controller_is_held_by_our_game, no_tag, our_pad, our_tag, pad_needs_our_game_to_let_go, ControllerTag, ControllerType, CarryOptions};
use crate::install::{
    card_needs_bytes, card_ready, cancelled, disc_md5, dolphin_download_bytes, ensure_card, ensure_game_card, install_dolphin, is_cancelled, latest_release, platform_package, release_settings,
    remove_all, this_platform, validate_ticket, BrawlbackFiles, BrawlbackRelease, CardImage2, EnsureCardOptions, ExecFile, InstallState, InstalledGame, NodeExecFile,
    ReleaseSettings,
};
use crate::jsv::{self, get};
use crate::peer_ping::{run_peer_ping, PeerPingRequest, PeerPingResult};
use crate::protocol::{
    disc_in_game_hash, game_hashes, launch_ticket, num, parse_server_event, queue_join_request, BrawlbackUser, CodesHashing, GameCard, LaunchTicket, LaunchTicketInput, LobbySummary, MatchFound,
    MatchProbe, ServerEvent, SessionProposal, TicketPaths, TicketVideo, BRAWLBACK_PPLUS_CARD, BRAWLBACK_PPLUS_GAME,
};
use crate::r#match::{carry_over_settings, pplus_match_game, run_match, CarrySettings, MatchEnd, MatchGame, MatchRun, RunMatch};
use crate::server_api::{BrawlbackServerApi, BrawlbackSession, HttpFetch, NodeHttp, ServerApiError, BRAWLBACK_SERVER};
use crate::types::*;
use crate::ws_client::{open_web_socket, WsConnection, WsHandlers};
use crate::BoxFuture;
use futures::future::{FutureExt, Shared};
use ppo_common::abort::{AbortController, AbortSignal};
use ppo_common::js;
use ppo_common::node_path::join;
use ppo_dolphin_install::error::InstallError;
use ppo_dolphin_install::fetch::{Fetch, NodeFetch};
use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use serde_json::{json, Map, Value};
use std::sync::{Arc, Mutex, MutexGuard};
use tokio::sync::{mpsc, oneshot};

/// Our own Unranked 1v1 search, as the launcher sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OurSearch {
    Idle,
    Searching,
    Playing,
}

/// `ourSearchOf(state, gameOpen)`: our own search as far as Brawlback's queue follows it, Unranked 1v1
/// only. `queue` is the social link's (`SocialState["queue"]`).
pub fn our_search_of(queue: Option<&ppo_social::types::QueueState>, game_open: bool) -> OurSearch {
    use ppo_social::types::QueueState;
    let Some(queue) = queue.filter(|_| game_open) else { return OurSearch::Idle };
    match queue {
        QueueState::Searching { mode, .. } if mode == "unranked" => OurSearch::Searching,
        QueueState::Playing { mode, .. } if mode == "unranked" => OurSearch::Playing,
        _ => OurSearch::Idle,
    }
}

/// Brawlback's own default for the highest ping a match may have.
pub const MAX_MATCH_PING_MS: f64 = BRAWLBACK_DEFAULT_MAX_PING_MS as f64;
const RECONNECT_MS: [f64; 4] = [1000.0, 2000.0, 5000.0, 10_000.0];
/// How long a look at Brawlback's latest release counts: a search or a room join later than this
/// looks again first: nobody queues Brawlback on an older version than its latest (2026-12-01).
pub const LATEST_FRESH_MS: f64 = 60.0 * 1000.0;
/// How long until a look that failed is tried again while a search waits for it.
pub const LATEST_RETRY_MS: f64 = 15.0 * 1000.0;
/// How long our own Unranked search runs alone before Brawlback's queue is joined too, so that our
/// players first have a chance to meet each other (2026-12-02).
pub const OUR_QUEUE_HEAD_START_MS: f64 = 10.0 * 1000.0;
/// How often the room list is asked for while a page shows it.
const ROOMS_EVERY_MS: f64 = 5000.0;
/// How long the server has to answer a join.
const JOIN_TIMEOUT_MS: u64 = 10_000;

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;
/// Ini sections in their order, each its keys in order (`Record<string, Record<string, string>>`).
pub type IniSections = Vec<(String, Vec<(String, String)>)>;
pub type LoadSession = Arc<dyn Fn() -> BoxFuture<'static, Result<Option<BrawlbackSession>, String>> + Send + Sync>;
pub type SaveSession = Arc<dyn Fn(Option<BrawlbackSession>) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;
/// `closeOurGame({ patient })`.
pub type CloseOurGame = Arc<dyn Fn(bool) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;
pub type ReleaseSettingsFn = Arc<dyn Fn(String, Arc<dyn Fetch>) -> BoxFuture<'static, ReleaseSettings> + Send + Sync>;
pub type ValidateTicketFn = Arc<dyn Fn(BrawlbackFiles, LaunchTicket) -> BoxFuture<'static, Result<(bool, String), InstallError>> + Send + Sync>;
pub type OpenSocketFn = Arc<dyn Fn(String, WsHandlers) -> BoxFuture<'static, Result<WsConnection, String>> + Send + Sync>;
pub type PeerPingFn = Arc<dyn Fn(PeerPingRequest, AbortSignal) -> BoxFuture<'static, PeerPingResult> + Send + Sync>;
pub type StartMatchFn = Arc<dyn Fn(RunMatch) -> BoxFuture<'static, Result<MatchRun, InstallError>> + Send + Sync>;
pub type SignInFn = Arc<dyn Fn(SignInOptions) -> BoxFuture<'static, Result<SignInResult, SignInError>> + Send + Sync>;

/// `BrawlbackOptions`. The original's one `fetch` is two here: `fetch` (downloads, GitHub with its
/// release page asked without following the redirect, Project+'s card: ppo-dolphin-install's) and
/// `http` (Brawlback's server: server_api's).
#[derive(Clone)]
pub struct BrawlbackOptions {
    /// `<netplay>/brawlback`.
    pub root: String,
    pub platform: Option<String>,
    pub arch: Option<String>,
    /// Brawlback's server, when it is not the installed release's own (tests and staging: a stand-in).
    pub server_url: Option<String>,
    /// This launcher's version: the compatibility check is asked again after a launcher update.
    pub launcher_version: Option<String>,
    pub user_agent: Option<String>,
    pub fetch: Option<Arc<dyn Fetch>>,
    pub http: Option<Arc<dyn HttpFetch>>,
    /// How Brawlback's Dolphin is asked for a disc's MD5 and about tickets (`execFile`).
    pub exec: Option<Arc<dyn ExecFile>>,
    /// Opens the sign-in page in the player's browser.
    pub open_url: OpenUrl,
    /// The stored session token and account (userData, the token encrypted).
    pub load_session: LoadSession,
    pub save_session: SaveSession,
    /// A test server's numbered player instead of the browser sign-in.
    pub test_player: Option<f64>,
    /// The test player's name (staging: the profile's staging account), else the server's "Player N".
    pub test_name: Option<String>,
    /// The Brawl disc image of Settings > Game, or `None`.
    pub iso_path: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The netplay User folder: its controller settings, and Project+'s card as installed.
    pub netplay_user_folder: Arc<dyn Fn() -> String + Send + Sync>,
    pub local_card: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// Settings `brawlbackCrossplay`.
    pub enabled: Arc<dyn Fn() -> bool + Send + Sync>,
    pub save_replays: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Settings `enableMusic` (on when not given).
    pub music: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// Settings `brawlbackDelay`, `brawlbackBuffer`, `brawlbackMaxPing`.
    pub latency: Option<Arc<dyn Fn() -> BrawlbackLatency + Send + Sync>>,
    /// Closes our own game, whatever it is doing; resolves once it is gone. `patient`: it gets several
    /// seconds to close by itself before it is ended.
    pub close_our_game: CloseOurGame,
    /// Extra arguments for Brawlback's Dolphin (tests).
    pub dolphin_args: Vec<String>,
    /// Dolphin.ini settings written over everything else before a match (tests and staging: no sound).
    pub dolphin_ini: Option<IniSections>,
    /// A local release zip address instead of GitHub's latest (tests).
    pub release: Option<BrawlbackRelease>,
    /// Project+'s release zip from another address (tests).
    pub pplus_zip_url: Option<String>,
    /// Another card image than Project+ v3.2.1's (tests: a small one).
    pub card: Option<CardImage2>,
    pub log: Log,
    pub on_change: Arc<dyn Fn(BrawlbackState) + Send + Sync>,
    // Test hooks.
    pub release_settings: Option<ReleaseSettingsFn>,
    pub validate_ticket: Option<ValidateTicketFn>,
    pub now: Option<Arc<dyn Fn() -> f64 + Send + Sync>>,
    /// Instead of `OUR_QUEUE_HEAD_START_MS`.
    pub head_start_ms: Option<f64>,
    pub open_socket: Option<OpenSocketFn>,
    pub peer_ping: Option<PeerPingFn>,
    pub start_match: Option<StartMatchFn>,
    pub sign_in: Option<SignInFn>,
}

impl BrawlbackOptions {
    /// The options with what the original requires and nothing else.
    pub fn new(root: &str, log: Log, on_change: Arc<dyn Fn(BrawlbackState) + Send + Sync>) -> Self {
        BrawlbackOptions {
            root: root.into(),
            platform: None,
            arch: None,
            server_url: None,
            launcher_version: None,
            user_agent: None,
            fetch: None,
            http: None,
            exec: None,
            open_url: Arc::new(|_| Box::pin(async { Ok(()) })),
            load_session: Arc::new(|| Box::pin(async { Ok(None) })),
            save_session: Arc::new(|_| Box::pin(async { Ok(()) })),
            test_player: None,
            test_name: None,
            iso_path: Arc::new(|| None),
            netplay_user_folder: Arc::new(String::new),
            local_card: Arc::new(|| None),
            enabled: Arc::new(|| true),
            save_replays: Arc::new(|| true),
            music: None,
            latency: None,
            close_our_game: Arc::new(|_| Box::pin(async { Ok(()) })),
            dolphin_args: Vec::new(),
            dolphin_ini: None,
            release: None,
            pplus_zip_url: None,
            card: None,
            log,
            on_change,
            release_settings: None,
            validate_ticket: None,
            now: None,
            head_start_ms: None,
            open_socket: None,
            peer_ping: None,
            start_match: None,
            sign_in: None,
        }
    }
}

/// What the manager's moves throw: `messageOf(err)` is [`BrawlbackError::message`].
#[derive(Debug, Clone, PartialEq)]
pub enum BrawlbackError {
    /// `new Error(message)`.
    Error(String),
    /// What the sign-in threw (`SignInCancelled` among them).
    SignIn(SignInError),
    /// What Brawlback's server calls threw (`BrawlbackSignedOut`, `BrawlbackNoAnswer`).
    Server(ServerApiError),
    /// What the install threw (`BrawlbackCancelled`, file errors, downloads).
    Install(InstallError),
}

impl BrawlbackError {
    /// `err.message`.
    pub fn message(&self) -> String {
        match self {
            BrawlbackError::Error(m) => m.clone(),
            BrawlbackError::SignIn(e) => e.message().into(),
            BrawlbackError::Server(e) => e.message().into(),
            BrawlbackError::Install(e) => e.message.clone(),
        }
    }
    /// `err instanceof SignInCancelled`.
    pub fn is_sign_in_cancelled(&self) -> bool {
        matches!(self, BrawlbackError::SignIn(SignInError::Cancelled))
    }
    fn is_cancelled(&self) -> bool {
        matches!(self, BrawlbackError::Install(e) if is_cancelled(e))
    }
}

impl std::fmt::Display for BrawlbackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl From<InstallError> for BrawlbackError {
    fn from(e: InstallError) -> Self {
        BrawlbackError::Install(e)
    }
}
impl From<ServerApiError> for BrawlbackError {
    fn from(e: ServerApiError) -> Self {
        BrawlbackError::Server(e)
    }
}

fn err(message: &str) -> BrawlbackError {
    BrawlbackError::Error(message.into())
}

/// `throttleProgress(onProgress)`: at most every 100 ms by the system's clock, and always the first and last.
struct Throttle {
    last: f64,
}

impl Throttle {
    fn new() -> Self {
        Throttle { last: f64::NEG_INFINITY }
    }
    fn pass(&mut self, done: u64, total: u64) -> bool {
        let t = js::date_now();
        if done == 0 || done >= total || t - self.last >= 100.0 {
            self.last = t;
            return true;
        }
        false
    }
}

fn phase_of(name: &str) -> JobPhase {
    match name {
        "download" => JobPhase::Download,
        "unpack" => JobPhase::Unpack,
        "copy" => JobPhase::Copy,
        _ => JobPhase::Verify,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    LatestRetry,
    HeadStart,
    Reconnect,
    Rooms,
}

struct Timer {
    id: u64,
    handle: tokio::task::AbortHandle,
}

#[derive(Debug, Clone)]
struct Disc {
    status: BrawlbackDiscStatus,
    md5: Option<String>,
    path: Option<String>,
}

struct Room {
    lobby: LobbySummary,
    host_id: String,
    members: Vec<BrawlbackUser>,
}

type Done = Shared<BoxFuture<'static, ()>>;

struct State {
    /// Brawlback's latest release as last looked up, and when.
    latest_seen: Option<(String, f64)>,
    /// When a look for the latest release (or its install) last failed; 0 when the last one did not.
    latest_failed_at: f64,
    latest_retry: Option<Timer>,
    session: Option<BrawlbackSession>,
    loaded: Option<Done>,
    install: InstallState,
    dolphin_complete: bool,
    card_is_ready: bool,
    card_bytes: f64,
    latest: Option<(String, f64, BrawlbackRelease)>,
    disc: Disc,
    known_good_discs: Vec<String>,
    frame_boundary: f64,
    job: Option<BrawlbackJob>,
    error: Option<String>,
    sign_in: Option<AbortController>,
    /// Where the browser comes back to after a sign-in: open and tried from the launcher's start (auth.rs).
    sign_in_listener: Option<SignInListener>,
    /// The latest release's settings, read for a sign-in when they are not the installed release's.
    latest_settings: Option<(ReleaseSettings, String)>,
    set_up_run: Option<(AbortController, Done)>,
    our_search: OurSearch,
    /// Whether our search has run alone for its head start (`OUR_QUEUE_HEAD_START_MS`).
    head_start_over: bool,
    head_start_timer: Option<Timer>,
    connection: BrawlbackConnection,
    online: Option<f64>,
    queue: BrawlbackQueue,
    socket: Option<WsConnection>,
    /// Bumped whenever the link is dropped on purpose: a late answer of an older link is ignored.
    link_id: u64,
    reconnects: usize,
    reconnect_timer: Option<Timer>,
    /// The link the reconnect timer was set for.
    reconnect_link: u64,
    probe: Option<AbortController>,
    /// The match, and which one it is (`this.match !== match`).
    current: Option<(u64, BrawlbackMatch)>,
    matches: u64,
    match_run: Option<Arc<MatchRun>>,
    /// The installed game configs the launcher can start, by Brawlback's key.
    games: Vec<(String, InstalledGame)>,
    /// Whether each game's own SD card file (vanilla Brawl's) is there.
    game_cards: Vec<(String, bool)>,
    watching_rooms: bool,
    /// `watchingRooms` as the page gave it (compared with `===`).
    watching_rooms_as_given: ppo_common::js_value::JsValue,
    rooms: Option<Vec<LobbySummary>>,
    rooms_timer: Option<Timer>,
    room: Option<Room>,
    /// A join waiting for the server's answer (the sender once it has been answered: `None`).
    joining: Option<Option<oneshot::Sender<Result<(), String>>>>,
    /// A game's download for a room.
    game_job: Option<AbortController>,
    disposed: bool,
    timers: u64,
}

enum Fx {
    Log(String),
    Change(Box<BrawlbackState>),
    Close(WsConnection),
    Call(Box<dyn FnOnce() + Send>),
}

struct Inner {
    opts: BrawlbackOptions,
    pkg: Option<crate::install::PlatformPackage>,
    files: BrawlbackFiles,
    fetch: Arc<dyn Fetch>,
    http: Arc<dyn HttpFetch>,
    exec: Arc<dyn ExecFile>,
    st: Mutex<State>,
}

/// What a move does while it holds the lock: the fields, and what is done once it is let go.
struct Ctx<'a> {
    st: &'a mut State,
    inner: &'a Arc<Inner>,
    fx: Vec<Fx>,
}

/// The Brawlback manager (`class Brawlback`). Cloning gives another handle on the same one.
#[derive(Clone)]
pub struct Brawlback(Arc<Inner>);

impl Inner {
    fn with<R>(self: &Arc<Self>, f: impl FnOnce(&mut Ctx<'_>) -> R) -> R {
        let mut guard: MutexGuard<'_, State> = self.st.lock().unwrap();
        let mut ctx = Ctx { st: &mut guard, inner: self, fx: Vec::new() };
        let result = f(&mut ctx);
        let fx = std::mem::take(&mut ctx.fx);
        drop(guard);
        for effect in fx {
            match effect {
                Fx::Log(message) => (self.opts.log)(&message),
                Fx::Change(state) => (self.opts.on_change)(*state),
                Fx::Close(socket) => socket.close(),
                Fx::Call(call) => call(),
            }
        }
        result
    }

    fn log(&self, message: &str) {
        (self.opts.log)(message);
    }

    fn now(&self) -> f64 {
        self.opts.now.as_ref().map_or_else(js::date_now, |now| now())
    }

    fn launcher_version(&self) -> String {
        self.opts.launcher_version.clone().unwrap_or_else(|| "dev".into())
    }

    /// The release settings reader: the hook, else the real one unless the release is from a file
    /// (tests, staging: no tag to read from).
    fn settings_reader(&self) -> Option<ReleaseSettingsFn> {
        if let Some(read) = &self.opts.release_settings {
            return Some(read.clone());
        }
        if self.opts.release.is_some() {
            return None;
        }
        Some(Arc::new(|version: String, fetch: Arc<dyn Fetch>| Box::pin(async move { release_settings(&version, &*fetch).await })))
    }

    fn latency(&self) -> BrawlbackLatency {
        self.opts.latency.as_ref().map_or(BrawlbackLatency { delay: None, buffer: None, max_ping: MAX_MATCH_PING_MS }, |l| l())
    }
}

impl State {
    fn slot(&mut self, slot: Slot) -> &mut Option<Timer> {
        match slot {
            Slot::LatestRetry => &mut self.latest_retry,
            Slot::HeadStart => &mut self.head_start_timer,
            Slot::Reconnect => &mut self.reconnect_timer,
            Slot::Rooms => &mut self.rooms_timer,
        }
    }
    fn game(&self, key: &str) -> Option<&InstalledGame> {
        self.games.iter().find(|(k, _)| k == key).map(|(_, g)| g)
    }
}

/// `{ ...this.install.dolphin }` as the page gets it.
fn installed_json(install: &InstallState) -> Option<Value> {
    match install.to_js() {
        JsValue::Object(o) => o.get("dolphin").filter(|d| !d.is_nullish()).map(JsValue::to_plain),
        _ => None,
    }
}

impl Ctx<'_> {
    fn log(&mut self, message: impl Into<String>) {
        self.fx.push(Fx::Log(message.into()));
    }

    fn opts(&self) -> &BrawlbackOptions {
        &self.inner.opts
    }

    fn now(&self) -> f64 {
        self.inner.now()
    }

    /// The Project+ card Brawlback's players use: the one the installed release's client requires,
    /// when that could be read, else the one known here.
    fn card(&self) -> CardImage2 {
        card_of(&self.inner.opts, &self.st.install)
    }

    // ---- state ----

    fn status(&self) -> BrawlbackStatus {
        let st = &*self.st;
        if self.inner.pkg.is_none() {
            return BrawlbackStatus::Unsupported;
        }
        if st.sign_in.is_some() {
            return BrawlbackStatus::SigningIn;
        }
        if st.session.is_none() {
            return BrawlbackStatus::SignedOut;
        }
        let Some(dolphin) = st.install.dolphin.as_ref().filter(|_| st.dolphin_complete) else { return BrawlbackStatus::NeedsDolphin };
        if let Some(compat) = &dolphin.compat {
            if !get(compat, "ok").truthy() && get(compat, "launcher").strict_equals(&jsv::s(&self.inner.launcher_version())) {
                return BrawlbackStatus::Outdated;
            }
        }
        if !st.card_is_ready {
            return BrawlbackStatus::NeedsCard;
        }
        if !self.disc_md5_needed() {
            if st.disc.status == BrawlbackDiscStatus::None {
                return BrawlbackStatus::NeedsDisc;
            }
        } else if st.disc.status == BrawlbackDiscStatus::Unlisted {
            return BrawlbackStatus::DiscUnlisted;
        } else if st.disc.status != BrawlbackDiscStatus::Listed {
            return BrawlbackStatus::NeedsDisc;
        }
        if (self.opts().enabled)() {
            BrawlbackStatus::Ready
        } else {
            BrawlbackStatus::Off
        }
    }

    fn state(&self) -> BrawlbackState {
        let st = &*self.st;
        let status = self.status();
        BrawlbackState {
            status,
            folder: self.inner.files.root.clone(),
            account: st.session.as_ref().map(|s| s.account.clone()),
            dolphin: DolphinVersions {
                installed: if st.dolphin_complete { installed_json(&st.install) } else { None },
                latest: st.latest.as_ref().map(|(version, bytes, _)| LatestDolphin { version: version.clone(), download_bytes: *bytes }),
            },
            card_ready: st.card_is_ready,
            card_bytes: if st.card_is_ready { 0.0 } else { st.card_bytes },
            disc: DiscState { status: st.disc.status, md5: st.disc.md5.clone() },
            job: st.job.clone(),
            enabled: (self.opts().enabled)(),
            connection: st.connection,
            online: st.online,
            queue: st.queue,
            r#match: st.current.as_ref().map(|(_, m)| m.clone()),
            rooms: st.rooms.as_ref().map(|rooms| rooms.iter().map(|lobby| self.room_of(lobby)).collect()),
            room: st.room.as_ref().map(|room| self.joined_room(room)),
            // What its Dolphin said when it refused our tickets stays with the `outdated` state.
            error: st.error.clone().or_else(|| {
                if status != BrawlbackStatus::Outdated {
                    return None;
                }
                let reason = st.install.dolphin.as_ref().and_then(|d| d.compat.as_ref()).map(|c| get(c, "reason").clone()).unwrap_or(JsValue::Undefined);
                reason.truthy().then(|| jsv::js_string(&reason))
            }),
        }
    }

    fn joined_room(&self, room: &Room) -> BrawlbackJoinedRoom {
        let me = self.st.session.as_ref().map(|s| s.account.id.clone());
        let mut base = self.room_of(&room.lobby);
        base.players = room.lobby.players.max(room.members.len() as f64);
        BrawlbackJoinedRoom {
            room: base,
            members: room
                .members
                .iter()
                .map(|member| RoomMember { id: member.id.clone(), name: member.display_name.clone(), host: member.id == room.host_id, me: Some(&member.id) == me.as_ref() })
                .collect(),
        }
    }

    fn changed(&mut self) {
        if !self.st.disposed {
            let state = self.state();
            self.fx.push(Fx::Change(Box::new(state)));
        }
    }

    /// The disc's state from what was read before, without reading the image.
    fn read_cached_disc(&mut self) {
        let Some(iso) = (self.opts().iso_path)() else {
            self.st.disc = Disc { status: BrawlbackDiscStatus::None, md5: None, path: None };
            return;
        };
        let cached = get(&self.st.install.discs, &iso).clone();
        let stat = std::fs::metadata(&iso).ok();
        self.st.disc = match stat {
            None => Disc { status: BrawlbackDiscStatus::None, md5: None, path: Some(iso) },
            Some(meta)
                if cached.truthy()
                    && get(&cached, "size").strict_equals(&jsv::n(meta.len() as f64))
                    && get(&cached, "mtimeMs").strict_equals(&jsv::n(ppo_common::node_fs::mtime_ms(&meta)))
                    && self.st.dolphin_complete =>
            {
                let md5 = get(&cached, "md5");
                let listed = jsv::as_string(md5).is_some_and(|m| self.st.known_good_discs.iter().any(|d| d == m));
                Disc {
                    status: if listed { BrawlbackDiscStatus::Listed } else { BrawlbackDiscStatus::Unlisted },
                    md5: if md5.is_undefined() { None } else { Some(jsv::js_string(md5)) },
                    path: Some(iso),
                }
            }
            Some(_) => Disc { status: BrawlbackDiscStatus::Unknown, md5: None, path: Some(iso) },
        };
    }

    /// The sign-in's listener, opened once and tried until it can be reached (auth.rs SignInListener).
    /// Not for a test player, who has no browser.
    fn open_sign_in_listener(&mut self) -> Option<SignInListener> {
        if self.inner.pkg.is_none() || self.opts().test_player.is_some() || self.opts().sign_in.is_some() || self.st.disposed {
            return None;
        }
        if self.st.sign_in_listener.is_none() {
            let log = self.opts().log.clone();
            let listener = SignInListener::new(Some(log.clone()));
            let ready = listener.clone();
            tokio::spawn(async move {
                if let Err(e) = ready.ready(WARM_UP_WAIT_MS, None).await {
                    log(&format!("Brawlback's sign-in listener: {e}"));
                }
            });
            self.st.sign_in_listener = Some(listener);
        }
        self.st.sign_in_listener.as_ref().map(SignInListener::clone)
    }

    fn set_job(&mut self, job: Option<BrawlbackJob>) {
        self.st.job = job;
        self.changed();
    }

    /// Whether the installed release pairs players by their disc's MD5 (`discInGameHash`).
    fn disc_md5_needed(&self) -> bool {
        disc_in_game_hash(self.st.install.dolphin.as_ref().map(|d| d.version.as_str()))
    }

    fn cancel_job(&mut self) {
        if let Some((abort, _)) = &self.st.set_up_run {
            abort.abort();
        }
        if let Some(abort) = &self.st.game_job {
            abort.abort();
        }
    }

    /// Whether the installed Dolphin is Brawlback's latest release as looked up just now.
    fn latest_is_fresh(&self) -> bool {
        let st = &*self.st;
        st.latest_seen.as_ref().is_some_and(|(version, at)| {
            st.dolphin_complete && st.install.dolphin.as_ref().map(|d| &d.version) == Some(version) && self.now() - at < LATEST_FRESH_MS
        })
    }

    /// Looks at Brawlback's latest release now and installs it when it is newer; a look that just
    /// failed is tried again after `LATEST_RETRY_MS`.
    fn look_for_latest(&mut self) {
        let st = &*self.st;
        if st.set_up_run.is_some() || st.match_run.is_some() || st.game_job.is_some() || st.room.is_some() || st.session.is_none() || !st.dolphin_complete {
            return;
        }
        let since = self.now() - st.latest_failed_at;
        if st.latest_failed_at != 0.0 && since >= 0.0 && since < LATEST_RETRY_MS {
            if st.latest_retry.is_none() {
                self.set_timer(Slot::LatestRetry, LATEST_RETRY_MS - since, false);
            }
            return;
        }
        let _ = self.set_up(true);
    }

    fn set_timer(&mut self, slot: Slot, ms: f64, repeat: bool) {
        self.st.timers += 1;
        let id = self.st.timers;
        let inner = self.inner.clone();
        let wait = js::timeout_duration(ms);
        let handle = tokio::spawn(async move {
            loop {
                tokio::time::sleep(wait).await;
                let again = inner.with(|c| {
                    if c.st.slot(slot).as_ref().map(|t| t.id) != Some(id) {
                        return false;
                    }
                    c.fire(slot);
                    repeat
                });
                if !again {
                    return;
                }
            }
        });
        *self.st.slot(slot) = Some(Timer { id, handle: handle.abort_handle() });
    }

    fn clear_timer(&mut self, slot: Slot) {
        if let Some(timer) = self.st.slot(slot).take() {
            timer.handle.abort();
        }
    }

    fn fire(&mut self, slot: Slot) {
        match slot {
            Slot::LatestRetry => {
                self.st.latest_retry = None;
                self.st.latest_failed_at = 0.0;
                self.reconcile();
            }
            Slot::HeadStart => {
                self.st.head_start_timer = None;
                self.st.head_start_over = true;
                self.reconcile();
            }
            Slot::Reconnect => {
                self.st.reconnect_timer = None;
                let id = self.st.reconnect_link;
                if id == self.st.link_id && self.link_wanted() {
                    self.open_link();
                } else if id == self.st.link_id {
                    self.st.connection = BrawlbackConnection::Off;
                    self.changed();
                }
            }
            Slot::Rooms => self.request_rooms(),
        }
    }

    /// `setUp(opts)`: gets what is missing, one after another. A second call while one runs waits for it.
    fn set_up(&mut self, check_latest: bool) -> Done {
        if let Some((_, done)) = &self.st.set_up_run {
            return done.clone();
        }
        let abort = AbortController::new();
        let signal = abort.signal();
        let inner = self.inner.clone();
        let done: Done = async move {
            if let Err(e) = run_set_up(&inner, &signal, check_latest).await {
                if !e.is_cancelled() && !signal.aborted() {
                    let message = e.message();
                    inner.with(|c| c.st.error = Some(message.clone()));
                    inner.log(&format!("Brawlback's set-up failed: {message}"));
                }
            }
            inner.with(|c| {
                if check_latest && !c.latest_is_fresh() && c.st.latest_failed_at == 0.0 {
                    // Cancelled, or its install failed: a search that waits does not start it again at once.
                    c.st.latest_failed_at = c.now();
                }
                c.st.set_up_run = None;
                c.st.job = None;
                c.changed();
                c.reconcile();
            });
        }
        .boxed()
        .shared();
        tokio::spawn(done.clone());
        self.st.set_up_run = Some((abort, done.clone()));
        done
    }

    // ---- the link ----

    /// Our search (re)starts or stops: it has Brawlback's queue to itself for a while first.
    fn start_head_start(&mut self) {
        self.clear_timer(Slot::HeadStart);
        let ms = self.opts().head_start_ms.unwrap_or(OUR_QUEUE_HEAD_START_MS);
        let searching = self.st.our_search == OurSearch::Searching;
        self.st.head_start_over = searching && ms <= 0.0;
        if searching && ms > 0.0 {
            self.set_timer(Slot::HeadStart, ms, false);
        }
    }

    fn search_coming(&self) -> bool {
        self.status() == BrawlbackStatus::Ready && self.st.our_search == OurSearch::Searching && self.st.current.is_none() && self.st.set_up_run.is_none()
    }

    fn search_wanted(&self) -> bool {
        self.search_coming() && self.st.head_start_over
    }

    fn rooms_wanted(&self) -> bool {
        self.st.session.is_some() && self.inner.pkg.is_some() && (self.st.watching_rooms || self.st.room.is_some() || self.st.joining.is_some())
    }

    fn link_wanted(&self) -> bool {
        self.search_wanted() || self.rooms_wanted() || self.st.current.is_some()
    }

    /// Opens or closes the link as needed, and brings the queue and the room list in line.
    fn reconcile(&mut self) {
        if self.st.disposed {
            return;
        }
        if self.search_coming() && self.st.queue == BrawlbackQueue::Idle && !self.latest_is_fresh() {
            // Before the queue (during the head start, so the join need not wait for it): is the
            // installed Dolphin still Brawlback's latest?
            self.look_for_latest();
        }
        if self.link_wanted() {
            if self.st.socket.is_none() && self.st.connection == BrawlbackConnection::Off {
                self.open_link();
            } else if self.st.socket.is_some() && self.st.connection == BrawlbackConnection::Online {
                self.sync_link();
            }
        } else if self.st.socket.is_some() || self.st.connection != BrawlbackConnection::Off {
            self.drop_link("nothing to do there");
            self.changed();
        }
    }

    /// On an open link: join or leave the queue, and list the rooms while a page shows them.
    fn sync_link(&mut self) {
        if self.search_wanted() {
            self.join_queue();
        } else if self.st.queue != BrawlbackQueue::Idle {
            if let Some(probe) = self.st.probe.take() {
                probe.abort();
            }
            self.send(json!({ "action": "queue_leave" }));
            self.st.queue = BrawlbackQueue::Idle;
            self.changed();
        }
        if self.st.watching_rooms {
            if self.st.rooms_timer.is_none() {
                self.request_rooms();
                self.set_timer(Slot::Rooms, ROOMS_EVERY_MS, true);
            }
        } else {
            self.stop_listing_rooms();
        }
    }

    fn request_rooms(&mut self) {
        self.send(json!({ "action": "game_lobbies_list", "query": "" }));
    }

    fn stop_listing_rooms(&mut self) {
        self.clear_timer(Slot::Rooms);
        if self.st.rooms.is_some() {
            self.st.rooms = None;
            self.changed();
        }
    }

    fn send(&mut self, message: Value) -> bool {
        self.st.socket.as_ref().is_some_and(|s| s.send(&crate::protocol::wire_text(&message)))
    }

    /// What a lost or closed link takes with it.
    fn link_gone(&mut self, why: &str) {
        if let Some(probe) = self.st.probe.take() {
            probe.abort();
        }
        self.clear_timer(Slot::Rooms);
        self.st.queue = BrawlbackQueue::Idle;
        self.st.rooms = None;
        // The server takes a player who is gone out of their room.
        self.st.room = None;
        self.reject_join(why);
    }

    fn reject_join(&mut self, why: &str) {
        if let Some(Some(tx)) = self.st.joining.as_mut().map(Option::take) {
            let _ = tx.send(Err(why.into()));
        }
    }

    /// Leaves the queue and closes the link, for good (no reconnect).
    fn drop_link(&mut self, why: &str) {
        self.st.link_id += 1;
        self.clear_timer(Slot::Reconnect);
        if self.st.socket.is_some() {
            if self.st.queue != BrawlbackQueue::Idle {
                self.send(json!({ "action": "queue_leave" }));
            }
            if self.st.room.is_some() {
                self.send(json!({ "action": "game_lobby_leave" }));
            }
            self.log(format!("Leaving Brawlback's server ({why})"));
            let socket = self.st.socket.take().unwrap();
            self.fx.push(Fx::Close(socket));
        }
        self.link_gone("Brawlback's server did not answer.");
        self.st.connection = BrawlbackConnection::Off;
        self.st.online = None;
        self.st.reconnects = 0;
    }

    /// `void this.openLink()`: up to its first wait here, the rest in a task.
    fn open_link(&mut self) {
        let Some(session) = self.st.session.clone() else { return };
        self.st.link_id += 1;
        let id = self.st.link_id;
        self.st.connection = if self.st.reconnects > 0 { BrawlbackConnection::Retrying } else { BrawlbackConnection::Connecting };
        self.changed();
        tokio::spawn(open_link(self.inner.clone(), id, session));
    }

    /// The link went away by itself: try again while something still needs it.
    fn on_link_lost(&mut self, reason: &str) {
        self.log(format!("The link to Brawlback's server was lost: {reason}"));
        self.st.socket = None;
        self.link_gone("Brawlback's server did not answer.");
        if self.st.disposed || !self.link_wanted() {
            self.st.connection = BrawlbackConnection::Off;
            self.changed();
            return;
        }
        self.st.connection = BrawlbackConnection::Retrying;
        let wait = RECONNECT_MS[self.st.reconnects.min(RECONNECT_MS.len() - 1)];
        self.st.reconnects += 1;
        self.changed();
        self.st.reconnect_link = self.st.link_id;
        self.set_timer(Slot::Reconnect, wait, false);
    }

    fn on_message(&mut self, text: &str) {
        let event = match js_json::parse(text).and_then(|value| parse_server_event(&value)) {
            Ok(event) => event,
            Err(message) => {
                self.log(format!("Brawlback's server: {message}"));
                return;
            }
        };
        match event {
            ServerEvent::Hello { online_count, .. } => {
                self.st.connection = BrawlbackConnection::Online;
                self.st.reconnects = 0;
                self.st.online = Some(online_count);
                // Do Not Disturb: the launcher shows none of Brawlback's challenges or invites.
                self.send(json!({ "action": "availability_update", "availability": "away" }));
                self.changed();
                self.sync_link();
            }
            ServerEvent::PresenceSummary { online_count } => {
                self.st.online = Some(online_count);
                self.changed();
            }
            ServerEvent::Queue { state } => {
                self.st.queue = if self.st.current.is_some() {
                    BrawlbackQueue::Idle
                } else {
                    match state {
                        "searching" => BrawlbackQueue::Searching,
                        "checking" => BrawlbackQueue::Checking,
                        _ => BrawlbackQueue::Idle,
                    }
                };
                self.changed();
            }
            ServerEvent::MatchProbe(probe) => self.on_probe(probe),
            ServerEvent::MatchFound(found) => self.on_match_found(found),
            ServerEvent::MatchCancelled { match_id, reason } => self.on_match_cancelled(&match_id, &reason),
            ServerEvent::GameLobbyList { lobbies } => {
                // Asked for every ROOMS_EVERY_MS while a page lists the rooms (Brawlback's server has no
                // feed of them): the same list again changes nothing, and sends the page nothing.
                if self.st.watching_rooms && self.st.rooms.as_ref() != Some(&lobbies) {
                    self.st.rooms = Some(lobbies);
                    self.changed();
                }
            }
            ServerEvent::GameLobbySnapshot { lobby, host_id, members } => {
                self.st.room = Some(Room { lobby, host_id, members });
                if let Some(Some(tx)) = self.st.joining.as_mut().map(Option::take) {
                    let _ = tx.send(Ok(()));
                }
                self.changed();
            }
            ServerEvent::GameLobbyLeft => {
                self.st.room = None;
                self.changed();
                self.reconcile();
            }
            ServerEvent::GameLobbyClosed { lobby_id, reason } => {
                if self.st.room.as_ref().is_none_or(|room| room.lobby.id == lobby_id) || lobby_id.is_empty() {
                    self.st.room = None;
                    self.st.error = (!reason.is_empty()).then_some(reason);
                    self.changed();
                    self.reconcile();
                }
            }
            ServerEvent::ModerationNotice { command, reason, .. } => {
                if command == "ban" {
                    self.st.error = Some(format!("Brawlback: {reason}"));
                    self.drop_link("banned");
                    self.changed();
                }
            }
            ServerEvent::Error { error } => {
                self.log(format!("Brawlback's server says: {error}"));
                if self.st.joining.is_some() {
                    // The answer to the join: whoever asked shows it.
                    self.reject_join(&error);
                } else {
                    self.st.error = Some(error);
                    self.changed();
                }
            }
            ServerEvent::Other { .. } => {}
        }
    }

    /// `void this.joinQueue()`: its checks here, the rest in a task.
    fn join_queue(&mut self) {
        let disc_md5 = if self.disc_md5_needed() { self.st.disc.md5.clone() } else { None };
        let disc_missing =
            if self.disc_md5_needed() { disc_md5.is_none() } else { self.st.disc.path.is_none() || self.st.disc.status == BrawlbackDiscStatus::None };
        if !self.search_wanted() || self.st.socket.is_none() || self.st.queue != BrawlbackQueue::Idle || disc_missing {
            return;
        }
        if !self.latest_is_fresh() {
            self.look_for_latest();
            return;
        }
        let id = self.st.link_id;
        let our_user = (self.opts().netplay_user_folder)();
        tokio::spawn(join_queue(self.inner.clone(), id, disc_md5, our_user));
    }

    /// `void this.onProbe(probe)`: the server has a candidate: ping them, and say whether the connection will do.
    fn on_probe(&mut self, probe: MatchProbe) {
        let id = self.st.link_id;
        if let Some(old) = self.st.probe.take() {
            old.abort();
        }
        let abort = AbortController::new();
        self.st.probe = Some(abort.clone());
        self.st.queue = BrawlbackQueue::Checking;
        self.changed();
        tokio::spawn(on_probe(self.inner.clone(), id, probe, abort));
    }

    // ---- rooms ----

    /// Whether this launcher can play a room's game right now.
    fn playable(&self, game: &str) -> BrawlbackRoomPlayable {
        let st = &*self.st;
        if st.session.is_none() || !st.dolphin_complete || st.disc.status == BrawlbackDiscStatus::None || st.disc.path.is_none() || self.status() == BrawlbackStatus::Outdated {
            return BrawlbackRoomPlayable::SetUp;
        }
        let Some(installed) = st.game(game) else { return BrawlbackRoomPlayable::No };
        match &installed.config.card {
            Some(GameCard::Pplus) => {
                if st.card_is_ready {
                    BrawlbackRoomPlayable::Yes
                } else {
                    BrawlbackRoomPlayable::SetUp
                }
            }
            Some(GameCard::File { .. }) => {
                if st.game_cards.iter().any(|(k, there)| k == game && *there) {
                    BrawlbackRoomPlayable::Yes
                } else {
                    BrawlbackRoomPlayable::Download
                }
            }
            None => BrawlbackRoomPlayable::Yes,
        }
    }

    fn room_of(&self, lobby: &LobbySummary) -> BrawlbackRoom {
        BrawlbackRoom {
            id: lobby.id.clone(),
            name: lobby.name.clone(),
            game: lobby.game.clone(),
            game_name: self.st.game(&lobby.game).map(|g| g.config.name.clone()).unwrap_or_else(|| if lobby.game_name.is_empty() { lobby.game.clone() } else { lobby.game_name.clone() }),
            players: lobby.players,
            max_players: lobby.max_players,
            locked: lobby.locked,
            playable: self.playable(&lobby.game),
        }
    }

    /// Leaves the room the player is in.
    fn leave_room(&mut self) {
        if self.st.room.is_none() {
            return;
        }
        self.send(json!({ "action": "game_lobby_leave" }));
        self.st.room = None;
        self.changed();
        self.reconcile();
    }

    // ---- a match ----

    /// `void this.onMatchFound(found)`: our game closes, its Dolphin starts.
    fn on_match_found(&mut self, found: MatchFound) {
        let iso = self.st.disc.path.clone();
        let from_room = self.st.room.is_some();
        let too_late = !from_room && (self.st.our_search == OurSearch::Playing || self.status() != BrawlbackStatus::Ready);
        let match_id = found.match_id();
        let Some(iso) = iso.filter(|_| self.st.current.is_none() && !too_late) else {
            // Ours matched first (or the player turned this off) in the same moment: this one is given up.
            self.log(format!("Brawlback match {match_id} came too late: given up"));
            self.send(json!({ "action": "match_ended", "match_id": match_id }));
            self.reconcile();
            return;
        };
        if let Some(probe) = self.st.probe.take() {
            probe.abort();
        }
        self.st.queue = BrawlbackQueue::Idle;
        // The room has become the match.
        self.st.room = None;
        self.st.error = None;
        let player_id = found.player_id();
        let opponents: Vec<String> = found.players().into_iter().filter(|p| p.player_id != player_id).map(|p| p.display_name).collect();
        self.st.matches += 1;
        let token = self.st.matches;
        let joined = opponents.join(", ");
        self.st.current = Some((token, BrawlbackMatch { id: match_id.clone(), opponents, phase: MatchPhase::Closing }));
        self.changed();
        self.log(format!("Brawlback match {match_id} against {joined}: closing our game"));
        tokio::spawn(play_match(self.inner.clone(), token, found, iso));
    }

    fn on_match_cancelled(&mut self, match_id: &str, reason: &str) {
        let Some((_, current)) = self.st.current.as_ref().filter(|(_, m)| m.id == match_id) else { return };
        let playing = current.phase == MatchPhase::Playing;
        self.log(format!("Brawlback cancelled match {match_id}: {reason}"));
        // A game that already runs is the players' to end.
        if !playing {
            self.st.error = (!reason.is_empty()).then(|| reason.to_string());
            match self.st.match_run.clone() {
                Some(run) => self.fx.push(Fx::Call(Box::new(move || run.stop()))),
                None => {
                    self.st.current = None;
                    self.changed();
                }
            }
        }
    }
}

fn card_of(opts: &BrawlbackOptions, install: &InstallState) -> CardImage2 {
    opts.card.clone().or_else(|| install.settings.as_ref().and_then(|(s, _)| s.card.clone())).unwrap_or_else(|| BRAWLBACK_PPLUS_CARD.into())
}

/// The server Brawlback's installed release's client is built to find (`get api()`).
fn api_url(opts: &BrawlbackOptions, st: &State) -> String {
    opts.server_url
        .clone()
        .or_else(|| st.latest_settings.as_ref().and_then(|(s, _)| s.server_url.clone()))
        .or_else(|| st.install.settings.as_ref().and_then(|(s, _)| s.server_url.clone()))
        .unwrap_or_else(|| BRAWLBACK_SERVER.into())
}

/// Reads what is on disk: the install, the card, the game configs, the disc as read before.
async fn read_disk(inner: &Arc<Inner>) {
    let files = &inner.files;
    let install = files.read_state().await;
    let has_dolphin = install.dolphin.is_some();
    inner.with(|c| c.st.install = install.clone());
    let dolphin_complete = has_dolphin && files.dolphin_complete().await;
    inner.with(|c| c.st.dolphin_complete = dolphin_complete);
    let card = card_of(&inner.opts, &install);
    let ready = card_ready(files, &install, Some(&card)).await;
    inner.with(|c| c.st.card_is_ready = ready);
    let bytes = card_needs_bytes(files, Some(&card)).await;
    inner.with(|c| c.st.card_bytes = bytes);
    let mut complete = dolphin_complete;
    if complete {
        match files.read_game_config().await {
            Ok((config, _)) => inner.with(|c| {
                c.st.known_good_discs = config.known_good_discs.clone();
                c.st.frame_boundary = config.frame_boundary as f64;
            }),
            Err(e) => {
                inner.log(&format!("Brawlback's game config can't be read: {}", e.message));
                complete = false;
                inner.with(|c| c.st.dolphin_complete = false);
            }
        }
    }
    let games = if complete { files.read_games().await } else { Vec::new() };
    let mut cards = Vec::new();
    for (key, game) in &games {
        if let Some(GameCard::File { file }) = &game.config.card {
            let path = join(&[&game.folder, file]);
            let is_file = tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file());
            cards.push((key.clone(), is_file && !std::path::Path::new(&format!("{path}.part")).exists()));
        }
    }
    inner.with(|c| {
        c.st.games = games;
        c.st.game_cards = cards;
        c.read_cached_disc();
    });
}

async fn run_set_up(inner: &Arc<Inner>, signal: &AbortSignal, check_latest: bool) -> Result<(), BrawlbackError> {
    Brawlback(inner.clone()).load().await;
    let Some(pkg) = inner.pkg.clone() else { return Ok(()) };
    if inner.with(|c| c.st.session.is_none()) {
        return Ok(());
    }
    inner.with(|c| {
        c.st.error = None;
        c.changed();
    });
    let fetch = inner.fetch.clone();
    let executable = pkg.executable.clone();
    let files = &inner.files;

    // 1. Brawlback's Dolphin. Never replaced under a match.
    let (dolphin_complete, has_run) = inner.with(|c| (c.st.dolphin_complete, c.st.match_run.is_some()));
    if (!dolphin_complete || check_latest) && !has_run {
        inner.with(|c| c.st.latest_failed_at = 0.0);
        let mut release = inner.opts.release.clone();
        if release.is_none() {
            match latest_release(&pkg, &*fetch).await {
                Ok(r) => release = Some(r),
                Err(e) => {
                    let complete = inner.with(|c| {
                        c.st.latest_failed_at = c.now();
                        c.st.dolphin_complete
                    });
                    if !complete {
                        return Err(e.into());
                    }
                    // The installed one stays, but no search goes to Brawlback's queue until a look succeeds.
                    inner.log(&e.message);
                }
            }
        }
        if let Some(release) = release {
            let (complete, installed_version) = inner.with(|c| (c.st.dolphin_complete, c.st.install.dolphin.as_ref().map(|d| d.version.clone())));
            let stale = !complete || installed_version.as_deref() != Some(release.version.as_str());
            let bytes = if stale { dolphin_download_bytes(&release, files, &executable, Some(&*fetch)).await? as f64 } else { 0.0 };
            inner.with(|c| c.st.latest = Some((release.version.clone(), bytes, release.clone())));
            if stale {
                ppo_dolphin_install::fetch::throw_if_aborted(Some(signal))?;
                // A newer release over an installed one is an update; the first one is part of the set-up.
                let kind = if installed_version.is_some() { JobKind::Update } else { JobKind::Dolphin };
                inner.log(&match &installed_version {
                    Some(from) => format!("Updating Brawlback's Dolphin from {from} to {}", release.version),
                    None => format!("Downloading Brawlback's Dolphin {}", release.version),
                });
                let mut throttle = Throttle::new();
                let progress_inner = inner.clone();
                let mut progress = move |current: u64, total: u64| {
                    if throttle.pass(current, total) {
                        progress_inner.with(|c| c.set_job(Some(BrawlbackJob { kind, phase: JobPhase::Download, current: current as f64, total: total as f64 })));
                    }
                };
                inner.with(|c| c.st.dolphin_complete = false);
                let install = install_dolphin(&release, files, &executable, Some(&*fetch), Some(signal), Some(&mut progress)).await?;
                inner.with(|c| c.st.install = install);
                inner.log(&format!("Brawlback's Dolphin {} is installed", release.version));
            }
            inner.with(|c| c.st.latest_seen = Some((release.version.clone(), c.now())));
        }
        read_disk(inner).await;
        follow_release(inner).await?;
        inner.with(|c| c.changed());
    }
    ppo_dolphin_install::fetch::throw_if_aborted(Some(signal))?;

    // 2. Project+'s unchanged card.
    if !inner.with(|c| c.st.card_is_ready) {
        let throttle = Arc::new(Mutex::new((Throttle::new(), "verify".to_string())));
        let progress_inner = inner.clone();
        let on_progress: crate::install::CardProgress = Arc::new(move |next: &str, current: u64, total: u64| {
            let mut held = throttle.lock().unwrap();
            let job = |phase: JobPhase| Some(BrawlbackJob { kind: JobKind::Card, phase, current: current as f64, total: total as f64 });
            let card_job = progress_inner.with(|c| c.st.job.as_ref().filter(|j| j.kind == JobKind::Card).map(|j| j.phase));
            if next != held.1 || card_job.is_none() {
                held.1 = next.to_string();
                drop(held);
                progress_inner.with(|c| c.set_job(job(phase_of(next))));
            } else if held.0.pass(current, total) {
                drop(held);
                // `progress`: the card job's phase as it stands.
                progress_inner.with(|c| {
                    let phase = c.st.job.as_ref().filter(|j| j.kind == JobKind::Card).map_or(JobPhase::Verify, |j| j.phase);
                    c.set_job(job(phase));
                });
            }
        });
        let log = inner.opts.log.clone();
        let card = inner.with(|c| c.card());
        let install = ensure_card(
            files,
            (inner.opts.local_card)().as_deref(),
            EnsureCardOptions {
                fetch: Some(fetch.clone()),
                signal: Some(signal.clone()),
                on_progress: Some(on_progress),
                pplus_zip_url: inner.opts.pplus_zip_url.clone(),
                card: Some(card),
                log: Some(log),
                ..Default::default()
            },
        )
        .await?;
        inner.with(|c| c.st.install = install);
        inner.log("Project+'s unchanged SD card is in place");
        read_disk(inner).await;
        inner.with(|c| c.changed());
    }
    ppo_dolphin_install::fetch::throw_if_aborted(Some(signal))?;

    // 3. The disc.
    check_disc(inner, signal).await
}

/// After an install or an update, and after a launcher update: what the installed release's own
/// client is built with, and whether its Dolphin takes this launcher's tickets (`followRelease`).
async fn follow_release(inner: &Arc<Inner>) -> Result<(), BrawlbackError> {
    let files = &inner.files;
    let Some(installed) = inner.with(|c| c.st.install.dolphin.clone().filter(|_| c.st.dolphin_complete)) else { return Ok(()) };
    let settings_version = inner.with(|c| c.st.install.settings.as_ref().map(|(_, v)| v.clone()));
    if settings_version.as_deref() != Some(installed.version.as_str()) {
        if let Some(read) = inner.settings_reader() {
            let settings = read(installed.version.clone(), inner.fetch.clone()).await;
            let before = inner.with(|c| c.card());
            let version = installed.version.clone();
            let stored = settings.clone();
            let install = files.update(move |state| state.settings = Some((stored, version))).await?;
            inner.with(|c| {
                c.st.install = install;
                // The installed release is the latest one looked up now, or newer than the one read for a sign-in.
                c.st.latest_settings = None;
            });
            inner.log(&format!(
                "Brawlback {}: server {}, card {}",
                installed.version,
                settings.server_url.as_deref().unwrap_or("(as known)"),
                settings.card.as_ref().map_or("(as known)".to_string(), |c| js::slice(&c.sha256, 0, Some(12)))
            ));
            let after = inner.with(|c| c.card());
            if after.sha256 != before.sha256 || after.bytes != before.bytes {
                inner.log("Brawlback requires another Project+ card now: getting it");
            }
            read_disk(inner).await;
        }
    }
    let launcher = inner.launcher_version();
    let asked = inner.with(|c| c.st.install.dolphin.as_ref().and_then(|d| d.compat.clone()));
    if asked.as_ref().is_none_or(|a| !get(a, "launcher").strict_equals(&jsv::s(&launcher))) {
        let answer = async {
            let (now, frame_boundary, disc) = inner.with(|c| (c.now(), c.st.frame_boundary, c.st.disc.path.clone().unwrap_or_default()));
            let found = sample_match(now, frame_boundary);
            let game = pplus_match_game(files).await?;
            let ticket = launch_ticket(&LaunchTicketInput {
                match_found: &found,
                paths: &TicketPaths {
                    gecko_codes: String::new(),
                    card: files.card(),
                    launcher: files.launcher(),
                    disc,
                    nand: files.nand(),
                    status: format!("{}/compatibility-check.status.json", files.tickets()),
                    replays: files.replays(),
                },
                video: &TicketVideo { backend: if this_platform() == "win32" { "D3D".into() } else { "Vulkan".into() }, internal_resolution: 1.0, aspect_ratio: 5.0, fullscreen: false },
                gecko_codes: None,
                codes_hashing: CodesHashing::Lf,
                save_replays: false,
                music: None,
                delay: None,
                game: Some(&game.ticket),
            });
            match &inner.opts.validate_ticket {
                Some(hook) => hook(files.clone(), ticket).await,
                None => validate_ticket(files, &ticket.to_js(), &*inner.exec).await,
            }
        }
        .await;
        let (ok, reason) = match answer {
            Ok(answer) => answer,
            Err(e) => {
                // The check itself could not run: nothing is known, so nothing is turned off.
                inner.log(&format!("Brawlback's Dolphin could not be asked about tickets: {}", e.message));
                return Ok(());
            }
        };
        let compat = jsv::object([("launcher", jsv::s(&launcher)), ("ok", JsValue::Bool(ok)), ("reason", jsv::s(&reason))]);
        let install = files
            .update(move |state| {
                if let Some(d) = state.dolphin.as_mut() {
                    d.compat = Some(compat);
                }
            })
            .await?;
        inner.with(|c| c.st.install = install);
        if ok {
            inner.log(&format!("Brawlback's Dolphin {} takes this launcher's tickets", installed.version));
        } else {
            inner.with(|c| c.st.error = Some(reason.clone()));
            inner.log(&format!(
                "Brawlback's Dolphin {} does not take this launcher's tickets ({reason}): crossplay is off until the launcher follows",
                installed.version
            ));
        }
    }
    Ok(())
}

/// The match_found of the compatibility check's sample ticket.
fn sample_match(now: f64, frame_boundary: f64) -> MatchFound {
    let player = |id: &str, seat: f64| {
        jsv::object([
            ("player_id", jsv::s(id)),
            ("display_name", jsv::s(id)),
            ("seat", jsv::n(seat)),
            ("controller_type", jsv::s("gamecube")),
            ("controller_tag", jsv::s("")),
            ("controller_profile", jsv::s("")),
        ])
    };
    let mut o = JsObject::new();
    o.set("type", jsv::s("match_found"));
    o.set("contract_version", jsv::n(1.0));
    o.set("match_id", jsv::s("compatibility-check"));
    o.set("player_id", jsv::s("one"));
    o.set("seat", jsv::n(1.0));
    o.set("players", JsValue::Array(vec![player("one", 1.0), player("two", 2.0)]));
    o.set("rendezvous_addr", jsv::s("127.0.0.1:9"));
    o.set("rendezvous_token", jsv::s("check"));
    o.set("expires_at", jsv::s(&ppo_common::js_date::to_iso_string(now + 60_000.0).unwrap_or_default()));
    o.set("test_solo", JsValue::Bool(false));
    o.set("game", jsv::s(BRAWLBACK_PPLUS_GAME));
    o.set("input_delay_mode", jsv::s("safe"));
    o.set("frame_boundary", jsv::n(frame_boundary));
    MatchFound(o)
}

async fn check_disc(inner: &Arc<Inner>, signal: &AbortSignal) -> Result<(), BrawlbackError> {
    let iso = inner.with(|c| {
        c.read_cached_disc();
        let iso = c.st.disc.path.clone();
        if c.st.disc.status != BrawlbackDiscStatus::Unknown || iso.is_none() || !c.st.dolphin_complete || !c.disc_md5_needed() {
            c.changed();
            return None;
        }
        c.st.disc = Disc { status: BrawlbackDiscStatus::Checking, md5: None, path: iso.clone() };
        // Brawlback's Dolphin reads the image and says nothing until it is done.
        c.set_job(Some(BrawlbackJob { kind: JobKind::Disc, phase: JobPhase::Verify, current: 0.0, total: 0.0 }));
        iso
    });
    let Some(iso) = iso else { return Ok(()) };
    let result = match disc_md5(&inner.files, &iso, Some(signal), &*inner.exec).await {
        Ok(md5) => {
            let install = inner.files.read_state().await;
            inner.with(|c| {
                c.st.install = install;
                let listed = c.st.known_good_discs.contains(&md5);
                c.st.disc = Disc { status: if listed { BrawlbackDiscStatus::Listed } else { BrawlbackDiscStatus::Unlisted }, md5: Some(md5.clone()), path: Some(iso.clone()) };
                c.log(format!("The disc's MD5 is {md5}: {} Brawlback pairs", if listed { "one" } else { "not one" }));
            });
            Ok(())
        }
        Err(e) => {
            inner.with(|c| c.st.disc = Disc { status: BrawlbackDiscStatus::Unknown, md5: None, path: Some(iso.clone()) });
            Err(e.into())
        }
    };
    inner.with(|c| {
        c.st.job = None;
        c.changed();
    });
    result
}

enum LinkEvent {
    Message(String),
    Close(String),
}

async fn open_link(inner: Arc<Inner>, id: u64, session: BrawlbackSession) {
    let result: Result<(), BrawlbackError> = async {
        let (url, ua) = inner.with(|c| (api_url(&inner.opts, c.st), inner.opts.user_agent.clone()));
        let api = BrawlbackServerApi::new(&url, &*inner.http, ua.as_deref())?;
        let socket_url = api.socket_url(&session.token).await?;
        if inner.with(|c| c.st.link_id) != id {
            return Ok(());
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<LinkEvent>();
        let (tx_close, tx_message) = (tx.clone(), tx);
        let handlers = WsHandlers {
            on_message: Arc::new(move |text| {
                let _ = tx_message.send(LinkEvent::Message(text));
            }),
            on_close: Arc::new(move |reason| {
                let _ = tx_close.send(LinkEvent::Close(reason));
            }),
        };
        let socket = match &inner.opts.open_socket {
            Some(open) => open(socket_url, handlers).await,
            None => open_web_socket(&socket_url, handlers, None).await,
        }
        .map_err(BrawlbackError::Error)?;
        let stale = inner.with(|c| {
            if c.st.link_id != id {
                return Some(socket);
            }
            c.st.socket = Some(socket);
            None
        });
        if let Some(socket) = stale {
            socket.close();
            return Ok(());
        }
        // The link's messages, in order, now that it is the manager's.
        let dispatch = inner.clone();
        tokio::spawn(async move {
            while let Some(event) = rx.recv().await {
                dispatch.with(|c| {
                    if c.st.link_id != id {
                        return;
                    }
                    match event {
                        LinkEvent::Message(text) => c.on_message(&text),
                        LinkEvent::Close(reason) => c.on_link_lost(&reason),
                    }
                });
            }
        });
        Ok(())
    }
    .await;
    let Err(e) = result else { return };
    if inner.with(|c| c.st.link_id) != id {
        return;
    }
    if let BrawlbackError::Server(ServerApiError::SignedOut(message)) = &e {
        inner.log(&format!("The Brawlback session ended: {message}"));
        inner.with(|c| c.st.error = Some(message.clone()));
        forget_session(&inner).await;
        return;
    }
    inner.with(|c| c.on_link_lost(&e.message()));
}

async fn forget_session(inner: &Arc<Inner>) {
    inner.with(|c| c.st.session = None);
    let _ = (inner.opts.save_session)(None).await;
    inner.with(|c| {
        c.drop_link("signed out");
        c.changed();
    });
}

/// What a search or a room join says of the player's controls.
#[derive(Clone)]
struct Controls {
    controller_type: ControllerType,
    tag: Option<ControllerTag>,
}

async fn proposed_controls(inner: &Arc<Inner>, our_user: String, game: &str) -> Controls {
    let pad = our_pad(&our_user, None).await;
    let takes_tags = inner.with(|c| c.st.game(game).map(|g| g.config.controller_tags)).unwrap_or(game == BRAWLBACK_PPLUS_GAME);
    let tag = if takes_tags {
        match our_tag(&our_user).await {
            Ok(tag) => tag,
            Err(e) => {
                inner.log(&format!("The player's controls could not be read: {e}"));
                return Controls { controller_type: ControllerType::Gamecube, tag: None };
            }
        }
    } else {
        no_tag()
    };
    Controls { controller_type: pad.kind, tag: (!tag.controller_tag.is_empty()).then_some(tag) }
}

/// The buffer frames a search or a room join proposes, as Brawlback's client does: none while their
/// Dolphin picks them.
fn buffer_proposal(inner: &Inner) -> Option<f64> {
    inner.latency().buffer
}

fn proposal(inner: &Inner, frame_boundary: f64, controls: &Controls) -> SessionProposal {
    SessionProposal {
        input_delay_mode: "safe".into(),
        rollback_window_override: buffer_proposal(inner),
        frame_boundary,
        controller_type: controls.controller_type.as_str().into(),
        controller_tag: controls.tag.as_ref().map(|t| t.controller_tag.clone()),
        controller_profile: controls.tag.as_ref().map(|t| t.controller_profile.clone()),
    }
}

async fn join_queue(inner: Arc<Inner>, id: u64, disc_md5: Option<String>, our_user: String) {
    let controls = proposed_controls(&inner, our_user, BRAWLBACK_PPLUS_GAME).await;
    let launcher_file = inner.files.launcher();
    let launcher = match tokio::fs::read(&launcher_file).await {
        Ok(bytes) => bytes,
        Err(e) => {
            let message = InstallError::from(ppo_common::node_error::NodeError::from_io_read_file(&e, &launcher_file)).message;
            inner.with(|c| {
                c.st.error = Some(message.clone());
                c.log(format!("Could not join Brawlback's queue: {message}"));
                c.changed();
            });
            return;
        }
    };
    inner.with(|c| {
        let hashes = game_hashes(&launcher, &c.card().sha256, disc_md5.as_deref(), &c.st.known_good_discs);
        if id != c.st.link_id || !c.search_wanted() || c.st.socket.is_none() || c.st.queue != BrawlbackQueue::Idle {
            return;
        }
        let request = queue_join_request(BRAWLBACK_PPLUS_GAME, &hashes, 2, &proposal(c.inner, c.st.frame_boundary, &controls));
        c.send(request);
        c.st.queue = BrawlbackQueue::Searching;
        c.log(format!(
            "Searching Brawlback's queue too (game hash {}, {}, {})",
            js::slice(&hashes.game_hash, 0, Some(12)),
            controls.controller_type.as_str(),
            controls.tag.as_ref().map_or("no tag".to_string(), |t| format!("tag {}", t.controller_tag))
        ));
        c.changed();
    });
}

async fn on_probe(inner: Arc<Inner>, id: u64, probe: MatchProbe, abort: AbortController) {
    let request = PeerPingRequest {
        probe_id: probe.ping_probe_id(),
        player_id: probe.ping_player_id(),
        token: probe.ping_probe_token(),
        secret: probe.ping_probe_secret(),
        rendezvous_addr: probe.ping_rendezvous_addr(),
    };
    let signal = abort.signal();
    let result = match &inner.opts.peer_ping {
        Some(ping) => ping(request, signal.clone()).await,
        None => run_peer_ping(&request, Some(&signal)).await,
    };
    inner.with(|c| {
        if id != c.st.link_id || signal.aborted() {
            return;
        }
        c.st.probe = None;
        let max_ping = c.inner.latency().max_ping;
        let accepted = matches!(result, PeerPingResult::Complete { ping_ms, .. } if ping_ms <= max_ping) && c.search_wanted();
        let said = match &result {
            PeerPingResult::Complete { ping_ms, .. } => format!("{} ms", js::number_to_string(*ping_ms)),
            PeerPingResult::Unavailable { reason } => reason.clone(),
        };
        c.log(format!(
            "Brawlback connection check {}: {said} (limit {} ms), {}",
            js::slice(&probe.candidate_id(), 0, Some(8)),
            js::number_to_string(max_ping),
            if accepted { "accepted" } else { "declined" }
        ));
        let mut message = Map::new();
        message.insert("action".into(), json!("match_probe_result"));
        message.insert("candidate_id".into(), json!(probe.candidate_id()));
        message.insert("accepted".into(), json!(accepted));
        if let PeerPingResult::Complete { ping_ms, jitter_ms, loss_percent } = result {
            message.insert("ping_ms".into(), num(ping_ms));
            message.insert("jitter_ms".into(), num(jitter_ms));
            message.insert("loss_percent".into(), num(loss_percent));
        }
        c.send(Value::Object(message));
    });
}

/// A game as a match starts it: its launcher, card, codes and NAND.
async fn match_game(inner: &Arc<Inner>, key: &str) -> Result<MatchGame, BrawlbackError> {
    let Some((installed, card)) = inner.with(|c| c.st.game(key).cloned().map(|g| (g, c.card()))) else {
        return Err(err("This launcher can't start that game."));
    };
    let files = &inner.files;
    let (config, folder) = (&installed.config, &installed.folder);
    let (mut card_file, mut card_bytes, mut card_sha256) = (String::new(), None, None);
    match &config.card {
        Some(GameCard::Pplus) => {
            card_file = files.card();
            card_bytes = Some(card.bytes);
            card_sha256 = Some(card.sha256.clone());
        }
        Some(GameCard::File { file }) => {
            card_file = join(&[folder, file]);
            card_bytes = Some(tokio::fs::metadata(&card_file).await.map_err(|e| InstallError::io(&e, "stat", &card_file))?.len() as f64);
        }
        None => {}
    }
    Ok(MatchGame {
        ticket: crate::protocol::TicketGame { game_id: config.game_id.clone(), replay_name: config.replay_folder.clone(), card_bytes, card_sha256 },
        launcher: join(&[&files.launchers(), &config.launcher]),
        card: card_file,
        gecko_codes_file: if config.gecko_codes.is_empty() { String::new() } else { join(&[folder, &config.gecko_codes]) },
        nand: config.nand.as_ref().map_or_else(|| files.game_nand(key), |nand| join(&[folder, nand])),
    })
}

fn controller_kind(text: &str) -> Option<ControllerType> {
    match text {
        "gamecube" => Some(ControllerType::Gamecube),
        "wiimote" => Some(ControllerType::Wiimote),
        _ => None,
    }
}

/// The rest of `onMatchFound`: our game closes, Brawlback's Dolphin starts and plays, the match ends.
async fn play_match(inner: Arc<Inner>, token: u64, found: MatchFound, iso: String) {
    let match_id = found.match_id();
    let is_mine = |c: &Ctx<'_>| c.st.current.as_ref().is_some_and(|(t, _)| *t == token);
    let played: Result<Option<MatchEnd>, BrawlbackError> = async {
        let game = match_game(&inner, &found.game()).await?;
        // The kind the match was made with: both Dolphins read this seat that way.
        let player_id = found.player_id();
        let kind = found.players().into_iter().find(|p| p.player_id == player_id).and_then(|p| controller_kind(&p.controller_type));
        let release = inner.with(|c| c.st.install.dolphin.as_ref().map(|d| d.version.clone()));
        let our_user = (inner.opts.netplay_user_folder)();
        // Our game is asked to close at once. Its shutdown takes seconds (measured: 2 to 4), and
        // Brawlback's Dolphin needs about as long to show its window, so the two run side by side
        // unless the player's controller is one only one program can hold (the GameCube adapter, a
        // real Wii Remote): then Brawlback's Dolphin waits for ours to be gone.
        let patient = pad_needs_our_game_to_let_go(&our_user, kind, release.as_deref(), None).await;
        if patient {
            inner.log("Our game closes by itself: SDL gives the Switch Pro Controller back to Windows as it closes");
        }
        let closing = tokio::spawn((inner.opts.close_our_game)(patient));
        let held = controller_is_held_by_our_game(&(inner.opts.netplay_user_folder)(), kind).await;
        if held {
            closing.await.map_err(|e| BrawlbackError::Error(e.to_string()))?.map_err(BrawlbackError::Error)?;
        } else {
            inner.log("Starting Brawlback's Dolphin while our game closes: the controller is shared");
            let log = inner.opts.log.clone();
            tokio::spawn(async move {
                if let Ok(Err(e)) = closing.await {
                    log(&format!("Our game did not close: {e}"));
                }
            });
        }
        let still = inner.with(|c| {
            if !is_mine(c) {
                return false;
            }
            if let Some((_, m)) = c.st.current.as_mut() {
                m.phase = MatchPhase::Starting;
            }
            c.changed();
            true
        });
        if !still {
            return Ok(None);
        }
        let log = inner.opts.log.clone();
        let video = carry_over_settings(
            &(inner.opts.netplay_user_folder)(),
            &inner.files.user(),
            &inner.opts.dolphin_ini.clone().unwrap_or_default(),
            &CarrySettings { kind, log: Some(log.clone()), carry: CarryOptions { release: release.clone(), ..Default::default() } },
        )
        .await?;
        let status_inner = inner.clone();
        let mut run = RunMatch::new(inner.files.clone(), found.clone(), &iso, video, (inner.opts.save_replays)());
        run.game = Some(game);
        run.music = Some(inner.opts.music.as_ref().is_none_or(|m| m()));
        run.delay = inner.latency().delay;
        run.release = release;
        run.extra_args = inner.opts.dolphin_args.clone();
        run.log = Some(log);
        run.on_status = Some(Arc::new(move |status: &crate::protocol::DolphinStatus| {
            status_inner.with(|c| {
                let Some((t, m)) = c.st.current.as_mut() else { return };
                if *t != token {
                    return;
                }
                if status.state_is("started") {
                    m.phase = MatchPhase::Playing;
                } else if status.state_is("synchronizing") {
                    m.phase = MatchPhase::Synchronizing;
                } else if status.state_is("preparing") || status.state_is("connecting") {
                    m.phase = MatchPhase::Connecting;
                }
                c.changed();
            });
        }));
        let run = Arc::new(match &inner.opts.start_match {
            Some(start) => start(run).await?,
            None => run_match(run).await?,
        });
        inner.with(|c| c.st.match_run = Some(run.clone()));
        Ok(Some(run.done.clone().await))
    }
    .await;
    let end = match played {
        Ok(Some(end)) => end,
        Ok(None) => MatchEnd { result: "error".into(), started: false, reason: String::new(), exit_code: None },
        Err(e) => {
            let reason = e.message();
            inner.log(&format!("Brawlback match {match_id} could not start: {reason}"));
            MatchEnd { result: "error".into(), started: false, reason, exit_code: None }
        }
    };
    inner.with(|c| {
        c.st.match_run = None;
        if is_mine(c) {
            c.st.current = None;
        }
        c.send(json!({ "action": "match_ended", "match_id": match_id }));
        if !end.started && end.result != "stopped" && !end.reason.is_empty() {
            c.st.error = Some(end.reason.clone());
        }
        c.changed();
        // The link stays only while a page still lists the rooms: our game is closed, nothing searches.
        c.reconcile();
    });
}

/// A game's files that come only when a room needs them (vanilla Brawl's SD card).
async fn download_game(inner: &Arc<Inner>, key: &str) -> Result<(), BrawlbackError> {
    let Some(installed) = inner.with(|c| c.st.game(key).cloned()) else { return Ok(()) };
    let abort = AbortController::new();
    let signal = abort.signal();
    inner.with(|c| {
        c.st.game_job = Some(abort.clone());
        c.st.error = None;
        c.set_job(Some(BrawlbackJob { kind: JobKind::Game, phase: JobPhase::Download, current: 0.0, total: 0.0 }));
    });
    let mut phase = JobPhase::Download;
    let mut throttle = Throttle::new();
    let progress_inner = inner.clone();
    let mut on_progress = move |next: ppo_dolphin_install::remote_zip::LargePhase, current: u64, total: u64| {
        let next = phase_of(next.as_str());
        let job = |phase: JobPhase| Some(BrawlbackJob { kind: JobKind::Game, phase, current: current as f64, total: total as f64 });
        let game_job = progress_inner.with(|c| c.st.job.as_ref().filter(|j| j.kind == JobKind::Game).map(|j| j.phase));
        if next != phase || game_job.is_none() {
            phase = next;
            progress_inner.with(|c| c.set_job(job(next)));
        } else if throttle.pass(current, total) {
            progress_inner.with(|c| c.set_job(job(game_job.unwrap_or(JobPhase::Download))));
        }
    };
    inner.log(&format!("Downloading {}'s SD card from Brawlback's release", installed.config.name));
    let result = ensure_game_card(&inner.files, &installed, Some(&*inner.fetch), Some(&signal), Some(&mut on_progress), None).await;
    let result = match result {
        Ok(()) => {
            read_disk(inner).await;
            Ok(())
        }
        Err(e) => {
            if signal.aborted() {
                Err(cancelled().into())
            } else {
                Err(e.into())
            }
        }
    };
    inner.with(|c| {
        c.st.game_job = None;
        c.st.job = None;
        c.changed();
    });
    result
}

impl Brawlback {
    pub fn new(opts: BrawlbackOptions) -> Self {
        let pkg = platform_package(opts.platform.as_deref().unwrap_or(this_platform()), opts.arch.as_deref().unwrap_or(this_arch()));
        let files = BrawlbackFiles::new(opts.root.clone(), pkg.as_ref().map_or("Dolphin".to_string(), |p| p.executable.clone()));
        let fetch: Arc<dyn Fetch> = opts.fetch.clone().unwrap_or_else(|| Arc::new(NodeFetch));
        let http: Arc<dyn HttpFetch> = opts.http.clone().unwrap_or_else(|| Arc::new(NodeHttp::default()));
        let exec: Arc<dyn ExecFile> = opts.exec.clone().unwrap_or_else(|| Arc::new(NodeExecFile));
        let card_bytes = card_of(&opts, &InstallState::default()).bytes;
        let st = State {
            latest_seen: None,
            latest_failed_at: 0.0,
            latest_retry: None,
            session: None,
            loaded: None,
            install: InstallState::default(),
            dolphin_complete: false,
            card_is_ready: false,
            card_bytes,
            latest: None,
            disc: Disc { status: BrawlbackDiscStatus::Unknown, md5: None, path: None },
            known_good_discs: Vec::new(),
            frame_boundary: 1.0,
            job: None,
            error: None,
            sign_in: None,
            sign_in_listener: None,
            latest_settings: None,
            set_up_run: None,
            our_search: OurSearch::Idle,
            head_start_over: false,
            head_start_timer: None,
            connection: BrawlbackConnection::Off,
            online: None,
            queue: BrawlbackQueue::Idle,
            socket: None,
            link_id: 0,
            reconnects: 0,
            reconnect_timer: None,
            reconnect_link: 0,
            probe: None,
            current: None,
            matches: 0,
            match_run: None,
            games: Vec::new(),
            game_cards: Vec::new(),
            watching_rooms: false,
            watching_rooms_as_given: ppo_common::js_value::JsValue::Bool(false),
            rooms: None,
            rooms_timer: None,
            room: None,
            joining: None,
            game_job: None,
            disposed: false,
            timers: 0,
        };
        Brawlback(Arc::new(Inner { opts, pkg, files, fetch, http, exec, st: Mutex::new(st) }))
    }

    /// `files`.
    pub fn files(&self) -> &BrawlbackFiles {
        &self.0.files
    }

    /// `state()`.
    pub fn state(&self) -> BrawlbackState {
        self.0.with(|c| c.state())
    }

    /// Reads what is on disk and the stored session. Once; later calls wait for the first.
    pub fn load(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let inner = self.0.clone();
        let done = self.0.with(|c| {
            if let Some(done) = &c.st.loaded {
                return done.clone();
            }
            let inner = inner.clone();
            let done: Done = async move {
                let session = (inner.opts.load_session)().await.ok().flatten();
                inner.with(|c| c.st.session = session);
                read_disk(&inner).await;
                inner.with(|c| {
                    c.changed();
                    // Our game may have been searching before the launcher knew any of this.
                    c.reconcile();
                });
            }
            .boxed()
            .shared();
            tokio::spawn(done.clone());
            c.st.loaded = Some(done.clone());
            done
        });
        done
    }

    // ---- account ----

    /// At the launcher's start: with a stored session, checks it still holds and finishes or refreshes
    /// the set-up. Nothing happens for a player who never connected.
    pub async fn start(&self) {
        let inner = &self.0;
        self.load().await;
        let session = inner.with(|c| {
            c.open_sign_in_listener();
            c.st.session.clone()
        });
        let Some(session) = session.filter(|_| inner.pkg.is_some()) else { return };
        let checked: Result<(), ServerApiError> = async {
            let url = inner.with(|c| api_url(&inner.opts, c.st));
            let api = BrawlbackServerApi::new(&url, &*inner.http, inner.opts.user_agent.as_deref())?;
            let account = api.profile(&session.token).await?;
            let session = BrawlbackSession { token: session.token.clone(), account };
            inner.with(|c| c.st.session = Some(session.clone()));
            (inner.opts.save_session)(Some(session)).await.map_err(ServerApiError::Fetch)
        }
        .await;
        match checked {
            Err(ServerApiError::SignedOut(message)) => {
                inner.log(&format!("The Brawlback session ended: {message}"));
                forget_session(inner).await;
                return;
            }
            // Offline, or their server is down: the stored account stands.
            Err(e) => inner.log(&format!("Could not check the Brawlback session: {}", e.message())),
            Ok(()) => {}
        }
        inner.with(|c| {
            c.changed();
            let _ = c.set_up(true);
        });
    }

    /// Signs in through the browser, then starts the set-up. Resolves once signed in.
    pub async fn connect(&self, mode: &str) -> Result<BrawlbackState, BrawlbackError> {
        let inner = &self.0;
        self.load().await;
        if inner.pkg.is_none() {
            return Err(err("Brawlback has no release for this computer"));
        }
        let abort = inner.with(|c| {
            if c.st.sign_in.is_some() {
                return Err(err("The sign-in page is already open"));
            }
            let abort = AbortController::new();
            c.st.sign_in = Some(abort.clone());
            c.st.error = None;
            c.changed();
            Ok(abort)
        })?;
        let result: Result<(), BrawlbackError> = async {
            self.read_latest_settings().await;
            let (url, ua) = inner.with(|c| (api_url(&inner.opts, c.st), inner.opts.user_agent.clone()));
            let session = if let Some(player) = inner.opts.test_player {
                let api = BrawlbackServerApi::new(&url, &*inner.http, ua.as_deref())?;
                api.create_test_session(player, inner.opts.test_name.as_deref()).await?
            } else {
                let (client_id, listener) = inner.with(|c| {
                    let client_id = c
                        .st
                        .latest_settings
                        .as_ref()
                        .and_then(|(s, _)| s.workos_client_id.clone())
                        .or_else(|| c.st.install.settings.as_ref().and_then(|(s, _)| s.workos_client_id.clone()));
                    (client_id, c.open_sign_in_listener())
                });
                let mut opts = SignInOptions::new(mode, inner.opts.open_url.clone());
                opts.signal = Some(abort.signal());
                opts.client_id = client_id.filter(|id| !id.is_empty());
                opts.log = Some(inner.opts.log.clone());
                opts.listener = listener;
                let answer = match &inner.opts.sign_in {
                    Some(sign_in) => sign_in(opts).await,
                    None => sign_in_with_browser(opts).await,
                }
                .map_err(BrawlbackError::SignIn)?;
                let url = inner.with(|c| api_url(&inner.opts, c.st));
                let api = BrawlbackServerApi::new(&url, &*inner.http, ua.as_deref())?;
                inner.log(&format!("Brawlback's sign-in: asking {} for the session", api.server_url));
                api.create_session(&answer.code, &answer.code_verifier).await?
            };
            inner.with(|c| c.st.session = Some(session.clone()));
            (inner.opts.save_session)(Some(session.clone())).await.map_err(BrawlbackError::Error)?;
            let name = if session.account.username.is_empty() { &session.account.id } else { &session.account.username };
            inner.log(&format!("Connected the Brawlback account {name}"));
            Ok(())
        }
        .await;
        if let Err(e) = &result {
            if !e.is_sign_in_cancelled() {
                let message = e.message();
                let cause = match e {
                    BrawlbackError::Server(ServerApiError::NoAnswer { why }) => format!(" ({why})"),
                    _ => String::new(),
                };
                inner.with(|c| c.st.error = Some(message.clone()));
                inner.log(&format!("The Brawlback sign-in failed: {message}{cause}"));
            }
        }
        inner.with(|c| {
            c.st.sign_in = None;
            c.changed();
        });
        result?;
        Ok(inner.with(|c| {
            let _ = c.set_up(true);
            c.state()
        }))
    }

    /// Before a sign-in: the server and sign-in client of Brawlback's latest release, when the
    /// installed release is another one or none is installed yet. Brawlback moved its server from
    /// wss://15.204.91.26 to wss://mm.brawlback.gg in v1.0.3 (2026-12-11) and the old one stopped
    /// answering, so a sign-in on a launcher with no release installed, or with v1.0.2's settings,
    /// went to a server that is gone, and the update that would have moved it waits for a session.
    /// When the latest release can't be looked up, the sign-in goes where it would have.
    async fn read_latest_settings(&self) {
        let inner = &self.0;
        let Some(pkg) = inner.pkg.clone().filter(|_| inner.opts.server_url.is_none()) else { return };
        let Some(read) = inner.settings_reader() else { return };
        let looked: Result<(), InstallError> = async {
            let release = match &inner.opts.release {
                Some(release) => release.clone(),
                None => latest_release(&pkg, &*inner.fetch).await?,
            };
            let same = inner.with(|c| {
                c.st.install.settings.as_ref().is_some_and(|(_, v)| *v == release.version) || c.st.latest_settings.as_ref().is_some_and(|(_, v)| *v == release.version)
            });
            if same {
                return Ok(());
            }
            let settings = read(release.version.clone(), inner.fetch.clone()).await;
            let installed = inner.with(|c| {
                c.st.latest_settings = Some((settings.clone(), release.version.clone()));
                c.st.install.settings.as_ref().map(|(s, v)| format!("{v}, {}", s.server_url.as_deref().unwrap_or("(as known)")))
            });
            inner.log(&format!(
                "Brawlback's sign-in: the latest release {} has server {} (installed: {})",
                release.version,
                settings.server_url.as_deref().unwrap_or("(as known)"),
                installed.as_deref().unwrap_or("none")
            ));
            Ok(())
        }
        .await;
        if let Err(e) = looked {
            inner.log(&format!("Brawlback's sign-in: could not look up the latest release: {}", e.message));
        }
    }

    /// Stops waiting for the browser.
    pub fn cancel_connect(&self) {
        self.0.with(|c| {
            if let Some(abort) = &c.st.sign_in {
                abort.abort();
            }
        });
    }

    /// Signs out. A match in progress plays on; its search and link end.
    pub async fn disconnect(&self) -> Result<(), BrawlbackError> {
        let inner = &self.0;
        self.load().await;
        let token = inner.with(|c| {
            let token = c.st.session.as_ref().map(|s| s.token.clone());
            c.cancel_job();
            token
        });
        forget_session(inner).await;
        if let Some(token) = token {
            let url = inner.with(|c| api_url(&inner.opts, c.st));
            let api = BrawlbackServerApi::new(&url, &*inner.http, inner.opts.user_agent.as_deref())?;
            let _ = api.delete_session(&token).await;
        }
        Ok(())
    }

    // ---- set-up ----

    /// `setUp({ checkLatest })`: resolves once the set-up (this one, or the one already running) is over.
    pub fn set_up(&self, check_latest: bool) -> impl std::future::Future<Output = ()> + Send + 'static {
        self.0.with(|c| c.set_up(check_latest))
    }

    /// Settings > Game has another disc: its MD5 is read (when signed in and installed).
    pub fn disc_changed(&self) {
        let inner = self.0.clone();
        let load = self.load();
        tokio::spawn(async move {
            load.await;
            inner.with(|c| {
                c.read_cached_disc();
                c.changed();
                c.reconcile();
                if c.st.session.is_some() && c.st.dolphin_complete && c.st.disc.status == BrawlbackDiscStatus::Unknown && c.disc_md5_needed() {
                    let _ = c.set_up(false);
                }
            });
        });
    }

    /// The `brawlbackCrossplay` switch changed.
    pub fn enabled_changed(&self) {
        self.0.with(|c| {
            c.changed();
            c.reconcile();
        });
    }

    /// Resolves once no set-up is running (a cancelled one has let go of its files).
    pub async fn settled(&self) {
        let run = self.0.with(|c| c.st.set_up_run.as_ref().map(|(_, done)| done.clone()));
        if let Some(done) = run {
            done.await;
        }
    }

    /// Stops the running download or copy.
    pub fn cancel_job(&self) {
        self.0.with(|c| c.cancel_job());
    }

    /// Deletes Brawlback's Dolphin and the card. Not during a match.
    pub async fn remove(&self) -> Result<(), BrawlbackError> {
        let inner = &self.0;
        self.load().await;
        let run = inner.with(|c| {
            if c.st.match_run.is_some() {
                return Err(err("A Brawlback match is being played"));
            }
            c.cancel_job();
            Ok(c.st.set_up_run.as_ref().map(|(_, done)| done.clone()))
        })?;
        if let Some(done) = run {
            done.await;
        }
        inner.with(|c| c.drop_link("removed"));
        remove_all(&inner.files).await?;
        inner.with(|c| c.st.latest = None);
        read_disk(inner).await;
        inner.with(|c| c.changed());
        Ok(())
    }

    /// A newer release, looked up now and then (and installed when nothing is being played).
    pub async fn check_for_update(&self) {
        self.load().await;
        let run = self.0.with(|c| {
            let st = &*c.st;
            (st.session.is_some() && st.dolphin_complete && st.match_run.is_none() && st.queue == BrawlbackQueue::Idle && st.room.is_none() && st.game_job.is_none()).then(|| c.set_up(true))
        });
        if let Some(done) = run {
            done.await;
        }
    }

    // ---- the link ----

    /// True while Brawlback's Dolphin runs a match (or our game is closing for one).
    pub fn in_match(&self) -> bool {
        self.0.with(|c| c.st.current.is_some())
    }

    /// What our own Unranked 1v1 search is doing (from our matchmaking, through the social link).
    pub fn set_our_search(&self, search: OurSearch) {
        self.0.with(|c| {
            if search != c.st.our_search {
                c.st.our_search = search;
                c.start_head_start();
                c.reconcile();
            }
        });
    }

    /// Tests: the field alone, as the original's tests set `ourSearch` without its reconcile.
    #[doc(hidden)]
    pub fn set_our_search_field(&self, search: OurSearch) {
        self.0.with(|c| c.st.our_search = search);
    }

    // ---- rooms ----

    /// A page that lists Brawlback's rooms opened (true) or closed (false).
    pub fn watch_rooms(&self, watching: bool) {
        self.watch_rooms_value(ppo_common::js_value::JsValue::Bool(watching));
    }

    /// [`Self::watch_rooms`] with the page's value as it came: brawlback.ts keeps it as it is and
    /// compares the next one with `===` (an object or NaN is never the one before), and reads it as
    /// true or false where it is used.
    pub fn watch_rooms_value(&self, watching_as_given: ppo_common::js_value::JsValue) {
        let watching = ppo_common::js_payload::truthy(&watching_as_given);
        let changed = self.0.with(|c| {
            let same = watching_as_given.strict_equals(&c.st.watching_rooms_as_given)
                || (ppo_common::js_payload::is_bigint(&watching_as_given) && watching_as_given == c.st.watching_rooms_as_given);
            if same {
                return false;
            }
            c.st.watching_rooms_as_given = watching_as_given;
            c.st.watching_rooms = watching;
            true
        });
        if !changed {
            return;
        }
        let inner = self.0.clone();
        let load = self.load();
        tokio::spawn(async move {
            load.await;
            inner.with(|c| {
                if watching && !c.latest_is_fresh() {
                    // The page that lists the rooms shows an update before a room is picked.
                    c.look_for_latest();
                }
                c.reconcile();
                c.changed();
            });
        });
    }

    /// Joins a room. Its game's missing files are downloaded first. Resolves once the server put the
    /// player in it; rejects with the server's reason, or when its game can't be played here.
    pub async fn join_room(&self, id: &str, password: &str) -> Result<(), BrawlbackError> {
        let inner = &self.0;
        self.load().await;
        let run = inner.with(|c| {
            if c.st.current.is_some() {
                return Err(err("A Brawlback match is being played"));
            }
            if c.st.room.is_some() || c.st.joining.is_some() || c.st.game_job.is_some() {
                return Err(err("Already in a Brawlback room."));
            }
            Ok(c.st.set_up_run.as_ref().map(|(_, done)| done.clone()))
        })?;
        // An update of its Dolphin that is being installed finishes first: the match starts that Dolphin.
        if let Some(done) = run {
            done.await;
        }
        // And no room without Brawlback's latest release, looked up now.
        let look = inner.with(|c| (!c.latest_is_fresh() && c.st.session.is_some() && c.st.dolphin_complete).then(|| c.set_up(true)));
        if let Some(done) = look {
            done.await;
            if !inner.with(|c| c.latest_is_fresh()) {
                return Err(err("Could not check for a Brawlback update."));
            }
        }
        let Some((lobby, mut playable)) = inner.with(|c| c.st.rooms.as_ref().and_then(|rooms| rooms.iter().find(|r| r.id == id).cloned()).map(|lobby| {
            let playable = c.playable(&lobby.game);
            (lobby, playable)
        })) else {
            return Err(err("That room is gone."));
        };
        if playable == BrawlbackRoomPlayable::SetUp {
            return Err(err("Brawlback is not set up yet."));
        }
        if playable == BrawlbackRoomPlayable::Download {
            download_game(inner, &lobby.game).await?;
            playable = inner.with(|c| c.playable(&lobby.game));
        }
        let Some(installed) = inner.with(|c| c.st.game(&lobby.game).cloned()).filter(|_| playable == BrawlbackRoomPlayable::Yes) else {
            return Err(err("This launcher can't start that game."));
        };
        let controls = proposed_controls(inner, (inner.opts.netplay_user_folder)(), &lobby.game).await;
        let ask_message = {
            let mut m = Map::new();
            m.insert("action".into(), json!("game_lobby_join"));
            m.insert("lobby_id".into(), json!(id));
            m.insert("password".into(), json!(password));
            m.insert("input_delay_mode".into(), json!("safe"));
            if let Some(buffer) = buffer_proposal(inner) {
                m.insert("rollback_window_override".into(), num(buffer));
            }
            m.insert("frame_boundary".into(), num(installed.config.frame_boundary as f64));
            m.insert("controller_type".into(), json!(controls.controller_type.as_str()));
            if let Some(tag) = &controls.tag {
                m.insert("controller_tag".into(), json!(tag.controller_tag));
                m.insert("controller_profile".into(), json!(tag.controller_profile));
            }
            Value::Object(m)
        };
        let (tx, mut rx) = oneshot::channel();
        let mut asked = inner.with(|c| {
            c.st.joining = Some(Some(tx));
            // The link is there while the list shows; without it, it opens for the join.
            let asked = c.send(ask_message.clone());
            if !asked {
                c.reconcile();
            }
            asked
        });
        let deadline = tokio::time::sleep(std::time::Duration::from_millis(JOIN_TIMEOUT_MS));
        tokio::pin!(deadline);
        let mut waited = tokio::time::interval(std::time::Duration::from_millis(100));
        waited.tick().await;
        let answer: Result<(), String> = loop {
            tokio::select! {
                answer = &mut rx => break answer.unwrap_or_else(|_| Err("Brawlback's server did not answer.".into())),
                () = &mut deadline => break Err("Brawlback's server did not answer.".into()),
                _ = waited.tick(), if !asked => {
                    asked = inner.with(|c| c.st.connection == BrawlbackConnection::Online && c.send(ask_message.clone()));
                }
            }
        };
        if answer.is_ok() {
            let name = if lobby.name.is_empty() { id } else { &lobby.name };
            inner.log(&format!("Joined the Brawlback room {name} ({})", installed.config.name));
        }
        inner.with(|c| {
            c.st.joining = None;
            c.reconcile();
        });
        answer.map_err(BrawlbackError::Error)
    }

    /// Leaves the room the player is in.
    pub fn leave_room(&self) {
        self.0.with(|c| c.leave_room());
    }

    /// The launcher is quitting.
    pub fn dispose(&self) {
        self.0.with(|c| {
            c.cancel_job();
            if let Some(abort) = &c.st.sign_in {
                abort.abort();
            }
            if let Some(run) = c.st.match_run.clone() {
                c.fx.push(Fx::Call(Box::new(move || run.stop())));
            }
            if let Some(listener) = c.st.sign_in_listener.take() {
                listener.close();
            }
            c.clear_timer(Slot::LatestRetry);
            c.clear_timer(Slot::HeadStart);
            c.drop_link("quitting");
            c.st.disposed = true;
        });
    }
}

/// `process.arch`.
pub fn this_arch() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "ia32"
    } else {
        "other"
    }
}
