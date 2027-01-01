//! The ENet event loop around [`Engine`].
//!
//! One thread owns the ENet host and the engine (design 2.3: single-threaded
//! loop, all queue state in memory). Account lookups go to a tokio task over a
//! bounded channel and come back as [`Input::UserFetched`], so a slow database
//! never blocks the loop; a full queue refuses the ticket instead of growing.
//!
//! Chat identity keys and chat reports go to the database the same way as match records: a task
//! per write on the runtime, never waited for. A report's signatures are checked there (against
//! the reported account's identity keys), off the loop.
//!
//! The loop also publishes the engine's status (the online count and the public rooms) twice a
//! second for a small HTTP listener on a local address (`MM_STATUS_LISTEN`, `GET /status`), which
//! accounts reads to serve the launcher's `GET /v1/rooms`. The same listener serves the live games
//! to accounts (`GET /live/{stream}`, `docs/spectate-protocol.md` §2): mm keeps the uploaded
//! chunks ([`crate::live::LiveStore`]) and each spectator's stream reads them from there.
//!
//! With `MM_LISTEN6`, the loop also reads the games' IPv6 probes (`common::probe6`) from an IPv6
//! socket of its own: each is noted ([`Input::Ipv6Probe`]) before it is answered, so a game that
//! has its answer knows mm has its address.
//!
//! The ENet socket also answers the port checks (`common::port_check`, [`crate::port_check`]).
//!
//! Stopped by a signal (`main`: every deploy restarts mm), the loop saves the rooms to the database
//! on its way out, and the next mm puts them back before it takes any connection
//! (`crate::rooms`, bug report #178).

use std::collections::HashMap;
use std::future::Future;
use std::net::{SocketAddr, SocketAddrV6};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Arc, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use common::db;
use common::playkey::PlayKeySecret;
use common::proto::{MM_CHANNEL, MM_CHANNEL_COUNT};
use common::rooms::MmStatus;
use rusty_enet::{EventNoRef, Host, HostSettings, Packet, PeerID};
use sqlx::PgPool;
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc as tk_mpsc, Semaphore};
use uuid::Uuid;

use crate::chat::{report_row, ChatReportRecord};
use crate::engine::{ConnId, Engine, EngineConfig, FetchResult, Input, MatchRecord, Output, RTT_EVERY};
use crate::games::Games;
use crate::live::{Cursor, LiveStore};
use crate::port_check::MmSocket;
use crate::versions::App;

const TICK: Duration = Duration::from_millis(100);
const IDLE_SLEEP: Duration = Duration::from_millis(2);
/// How long the server waits before carrying out its own disconnect of a client (after a match or
/// a refusal). Slippi's client disconnects itself as soon as it has the answer and then waits up
/// to 3 s for the server to acknowledge before it binds its P2P port. When the server disconnected
/// at the same moment the two disconnects crossed and the client's was sometimes never answered,
/// which cost that client 3 s of its 8 s P2P connect window. Waiting a moment lets the client go
/// first; a client that does not is still disconnected.
const DISCONNECT_GRACE: Duration = Duration::from_secs(1);
/// Account lookups waiting for the database worker. When the queue is full the ticket is refused
/// ("temporarily unavailable") instead of the queue growing without bound.
const FETCH_QUEUE: usize = 256;
/// Account lookups running at once. The pool has 5 connections; the rest wait for one (up to the
/// lookup timeout), and further lookups wait in [`FETCH_QUEUE`].
const MAX_FETCHES_IN_FLIGHT: usize = 16;
/// How often the status snapshot for the launcher is refreshed.
const STATUS_INTERVAL: Duration = Duration::from_millis(500);

/// The latest status snapshot, shared with the status listener.
pub type SharedStatus = Arc<RwLock<MmStatus>>;

struct FetchJob {
    conn: ConnId,
    seq: u64,
    uid: Uuid,
}

type Fetched = (ConnId, u64, FetchResult);
/// A room's ruleset lookup and its answer (code and ruleset; `None`: no such ruleset, or none
/// remembered).
type RulesetFetched = (crate::engine::RulesetFetch, Result<Option<(String, common::rules::Ruleset)>, String>);
type RulesetListFetched = (ConnId, Result<Vec<common::rooms::RulesetEntry>, String>);

/// A running mm server. Dropping it stops the loop.
pub struct MmHandle {
    pub addr: SocketAddr,
    /// Where the IPv6 probes are read (None without `MM_LISTEN6`).
    pub addr6: Option<SocketAddr>,
    /// Where the status listener answers `GET /status` (None when it is off).
    pub status_addr: Option<SocketAddr>,
    stop: Arc<AtomicBool>,
    keep_rooms: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    status_task: Option<tokio::task::JoinHandle<()>>,
}

impl MmHandle {
    /// True while the event loop thread is alive (it never exits on bad input).
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    /// Stops the loop from another thread (a signal), the rooms saved for the next mm.
    pub fn stop_switch(&self) -> StopSwitch {
        StopSwitch { stop: self.stop.clone(), keep_rooms: self.keep_rooms.clone() }
    }

    fn shutdown(&mut self) {
        if let Some(t) = self.status_task.take() {
            t.abort();
        }
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    /// Blocks until the loop exits (used by `main`).
    pub fn join(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// [`MmHandle::stop_switch`].
#[derive(Clone)]
pub struct StopSwitch {
    stop: Arc<AtomicBool>,
    keep_rooms: Arc<AtomicBool>,
}

impl StopSwitch {
    /// The loop ends and saves the rooms on its way out (a deploy's restart): the next mm on the
    /// same database puts them back. A plain [`MmHandle::stop`] (tests) saves nothing.
    pub fn stop_keeping_rooms(&self) {
        self.keep_rooms.store(true, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl Drop for MmHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Binds `listen` and starts the loop on its own thread. The database worker and the status
/// listener (on `status_listen`, if given) run on `rt`.
#[allow(clippy::too_many_arguments)]
pub fn start(
    listen: SocketAddr,
    status_listen: Option<SocketAddr>,
    max_peers: usize,
    engine_cfg: EngineConfig,
    secret: PlayKeySecret,
    pool: PgPool,
    rt: tokio::runtime::Handle,
) -> anyhow::Result<MmHandle> {
    start_with_ipv6(listen, None, status_listen, max_peers, engine_cfg, secret, pool, rt)
}

/// [`start`] with the IPv6 probe listener on `listen6` (`MM_LISTEN6`).
#[allow(clippy::too_many_arguments)]
pub fn start_with_ipv6(
    listen: SocketAddr,
    listen6: Option<SocketAddr>,
    status_listen: Option<SocketAddr>,
    max_peers: usize,
    engine_cfg: EngineConfig,
    secret: PlayKeySecret,
    pool: PgPool,
    rt: tokio::runtime::Handle,
) -> anyhow::Result<MmHandle> {
    let probe6 = listen6.map(Probe6::bind).transpose()?;
    let addr6 = probe6.as_ref().map(|p| p.socket.local_addr()).transpose()?;
    if let Some(a) = addr6 {
        tracing::info!("mm IPv6 probes on udp://{a}");
    }
    let socket = MmSocket::bind(listen)?;
    let addr = socket.local_addr()?;
    let host = Host::new(
        socket,
        HostSettings { peer_limit: max_peers.max(1), channel_limit: MM_CHANNEL_COUNT, ..Default::default() },
    )
    .map_err(|e| anyhow::anyhow!("creating ENet host: {e:?}"))?;

    let (job_tx, job_rx) = tk_mpsc::channel::<FetchJob>(FETCH_QUEUE);
    let (done_tx, done_rx) = std_mpsc::channel::<Fetched>();
    let (rulesets_tx, rulesets_rx) = std_mpsc::channel::<RulesetFetched>();
    let (wii_tx, wii_rx) = std_mpsc::channel::<(ConnId, crate::wii_signin::Step)>();
    let (calls_tx, calls_rx) = std_mpsc::channel::<crate::account_calls::Answer>();
    let accounts_url = engine_cfg.accounts_url.clone();
    let (lists_tx, lists_rx) = std_mpsc::channel::<RulesetListFetched>();
    let (accounts_tx, accounts_rx) = std_mpsc::channel::<Vec<db::MmUser>>();
    rt.spawn(watch_accounts(pool.clone(), accounts_tx));
    let (pairs_tx, pairs_rx) = std_mpsc::channel::<Vec<db::SearchPair>>();
    rt.spawn(watch_search_pairs(pool.clone(), pairs_tx));
    let (restored_tx, restored_rx) = std_mpsc::channel::<Vec<db::RecentMatch>>();
    rt.spawn(restore_matches(pool.clone(), engine_cfg.live.match_ttl, restored_tx));
    let (emissary_tx, emissary_rx) = std_mpsc::channel::<crate::versions::EmissaryRelease>();
    if let Some(url) = engine_cfg.emissary_release_url.clone() {
        rt.spawn(watch_emissary_release(url, emissary_tx));
    }
    let (apps_tx, apps_rx) = std_mpsc::channel::<(&'static str, String)>();
    for app in crate::versions::APPS {
        if let Some(url) = engine_cfg.app_releases_urls.get(app.platform) {
            rt.spawn(watch_app_release(app, url.clone(), apps_tx.clone()));
        }
    }
    // The games table mm plays, as the status listener's `GET /games` gives it.
    let games_json: SharedGamesJson = Arc::new(RwLock::new(engine_cfg.games.json()));
    let (games_tx, games_rx) = std_mpsc::channel::<Games>();
    if engine_cfg.published_games {
        let (built_in, every) = (engine_cfg.games.clone(), engine_cfg.published_games_poll);
        rt.spawn(watch_published_games(pool.clone(), built_in, every, games_tx, games_json.clone()));
    }
    let (rooms_tx, rooms_rx) = std_mpsc::channel::<Option<serde_json::Value>>();
    let (invites_tx, invites_rx) = std_mpsc::channel::<RoomInvite>();
    rt.spawn(take_saved_rooms(pool.clone(), rooms_tx));
    let fetch_pool = pool.clone();
    rt.spawn(fetch_worker(
        move |uid| fetch_user(fetch_pool.clone(), uid),
        job_rx,
        done_tx.clone(),
        MAX_FETCHES_IN_FLIGHT,
    ));

    let status: SharedStatus = Arc::new(RwLock::new(MmStatus::default()));
    let (tournaments_tx, tournaments_rx) = std_mpsc::channel::<Vec<common::rooms::TournamentRoomSpec>>();
    let (tournament_mods_tx, tournament_mods_rx) = std_mpsc::channel::<Vec<common::rooms::TournamentModRoomSpec>>();
    let engine = Engine::new(engine_cfg, secret);
    let live = engine.live_store();
    let (status_addr, status_task) = match status_listen {
        Some(l) => {
            let listener = std::net::TcpListener::bind(l)?;
            listener.set_nonblocking(true)?;
            let status_addr = listener.local_addr()?;
            let _guard = rt.enter();
            let listener = tokio::net::TcpListener::from_std(listener)?;
            let task = rt.spawn(serve_status(listener, status.clone(), live, invites_tx, games_json, tournaments_tx, tournament_mods_tx));
            tracing::info!("mm status on http://{status_addr}/status");
            (Some(status_addr), Some(task))
        }
        None => (None, None),
    };

    let stop = Arc::new(AtomicBool::new(false));
    let keep_rooms = Arc::new(AtomicBool::new(false));
    let (stop2, keep_rooms2) = (stop.clone(), keep_rooms.clone());
    let db = Db {
        fetches: job_tx,
        fetched: done_tx,
        rulesets: rulesets_tx,
        ruleset_lists: lists_tx,
        wii_signins: wii_tx,
        account_calls: calls_tx,
        accounts: (crate::account_calls::client(), accounts_url),
        pool,
        rt,
    };
    let thread = std::thread::Builder::new().name("mm-enet".into()).spawn(move || {
        let inputs = LoopInputs {
            wii_signins: wii_rx,
            account_calls: calls_rx,
            done: done_rx,
            rulesets: rulesets_rx,
            ruleset_lists: lists_rx,
            accounts: accounts_rx,
            search_pairs: pairs_rx,
            restored: restored_rx,
            saved_rooms: rooms_rx,
            tournaments: tournaments_rx,
            tournament_mods: tournament_mods_rx,
            emissary_release: emissary_rx,
            app_releases: apps_rx,
            room_invites: invites_rx,
            games: games_rx,
        };
        event_loop(host, probe6, engine, db, inputs, stop2, keep_rooms2, status)
    })?;
    tracing::info!("mm listening on udp://{addr}");
    Ok(MmHandle { addr, addr6, status_addr, stop, keep_rooms, thread: Some(thread), status_task })
}

/// `POST /room-invite` (accounts): a launcher invite to a P+ room was accepted.
#[derive(Debug, serde::Deserialize)]
struct RoomInvite {
    code: String,
    uid: uuid::Uuid,
}

/// `GET /status`: the latest snapshot as JSON ([`MmStatus`]). `GET /games`: the games table mm
/// plays (its file as read), which accounts serves launchers. `GET /live/{stream}`: a live
/// stream for accounts. `POST /room-invite {code, uid}`: accounts tells mm that `uid` accepted a
/// launcher invite to the P+ room `code`, which lets them into it while it is invite only
/// (`docs/design/rooms.md` §1.5); 204 once the loop has it queued. `PUT /tournament-rooms`: the
/// rooms accounts wants kept for tournaments' sets, the whole list
/// ([`common::rooms::TournamentRoomSpec`]); what became of them is in the next snapshots. Local
/// only: accounts reads them and serves launchers.
async fn serve_status(
    listener: tokio::net::TcpListener,
    status: SharedStatus,
    live: Arc<LiveStore>,
    invites: std_mpsc::Sender<RoomInvite>,
    games_json: SharedGamesJson,
    tournaments: std_mpsc::Sender<Vec<common::rooms::TournamentRoomSpec>>,
    tournament_mods: std_mpsc::Sender<Vec<common::rooms::TournamentModRoomSpec>>,
) {
    use axum::routing::{get, post, put};
    let app = axum::Router::new()
        // The Other Games rooms tournaments' sets may be played in, the whole list too.
        .route(
            "/tournament-mod-rooms",
            put(move |axum::Json(specs): axum::Json<Vec<common::rooms::TournamentModRoomSpec>>| {
                let sent = tournament_mods.send(specs);
                async move {
                    match sent {
                        Ok(()) => axum::http::StatusCode::NO_CONTENT,
                        Err(_) => axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    }
                }
            }),
        )
        .route(
            "/tournament-rooms",
            put(move |axum::Json(specs): axum::Json<Vec<common::rooms::TournamentRoomSpec>>| {
                let sent = tournaments.send(specs);
                async move {
                    match sent {
                        Ok(()) => axum::http::StatusCode::NO_CONTENT,
                        Err(_) => axum::http::StatusCode::SERVICE_UNAVAILABLE,
                    }
                }
            }),
        )
        .route(
            "/games",
            get(move || {
                let body = games_json.read().unwrap_or_else(|e| e.into_inner()).to_string();
                async move { ([(axum::http::header::CONTENT_TYPE, "application/json")], body) }
            }),
        )
        .route(
            "/room-invite",
            post(move |axum::Json(invite): axum::Json<RoomInvite>| {
                let sent = invites.send(invite).is_ok();
                async move {
                    if sent {
                        axum::http::StatusCode::NO_CONTENT
                    } else {
                        axum::http::StatusCode::SERVICE_UNAVAILABLE
                    }
                }
            }),
        )
        .route(
            "/status",
            get(move || {
                let status = status.clone();
                async move {
                    let snapshot = status.read().map(|s| s.clone()).unwrap_or_default();
                    axum::Json(snapshot)
                }
            }),
        )
        .route("/live/{stream}", get(serve_live))
        .with_state(live);
    if let Err(e) = axum::serve(listener, app).await {
        tracing::error!("status listener stopped: {e}");
    }
}

#[derive(Debug, serde::Deserialize)]
struct LiveQuery {
    /// The game's place in the stream (1-based) to start from.
    game: Option<u32>,
    /// Its first chunk to send; above 0 the game's `game` line is not sent again.
    chunk: Option<u32>,
}

/// How often an idle live stream gets an empty line (accounts passes a ping on).
const LIVE_KEEPALIVE: Duration = Duration::from_secs(15);

/// `GET /live/{stream}?game=&chunk=`: newline-delimited JSON ([`common::spectate::LiveLine`]) from
/// there on, as chunks come, until the stream is over (or gone). 404 for an unknown stream.
async fn serve_live(
    axum::extract::State(store): axum::extract::State<Arc<LiveStore>>,
    axum::extract::Path(id): axum::extract::Path<String>,
    axum::extract::Query(q): axum::extract::Query<LiveQuery>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(mut changed) = store.subscribe(&id) else {
        return (axum::http::StatusCode::NOT_FOUND, "no such stream").into_response();
    };
    let chunk = q.chunk.unwrap_or(0) as usize;
    let mut cursor = Cursor { game: q.game.unwrap_or(1).saturating_sub(1) as usize, chunk, announced: chunk > 0 };
    let (tx, rx) = tk_mpsc::channel::<String>(64);
    tokio::spawn(async move {
        loop {
            let Some((lines, done)) = store.read(&id, &mut cursor) else { return };
            for l in lines {
                let mut s = serde_json::to_string(&l).expect("live lines serialize");
                s.push('\n');
                if tx.send(s).await.is_err() {
                    return;
                }
            }
            if done {
                return;
            }
            tokio::select! {
                r = changed.changed() => if r.is_err() { return },
                () = tokio::time::sleep(LIVE_KEEPALIVE) => {
                    if tx.send("\n".into()).await.is_err() {
                        return;
                    }
                }
            }
        }
    });
    let body = axum::body::Body::from_stream(LineStream(rx));
    ([(axum::http::header::CONTENT_TYPE, "application/x-ndjson")], body).into_response()
}

struct LineStream(tk_mpsc::Receiver<String>);

impl futures_core::Stream for LineStream {
    type Item = Result<String, std::convert::Infallible>;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx).map(|l| l.map(Ok))
    }
}

/// Runs account lookups from `jobs`, at most `max_in_flight` at once. While all slots are busy it
/// stops taking jobs, so the bounded channel fills and [`queue_fetch`] refuses further tickets.
async fn fetch_worker<F, Fut>(
    fetch: F,
    mut jobs: tk_mpsc::Receiver<FetchJob>,
    done: std_mpsc::Sender<Fetched>,
    max_in_flight: usize,
) where
    F: Fn(Uuid) -> Fut,
    Fut: Future<Output = FetchResult> + Send + 'static,
{
    let slots = Arc::new(Semaphore::new(max_in_flight.max(1)));
    while let Some(job) = jobs.recv().await {
        let Ok(slot) = slots.clone().acquire_owned().await else { break };
        let lookup = fetch(job.uid);
        let done = done.clone();
        tokio::spawn(async move {
            let result = lookup.await;
            drop(slot);
            let _ = done.send((job.conn, job.seq, result));
        });
    }
}

async fn fetch_user(pool: PgPool, uid: Uuid) -> FetchResult {
    match tokio::time::timeout(Duration::from_secs(3), db::fetch_mm_user(&pool, uid)).await {
        Ok(Ok(Some(u))) => FetchResult::Found(u),
        Ok(Ok(None)) => FetchResult::NotFound,
        Ok(Err(e)) => FetchResult::Error(e.to_string()),
        Err(_) => FetchResult::Error("account lookup timed out".into()),
    }
}

/// Hands an account lookup to the worker, or answers it at once with an error when the queue is
/// full (the engine then refuses the ticket as "temporarily unavailable").
fn queue_fetch(jobs: &tk_mpsc::Sender<FetchJob>, done: &std_mpsc::Sender<Fetched>, job: FetchJob) {
    let (job, why) = match jobs.try_send(job) {
        Ok(()) => return,
        Err(TrySendError::Full(job)) => (job, "account lookup queue full"),
        Err(TrySendError::Closed(job)) => (job, "account lookup worker stopped"),
    };
    tracing::warn!(conn = job.conn, "{why}");
    let _ = done.send((job.conn, job.seq, FetchResult::Error(why.into())));
}

/// A room's ruleset: the code's (made the account's remembered one when `remember`), or with no
/// code the account's remembered one (`remember`: forget it, P+'s default). Hidden rulesets play
/// by their code (room-rules.md §2). The remembered ruleset is one of the room's build of the game
/// (`RulesetFetch::game`): another build's is not made it, not taken for the room, and not
/// forgotten from a room of this build.
async fn fetch_room_ruleset(
    pool: &PgPool,
    f: &crate::engine::RulesetFetch,
) -> Result<Option<(String, common::rules::Ruleset)>, String> {
    let work = async {
        match &f.code {
            Some(code) => {
                let found = db::fetch_ruleset(pool, code).await?;
                if found.as_ref().is_some_and(|p| p.ruleset.game == f.game) && f.remember {
                    db::set_remembered_ruleset(pool, f.uid, Some(code)).await?;
                }
                Ok::<_, sqlx::Error>(found.map(|p| (p.code, p.ruleset)))
            }
            None => {
                let remembered = db::remembered_ruleset(pool, f.uid).await?.filter(|p| p.ruleset.game == f.game);
                if f.remember {
                    if remembered.is_some() {
                        db::set_remembered_ruleset(pool, f.uid, None).await?;
                    }
                    return Ok(None);
                }
                Ok(remembered.map(|p| (p.code, p.ruleset)))
            }
        }
    };
    match tokio::time::timeout(Duration::from_secs(3), work).await {
        Ok(Ok(r)) => Ok(r),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("ruleset lookup timed out".into()),
    }
}

/// A player's rulesets for the game's Ruleset line: the recent ones (newest first), then their own
/// published ones that are not hidden, each once, at most `RULESET_LIST_MAX`; only those of the
/// room's build `game` whose stages its stage select `stages` has (a room plays no other:
/// `RoomBook::apply_ruleset`).
async fn fetch_ruleset_list(
    pool: &PgPool,
    uid: Uuid,
    game: &str,
    stages: &[u16],
) -> Result<Vec<common::rooms::RulesetEntry>, String> {
    let work = async {
        let mut out: Vec<common::rooms::RulesetEntry> = Vec::new();
        let recent = db::recent_rulesets(pool, uid).await?;
        let own = db::fetch_rulesets_where(pool, "WHERE r.owner = $1 AND NOT r.hidden ORDER BY r.created_at DESC", uid)
            .await?;
        for p in recent.into_iter().map(|(p, _)| p).chain(own) {
            if out.len() >= common::rooms::RULESET_LIST_MAX
                || out.iter().any(|e| e.code == p.code)
                || p.ruleset.game != game
                || crate::rooms::stage_outside(&p.ruleset, stages).is_some()
            {
                continue;
            }
            out.push(common::rooms::RulesetEntry {
                code: p.code,
                name: p.ruleset.name.clone(),
                version: p.ruleset.version,
                by: p.ruleset.by.clone(),
                best_of: p.ruleset.best_of,
            });
        }
        Ok::<_, sqlx::Error>(out)
    };
    match tokio::time::timeout(Duration::from_secs(3), work).await {
        Ok(Ok(r)) => Ok(r),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("ruleset list timed out".into()),
    }
}

/// Reads the accounts that changed every [`db::ACCOUNT_POLL`] and hands them to the loop
/// ([`Input::AccountsChanged`]): `pp-admin` bans, renames and mutes write only the database. Ends
/// when the loop has gone.
async fn watch_accounts(pool: PgPool, changed: std_mpsc::Sender<Vec<db::MmUser>>) {
    let mut since = Utc::now() - db::ACCOUNT_POLL_OVERLAP;
    let mut every = tokio::time::interval(db::ACCOUNT_POLL);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        every.tick().await;
        match tokio::time::timeout(Duration::from_secs(10), db::changed_users(&pool, since)).await {
            Ok(Ok((users, now))) => {
                since = now - db::ACCOUNT_POLL_OVERLAP;
                if !users.is_empty() && changed.send(users).is_err() {
                    return;
                }
            }
            Ok(Err(e)) => tracing::warn!("reading changed accounts failed: {e}"),
            Err(_) => tracing::warn!("reading changed accounts timed out"),
        }
    }
}

/// The games table mm plays, as JSON (`GET /games`).
type SharedGamesJson = Arc<RwLock<Arc<str>>>;

/// Reads the published games tables at once and every `every` ([`db::GAMES_TABLE_POLL`])
/// (`migrations/0063_games_tables.sql`, `pp-admin games publish`) and hands the loop the table to play when it is not
/// the one played ([`Input::GamesTable`]), so a new release of a mod plays with no deploy (docs/design/mod-releases.md
/// section 11). Ends when the loop has gone.
async fn watch_published_games(
    pool: PgPool,
    built_in: Games,
    every: Duration,
    send: std_mpsc::Sender<Games>,
    json: SharedGamesJson,
) {
    let mut playing = built_in.json();
    // The last table refused, by version: warned about once.
    let mut refused: Option<i64> = None;
    let mut every = tokio::time::interval(every);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        every.tick().await;
        let latest = match tokio::time::timeout(Duration::from_secs(10), db::latest_games_table(&pool)).await {
            Ok(Ok(latest)) => latest,
            Ok(Err(e)) => {
                tracing::warn!("reading the published games tables failed: {e}");
                continue;
            }
            Err(_) => {
                tracing::warn!("reading the published games tables timed out");
                continue;
            }
        };
        let version = latest.as_ref().map(|(v, _)| *v);
        let table = match games_table_to_play(&built_in, latest) {
            Ok(table) => table,
            Err(e) => {
                if refused != version {
                    tracing::error!("published games table {version:?} refused, the one played stays: {e:#}");
                    refused = version;
                }
                continue;
            }
        };
        if table.json() == playing {
            continue;
        }
        tracing::info!(version = table.version(), "games table: a new one to play");
        playing = table.json();
        *json.write().unwrap_or_else(|e| e.into_inner()) = playing.clone();
        if send.send(table).is_err() {
            return;
        }
    }
}

/// The table to play: the published one of the highest version (`latest`) when it is newer than the built-in one (a
/// deploy of a newer `config/games.json` wins), else the built-in one. Err: the published one is newer but mm can't
/// play it.
fn games_table_to_play(built_in: &Games, latest: Option<(i64, String)>) -> anyhow::Result<Games> {
    match latest {
        Some((version, body)) if version > 0 && version as u64 > built_in.version() => {
            let table = Games::parse(&body)?;
            anyhow::ensure!(table.version() == version as u64, "its file says version {}", table.version());
            Ok(table)
        }
        _ => Ok(built_in.clone()),
    }
}

/// The pairs of launcher searches accounts made (`migrations/0057_search_pairs.sql`), read every second
/// ([`Input::SearchPairs`]): mm pairs the two players' searches of that game with each other first. Each pair is sent
/// once as it holds, and once more if it ends early; a restarted mm reads only the pairs still in their hold (for
/// what is left of it), never older ones.
async fn watch_search_pairs(pool: PgPool, found: std_mpsc::Sender<Vec<db::SearchPair>>) {
    // Each pair sent, and whether its end was.
    let mut sent: HashMap<i64, bool> = HashMap::new();
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        every.tick().await;
        match tokio::time::timeout(Duration::from_secs(10), db::search_pairs_holding(&pool)).await {
            Ok(Ok(pairs)) => {
                let news = news_of_search_pairs(&mut sent, pairs);
                if !news.is_empty() && found.send(news).is_err() {
                    return;
                }
            }
            Ok(Err(e)) => tracing::warn!("reading search pairs failed: {e}"),
            Err(_) => tracing::warn!("reading search pairs timed out"),
        }
    }
}

/// What a read of the holding pairs tells mm that it was not told yet: pairs it never had (ended ones only if it
/// had them), and the ends of those it had. `sent` keeps only the pairs read now.
fn news_of_search_pairs(sent: &mut HashMap<i64, bool>, pairs: Vec<db::SearchPair>) -> Vec<db::SearchPair> {
    let mut news = Vec::new();
    let mut now_sent = HashMap::new();
    for p in pairs {
        let new = match sent.get(&p.id) {
            None => !p.ended,
            Some(was_ended) => p.ended && !was_ended,
        };
        now_sent.insert(p.id, p.ended);
        if new {
            news.push(p);
        }
    }
    *sent = now_sent;
    news
}

/// Match records are not queued with the lookups: they need two verified, rate-limited accounts,
/// and must not be lost when the lookup queue is full.
async fn record_match(pool: PgPool, m: MatchRecord) {
    let stages: Vec<i16> = m.stages.iter().map(|s| *s as i16).collect();
    if m.mode == common::proto::Mode::Twos {
        let pairs: Vec<i16> = m.pairs.iter().take(m.players.len()).map(|p| i16::from(*p)).collect();
        if let Err(e) = db::insert_twos_match(&pool, &m.match_id, &m.players, m.host, &stages, &m.region, &pairs).await {
            tracing::error!(match_id = %m.match_id, "recording 2v2 match failed: {e}");
        }
        return;
    }
    if let Err(e) = db::insert_match_of(
        &pool,
        &m.match_id,
        m.mode.as_u8() as i16,
        &m.players,
        m.host,
        &stages,
        &m.region,
        m.room.as_ref(),
        &m.game,
        &m.ladder,
    )
    .await
    {
        tracing::error!(match_id = %m.match_id, "recording match failed: {e}");
    }
}

/// Reads back the matches of the last `within` once, when mm starts (`Input::MatchesRestored`): a
/// restart forgot the sets under way. accounts, restarted with mm by a deploy, may still be
/// running the migration that grants mm the columns, so a failure is tried again for a minute.
async fn restore_matches(pool: PgPool, within: Duration, done: std_mpsc::Sender<Vec<db::RecentMatch>>) {
    for attempt in 1..=RESTORE_ATTEMPTS {
        match db::recent_matches(&pool, within).await {
            Ok(rows) => {
                let _ = done.send(rows);
                return;
            }
            Err(e) if attempt < RESTORE_ATTEMPTS => {
                tracing::warn!(attempt, "reading back recent matches failed (trying again): {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Err(e) => tracing::error!("reading back recent matches failed: {e}"),
        }
    }
}

/// [`restore_matches`] tries this many times, a second apart.
const RESTORE_ATTEMPTS: u32 = 60;

/// Rooms saved longer ago than this are not put back (mm was down for a while: their games have
/// long left them).
const SAVED_ROOMS_WITHIN: Duration = Duration::from_secs(300);
/// The loop waits this long at most for the saved rooms before it takes connections: a game that
/// joins its room again before the rooms are back would find no room. accounts, restarted with mm,
/// may still be creating the table (the first deploy), so a failure is tried again meanwhile.
const SAVED_ROOMS_WAIT: Duration = Duration::from_secs(8);

/// Takes the rooms the last mm saved ([`db::take_saved_rooms`]) once, when mm starts. `None`: none
/// (or they could not be read).
async fn take_saved_rooms(pool: PgPool, done: std_mpsc::Sender<Option<serde_json::Value>>) {
    let until = Instant::now() + SAVED_ROOMS_WAIT - Duration::from_secs(1);
    loop {
        match db::take_saved_rooms(&pool, SAVED_ROOMS_WITHIN).await {
            Ok(rooms) => {
                let _ = done.send(rooms);
                return;
            }
            Err(e) if Instant::now() < until => {
                tracing::warn!("reading the saved rooms failed (trying again): {e}");
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            Err(e) => {
                tracing::error!("reading the saved rooms failed: {e}");
                let _ = done.send(None);
                return;
            }
        }
    }
}

/// Records a chat identity key (best effort, like a match).
async fn record_chat_key(pool: PgPool, uid: Uuid, key: [u8; 32]) {
    if let Err(e) = db::record_chat_key(&pool, uid, &key).await {
        tracing::error!(%uid, "recording chat key failed: {e}");
    }
}

/// What mm saw of a Ranked set (best effort, like a match): accounts checks a game only one
/// player reported against it.
async fn record_ranked_presence(
    pool: PgPool,
    match_id: String,
    uid: Uuid,
    online: bool,
    stalled_since: Option<DateTime<Utc>>,
    at: DateTime<Utc>,
) {
    if let Err(e) = db::record_ranked_presence(&pool, &match_id, uid, online, stalled_since, at).await {
        tracing::error!(match_id, %uid, "recording ranked presence failed: {e}");
    }
}

async fn record_ranked_game_result(
    pool: PgPool,
    match_id: String,
    game_index: u32,
    uid: Uuid,
    winner: Option<Uuid>,
    end_method: String,
) {
    if let Err(e) = db::record_ranked_game_result(&pool, &match_id, game_index, uid, winner, &end_method).await {
        tracing::error!(match_id, game_index, %uid, "recording a ranked game result failed: {e}");
    }
}

async fn record_speed_report(pool: PgPool, r: Box<db::SpeedReportRecord>) {
    if let Err(e) = db::record_speed_report(&pool, &r).await {
        tracing::error!(match_id = r.match_id, uid = %r.uid, "recording a speed report failed: {e}");
    }
}

async fn record_speed_check(pool: PgPool, r: Box<db::SpeedCheckRecord>) {
    if let Err(e) = db::record_speed_check(&pool, &r).await {
        tracing::error!(uid = %r.uid, "recording a speed check failed: {e}");
    }
}

async fn record_queue_search(pool: PgPool, r: db::QueueSearchRecord) {
    if let Err(e) = db::record_queue_search(&pool, &r).await {
        tracing::error!(uid = %r.uid, mode = r.mode, "recording a queue search failed: {e}");
    }
}

async fn count_ruleset_game(pool: PgPool, code: String) {
    if let Err(e) = db::count_ruleset_game(&pool, &code).await {
        tracing::error!(%code, "counting a ruleset game failed: {e}");
    }
}

/// Stores a chat report: each message's signature is checked against the reported account's
/// identity keys (on a blocking thread: up to 20 messages × 20 keys), the texts are cleaned.
async fn store_chat_report(pool: PgPool, r: ChatReportRecord) {
    let keys = match db::fetch_chat_keys(&pool, r.reported).await {
        Ok(k) => k,
        Err(e) => {
            // Stored anyway, with nothing verified: the report is not lost.
            tracing::error!(reported = %r.reported, "reading chat keys failed: {e}");
            Vec::new()
        }
    };
    let row = match tokio::task::spawn_blocking(move || report_row(&r, &keys)).await {
        Ok(row) => row,
        Err(e) => return tracing::error!("checking a chat report failed: {e}"),
    };
    tracing::info!(reported = %row.reported, verified = row.verified, total = row.total, "chat report stored");
    if let Err(e) = db::insert_chat_report(&pool, &row).await {
        tracing::error!(reported = %row.reported, "storing chat report failed: {e}");
    }
}

/// The event loop's way to the database.
struct Db {
    fetches: tk_mpsc::Sender<FetchJob>,
    /// Where lookup results come back; also used to refuse a lookup when the queue is full.
    fetched: std_mpsc::Sender<Fetched>,
    /// Where a room's ruleset lookups come back.
    rulesets: std_mpsc::Sender<RulesetFetched>,
    /// Where ruleset lists come back.
    ruleset_lists: std_mpsc::Sender<RulesetListFetched>,
    /// Where Wiis' sign-ins come back.
    wii_signins: std_mpsc::Sender<(ConnId, crate::wii_signin::Step)>,
    /// Where accounts' answers to consoles come back, and how it is asked.
    account_calls: std_mpsc::Sender<crate::account_calls::Answer>,
    accounts: (reqwest::Client, String),
    pool: PgPool,
    rt: tokio::runtime::Handle,
}

struct Loop {
    host: Host<MmSocket>,
    engine: Engine,
    db: Db,
    peer_conn: HashMap<PeerID, ConnId>,
    conn_peer: HashMap<ConnId, PeerID>,
    next_conn: ConnId,
    /// Server-initiated disconnects waiting for DISCONNECT_GRACE.
    pending_disconnects: Vec<(ConnId, Instant)>,
    /// The Wiis on their sign-in screen: dropping one ends its task and its code.
    wii_signins: HashMap<ConnId, tokio::sync::oneshot::Sender<()>>,
}

impl Loop {
    fn feed(&mut self, input: Input) {
        let outputs = self.engine.handle(Instant::now(), Utc::now(), input);
        for o in outputs {
            self.apply(o);
        }
    }

    fn apply(&mut self, o: Output) {
        match o {
            Output::Send { conn, json } => {
                if let Some(pid) = self.conn_peer.get(&conn) {
                    let packet = Packet::reliable(json.as_bytes());
                    if let Err(e) = self.host.peer_mut(*pid).send(MM_CHANNEL, &packet) {
                        tracing::warn!(conn, "send failed: {e:?}");
                    }
                }
            }
            Output::SendData { conn, channel, data } => {
                if let Some(pid) = self.conn_peer.get(&conn) {
                    if let Err(e) = self.host.peer_mut(*pid).send(channel, &Packet::reliable(&data[..])) {
                        tracing::warn!(conn, "send failed: {e:?}");
                    }
                }
            }
            Output::Disconnect { conn } => {
                if self.conn_peer.contains_key(&conn) && !self.pending_disconnects.iter().any(|(c, _)| *c == conn) {
                    self.pending_disconnects.push((conn, Instant::now() + DISCONNECT_GRACE));
                }
            }
            Output::Close { conn } => {
                if let Some(pid) = self.conn_peer.get(&conn) {
                    self.host.peer_mut(*pid).disconnect_later(0);
                }
            }
            Output::FetchUser { conn, seq, uid } => {
                queue_fetch(&self.db.fetches, &self.db.fetched, FetchJob { conn, seq, uid });
            }
            Output::WiiSignin { conn } => {
                let (here, gone) = tokio::sync::oneshot::channel();
                self.wii_signins.insert(conn, here);
                let (pool, steps) = (self.db.pool.clone(), self.db.wii_signins.clone());
                self.db.rt.spawn(crate::wii_signin::run(pool, conn, steps, gone));
            }
            Output::AccountCall(job) => {
                let ((http, url), done) = (self.db.accounts.clone(), self.db.account_calls.clone());
                self.db.rt.spawn(async move {
                    let _ = done.send(crate::account_calls::run(http, url, *job).await);
                });
            }
            Output::RecordMatch(m) => {
                self.db.rt.spawn(record_match(self.db.pool.clone(), *m));
            }
            Output::RecordChatKey { uid, key } => {
                self.db.rt.spawn(record_chat_key(self.db.pool.clone(), uid, key));
            }
            Output::ChatReport(r) => {
                self.db.rt.spawn(store_chat_report(self.db.pool.clone(), r));
            }
            Output::RulesetPlayed { code } => {
                self.db.rt.spawn(count_ruleset_game(self.db.pool.clone(), code));
            }
            Output::RankedPresence { match_id, uid, online, stalled_since, at } => {
                let pool = self.db.pool.clone();
                self.db.rt.spawn(record_ranked_presence(pool, match_id, uid, online, stalled_since, at));
            }
            Output::RankedNetEvent { match_id, uid, kind, from, to, peak_ms, base_ms } => {
                let pool = self.db.pool.clone();
                self.db.rt.spawn(async move {
                    let ms = |v: Option<u32>| v.map(|v| v.min(i32::MAX as u32) as i32);
                    let r =
                        db::record_ranked_net_event(&pool, &match_id, uid, kind, from, to, ms(peak_ms), ms(base_ms));
                    if let Err(e) = r.await {
                        tracing::error!(match_id, %uid, "recording ranked net event failed: {e}");
                    }
                });
            }
            Output::RankedGameResult { match_id, game_index, uid, winner, end_method } => {
                let pool = self.db.pool.clone();
                self.db.rt.spawn(record_ranked_game_result(pool, match_id, game_index, uid, winner, end_method));
            }
            Output::SpeedReport(r) => {
                self.db.rt.spawn(record_speed_report(self.db.pool.clone(), r));
            }
            Output::SpeedCheck(r) => {
                self.db.rt.spawn(record_speed_check(self.db.pool.clone(), r));
            }
            Output::QueueSearch(r) => {
                self.db.rt.spawn(record_queue_search(self.db.pool.clone(), r));
            }
            Output::FetchRulesetList { conn, uid, game, stages } => {
                let (pool, done) = (self.db.pool.clone(), self.db.ruleset_lists.clone());
                self.db.rt.spawn(async move {
                    let result = fetch_ruleset_list(&pool, uid, &game, &stages).await;
                    let _ = done.send((conn, result));
                });
            }
            Output::FetchRuleset(f) => {
                let (pool, done) = (self.db.pool.clone(), self.db.rulesets.clone());
                self.db.rt.spawn(async move {
                    let result = fetch_room_ruleset(&pool, &f).await;
                    let _ = done.send((f, result));
                });
            }
        }
    }

    /// Carries out the server-initiated disconnects whose grace period is over, unless the client
    /// has disconnected meanwhile.
    fn run_pending_disconnects(&mut self, now: Instant) -> bool {
        if self.pending_disconnects.is_empty() {
            return false;
        }
        let mut busy = false;
        let mut i = 0;
        while i < self.pending_disconnects.len() {
            let (conn, due) = self.pending_disconnects[i];
            if !self.conn_peer.contains_key(&conn) {
                self.pending_disconnects.swap_remove(i);
            } else if now >= due {
                self.pending_disconnects.swap_remove(i);
                if let Some(pid) = self.conn_peer.get(&conn) {
                    self.host.peer_mut(*pid).disconnect_later(0);
                    busy = true;
                }
            } else {
                i += 1;
            }
        }
        busy
    }

    fn on_event(&mut self, ev: EventNoRef) {
        match ev {
            EventNoRef::Connect { peer, .. } => {
                let Some(addr) = self.host.peer(peer).address() else { return };
                let conn = self.next_conn;
                self.next_conn += 1;
                // Design 2.3: ENet peer timeout about 10 s.
                self.host.peer_mut(peer).set_timeout(32, 5000, 10_000);
                self.peer_conn.insert(peer, conn);
                self.conn_peer.insert(conn, peer);
                tracing::debug!(conn, %addr, "peer connected");
                self.feed(Input::Connected { conn, addr });
            }
            EventNoRef::Disconnect { peer, .. } => {
                if let Some(conn) = self.peer_conn.remove(&peer) {
                    self.conn_peer.remove(&conn);
                    self.wii_signins.remove(&conn);
                    tracing::debug!(conn, "peer disconnected");
                    self.feed(Input::Disconnected { conn });
                }
            }
            EventNoRef::Receive { peer, channel_id, packet } => {
                if let Some(conn) = self.peer_conn.get(&peer).copied() {
                    let data = packet.data().to_vec();
                    if channel_id == common::spectate::DATA_CHANNEL {
                        self.feed(Input::Data { conn, data });
                    } else {
                        self.feed(Input::Packet { conn, data });
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
/// What the database tasks send the loop.
struct LoopInputs {
    wii_signins: std_mpsc::Receiver<(ConnId, crate::wii_signin::Step)>,
    account_calls: std_mpsc::Receiver<crate::account_calls::Answer>,
    done: std_mpsc::Receiver<Fetched>,
    rulesets: std_mpsc::Receiver<RulesetFetched>,
    ruleset_lists: std_mpsc::Receiver<RulesetListFetched>,
    accounts: std_mpsc::Receiver<Vec<db::MmUser>>,
    search_pairs: std_mpsc::Receiver<Vec<db::SearchPair>>,
    restored: std_mpsc::Receiver<Vec<db::RecentMatch>>,
    saved_rooms: std_mpsc::Receiver<Option<serde_json::Value>>,
    tournaments: std_mpsc::Receiver<Vec<common::rooms::TournamentRoomSpec>>,
    tournament_mods: std_mpsc::Receiver<Vec<common::rooms::TournamentModRoomSpec>>,
    emissary_release: std_mpsc::Receiver<crate::versions::EmissaryRelease>,
    app_releases: std_mpsc::Receiver<(&'static str, String)>,
    room_invites: std_mpsc::Receiver<RoomInvite>,
    games: std_mpsc::Receiver<Games>,
}

/// How often EmissaryRecomp's latest release is read, and again after a failure. GitHub allows 60
/// unauthenticated API calls an hour per address, but an answer of 304 Not Modified to the last
/// answer's ETag (`If-None-Match`) is not counted, so once a minute costs one call a release: a new
/// release reaches running recomps (`emissary-update`) within a minute or two (GitHub's own cache
/// is 60 s).
const EMISSARY_RELEASE_EVERY: Duration = Duration::from_secs(60);
const EMISSARY_RELEASE_RETRY: Duration = Duration::from_secs(60);

/// Reads EmissaryRecomp's latest release (`url`, GitHub's `/releases/latest`) and its
/// manifest.json: the core release per platform it has a download for
/// ([`crate::versions::emissary_release_platforms`]) and its own version, sent to the loop after
/// each read that changed something.
async fn watch_emissary_release(url: String, tx: std_mpsc::Sender<crate::versions::EmissaryRelease>) {
    let client = match reqwest::Client::builder().user_agent("brawl-online-mm").timeout(Duration::from_secs(20)).build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("EmissaryRecomp release check off: {e}");
            return;
        }
    };
    let mut etag: Option<String> = None;
    loop {
        let wait = match read_emissary_release(&client, &url, etag.as_deref()).await {
            Ok(None) => EMISSARY_RELEASE_EVERY,
            Ok(Some((release, tag))) => {
                etag = tag;
                if tx.send(release).is_err() {
                    return;
                }
                EMISSARY_RELEASE_EVERY
            }
            Err(e) => {
                tracing::warn!(%url, "EmissaryRecomp's latest release unread: {e}");
                EMISSARY_RELEASE_RETRY
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// None: unchanged since the read that gave `etag` (304). Else the release and its ETag.
async fn read_emissary_release(
    client: &reqwest::Client,
    url: &str,
    etag: Option<&str>,
) -> anyhow::Result<Option<(crate::versions::EmissaryRelease, Option<String>)>> {
    let mut req = client.get(url).header("Accept", "application/vnd.github+json");
    if let Some(e) = etag {
        req = req.header("If-None-Match", e);
    }
    let resp = req.send().await?;
    if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    let resp = resp.error_for_status()?;
    let new_etag = resp.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_string);
    let release: serde_json::Value = resp.json().await?;
    let Some((manifest_url, platforms)) = crate::versions::emissary_release_platforms(&release) else {
        return Ok(Some((crate::versions::EmissaryRelease::default(), new_etag)));
    };
    let bytes = client.get(&manifest_url).send().await?.error_for_status()?.bytes().await?;
    anyhow::ensure!(bytes.len() <= 64 * 1024, "manifest.json is {} bytes", bytes.len());
    let manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
    let version = crate::versions::emissary_manifest_version(&manifest)
        .ok_or_else(|| anyhow::anyhow!("manifest.json names no brawlOnline version"))?;
    let release = crate::versions::EmissaryRelease {
        platforms: platforms.into_iter().map(|p| (p, version.clone())).collect(),
        tag: crate::versions::emissary_release_tag(&manifest),
    };
    Ok(Some((release, new_etag)))
}

/// How often the releases of each of [`crate::versions::APPS`] are read. The list has download
/// counts, so it changes (no 304) with every download, and its calls come out of the same 60 an
/// hour as [`EMISSARY_RELEASE_EVERY`]'s: 6 at most for each app. Reading a release late only lets the version before
/// it play a few minutes longer.
const APP_RELEASE_EVERY: Duration = Duration::from_secs(600);

/// Reads the Brawl Online release of `app`'s newest release ([`crate::versions::app_manifest_url`])
/// from `url`, GitHub's list of its releases, and sends it to the loop when it is another one. A
/// failed read keeps the last.
async fn watch_app_release(app: &'static App, url: String, tx: std_mpsc::Sender<(&'static str, String)>) {
    let client = match reqwest::Client::builder().user_agent("brawl-online-mm").timeout(Duration::from_secs(20)).build()
    {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(platform = app.platform, "app release check off: {e}");
            return;
        }
    };
    let mut last: Option<String> = None;
    loop {
        match read_app_release(&client, app, &url).await {
            Ok(version) if last.as_ref() != Some(&version) => {
                tracing::info!(platform = app.platform, %version, "the app's newest release");
                last = Some(version.clone());
                if tx.send((app.platform, version)).is_err() {
                    return;
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!(platform = app.platform, %url, "the app's newest release unread: {e}"),
        }
        tokio::time::sleep(APP_RELEASE_EVERY).await;
    }
}

async fn read_app_release(client: &reqwest::Client, app: &App, url: &str) -> anyhow::Result<String> {
    let resp = client.get(url).header("Accept", "application/vnd.github+json").send().await?.error_for_status()?;
    let manifest_url = crate::versions::app_manifest_url(app, &resp.json().await?)
        .ok_or_else(|| anyhow::anyhow!("no release with a download and {}", app.manifest))?;
    let bytes = client.get(&manifest_url).send().await?.error_for_status()?.bytes().await?;
    anyhow::ensure!(bytes.len() <= 64 * 1024, "{} is {} bytes", app.manifest, bytes.len());
    // GitHub Actions' PowerShell may write it with a byte order mark.
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    crate::versions::emissary_manifest_version(&serde_json::from_slice(json)?)
        .ok_or_else(|| anyhow::anyhow!("{} names no brawlOnline version", app.manifest))
}

#[cfg(test)]
mod app_release_tests {
    use crate::versions::{ANDROID_APP, ANDROID_RELEASES_URL};

    /// The real releases on GitHub, read as production's mm reads them.
    #[tokio::test]
    #[ignore = "reads GitHub"]
    async fn reads_the_android_apps_newest_release() {
        let client = reqwest::Client::builder().user_agent("brawl-online-mm").build().unwrap();
        let version = super::read_app_release(&client, &ANDROID_APP, ANDROID_RELEASES_URL).await.unwrap();
        println!("the Android app's newest release: {version}");
        assert!(crate::engine::parse_version(&version) >= (0, 2, 64), "{version}");
    }
}

#[allow(clippy::too_many_arguments)]
fn event_loop(
    host: Host<MmSocket>,
    mut probe6: Option<Probe6>,
    mut engine: Engine,
    db: Db,
    inputs: LoopInputs,
    stop: Arc<AtomicBool>,
    keep_rooms: Arc<AtomicBool>,
    status: SharedStatus,
) {
    let LoopInputs {
        wii_signins,
        account_calls,
        done,
        rulesets,
        ruleset_lists,
        accounts,
        search_pairs,
        restored,
        saved_rooms,
        emissary_release,
        app_releases,
        room_invites,
        games,
        tournaments,
        tournament_mods,
    } = inputs;
    // The last mm's rooms first: their members' games join them again as soon as they connect.
    match saved_rooms.recv_timeout(SAVED_ROOMS_WAIT) {
        Ok(Some(rooms)) => {
            engine.restore_rooms(Instant::now(), rooms);
            tracing::info!(
                rooms = engine.room_count(),
                mod_rooms = engine.mod_room_count(),
                "rooms put back from the last mm"
            );
        }
        Ok(None) | Err(std_mpsc::RecvTimeoutError::Disconnected) => {}
        Err(std_mpsc::RecvTimeoutError::Timeout) => tracing::error!("the saved rooms did not come: none put back"),
    }
    let mut lp = Loop {
        host,
        engine,
        db,
        peer_conn: HashMap::new(),
        conn_peer: HashMap::new(),
        next_conn: 1,
        pending_disconnects: Vec::new(),
        wii_signins: HashMap::new(),
    };
    let mut last_tick = Instant::now();
    let mut last_rtt = Instant::now();
    let mut last_stats = Instant::now();
    let mut last_status: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        let mut busy = false;
        // Bounded so one flood cannot starve timers.
        for _ in 0..1000 {
            match lp.host.service() {
                Ok(Some(ev)) => {
                    busy = true;
                    let ev = ev.no_ref();
                    // Accepted invites first: one accepted before this packet was sent (accounts
                    // answers the invitee only after mm took it) lets its join in.
                    while let Ok(RoomInvite { code, uid }) = room_invites.try_recv() {
                        lp.feed(Input::RoomInviteAccepted { code, uid });
                    }
                    lp.on_event(ev);
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("socket error: {e}");
                    break;
                }
            }
        }
        if let Some(p) = probe6.as_mut() {
            for (token, addr) in p.read(Instant::now()) {
                busy = true;
                lp.feed(Input::Ipv6Probe { token, addr });
                p.answer(addr);
            }
        }
        while let Ok((conn, seq, result)) = done.try_recv() {
            busy = true;
            lp.feed(Input::UserFetched { conn, seq, result });
        }
        while let Ok((conn, step)) = wii_signins.try_recv() {
            busy = true;
            lp.feed(Input::WiiSignin { conn, step });
        }
        while let Ok(answer) = account_calls.try_recv() {
            busy = true;
            lp.feed(Input::AccountAnswer(answer));
        }
        while let Ok((f, result)) = rulesets.try_recv() {
            busy = true;
            lp.feed(Input::RulesetFetched(f, result));
        }
        while let Ok((conn, result)) = ruleset_lists.try_recv() {
            busy = true;
            lp.feed(Input::RulesetListFetched { conn, result });
        }
        while let Ok(users) = accounts.try_recv() {
            busy = true;
            lp.feed(Input::AccountsChanged(users));
        }
        while let Ok(specs) = tournaments.try_recv() {
            busy = true;
            lp.feed(Input::TournamentRooms(specs));
        }
        while let Ok(specs) = tournament_mods.try_recv() {
            busy = true;
            lp.feed(Input::TournamentModRooms(specs));
        }
        while let Ok(pairs) = search_pairs.try_recv() {
            busy = true;
            lp.feed(Input::SearchPairs(pairs));
        }
        while let Ok(rows) = restored.try_recv() {
            busy = true;
            lp.feed(Input::MatchesRestored(rows));
        }
        while let Ok((platform, version)) = app_releases.try_recv() {
            busy = true;
            lp.feed(Input::AppRelease(platform, version));
        }
        while let Ok(release) = emissary_release.try_recv() {
            busy = true;
            lp.feed(Input::EmissaryRelease(release));
        }
        while let Ok(RoomInvite { code, uid }) = room_invites.try_recv() {
            busy = true;
            lp.feed(Input::RoomInviteAccepted { code, uid });
        }
        while let Ok(table) = games.try_recv() {
            busy = true;
            lp.feed(Input::GamesTable(Box::new(table)));
        }
        if lp.run_pending_disconnects(Instant::now()) {
            busy = true;
        }
        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            lp.feed(Input::Tick);
        }
        if last_rtt.elapsed() >= RTT_EVERY {
            last_rtt = Instant::now();
            let rtts = lp
                .peer_conn
                .iter()
                .map(|(peer, conn)| {
                    (*conn, lp.host.peer(*peer).round_trip_time().as_millis().min(u32::MAX as u128) as u32)
                })
                .collect();
            lp.feed(Input::Rtt(rtts));
        }
        if last_status.is_none_or(|t| t.elapsed() >= STATUS_INTERVAL) {
            last_status = Some(Instant::now());
            let snapshot = lp.engine.status(Utc::now());
            if let Ok(mut s) = status.write() {
                *s = snapshot;
            }
        }
        if last_stats.elapsed() >= Duration::from_secs(60) {
            last_stats = Instant::now();
            tracing::info!(
                connections = lp.engine.connection_count(),
                waiting = lp.engine.waiting_count(),
                online = lp.engine.online_count(),
                rooms = lp.engine.room_count(),
                live_streams = lp.engine.live_stream_count(),
                "mm stats"
            );
        }
        lp.host.flush();
        if !busy {
            std::thread::sleep(IDLE_SLEEP);
        }
    }
    // Tell connected clients we are going away.
    let ids: Vec<PeerID> = lp.conn_peer.values().copied().collect();
    for pid in ids {
        lp.host.peer_mut(pid).disconnect_now(0);
    }
    lp.host.flush();
    if keep_rooms.load(Ordering::SeqCst) {
        let rooms = lp.engine.save_rooms();
        let count = |key: &str| rooms[key].as_array().map_or(0, Vec::len);
        let (n, mods) = (count("rooms"), count("modRooms"));
        let pool = lp.db.pool.clone();
        let saved = lp
            .db
            .rt
            .block_on(async move { tokio::time::timeout(Duration::from_secs(5), db::save_rooms(&pool, &rooms)).await });
        match saved {
            Ok(Ok(())) => tracing::info!(rooms = n, mod_rooms = mods, "rooms saved for the next mm"),
            Ok(Err(e)) => tracing::error!("saving the rooms failed: {e}"),
            Err(_) => tracing::error!("saving the rooms timed out"),
        }
    }
    tracing::info!("mm stopped");
}

/// The IPv6 probe listener (`MM_LISTEN6`, `common::probe6`): a plain IPv6-only UDP socket.
struct Probe6 {
    socket: std::net::UdpSocket,
    /// Probes from ::1 count (a listener on ::1: tests); anywhere else only global addresses.
    loopback: bool,
    /// Probes per /64 in the current window (when it began): at most [`PROBE6_PER_WINDOW`].
    counts: HashMap<u64, (u32, Instant)>,
}

const PROBE6_PER_WINDOW: u32 = 30;
const PROBE6_WINDOW: Duration = Duration::from_secs(10);
/// Datagrams read per loop turn, so a flood cannot starve the ENet host.
const PROBE6_READS: usize = 256;

impl Probe6 {
    fn bind(addr: SocketAddr) -> anyhow::Result<Self> {
        use socket2::{Domain, Protocol, Socket, Type};
        anyhow::ensure!(addr.is_ipv6(), "MM_LISTEN6 must be an IPv6 address ({addr})");
        let s = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP))?;
        // IPv6 only: MM_LISTEN keeps IPv4 (the same port number is free for both).
        s.set_only_v6(true)?;
        s.set_nonblocking(true)?;
        s.bind(&addr.into())?;
        let loopback = addr.ip().is_loopback();
        Ok(Probe6 { socket: s.into(), loopback, counts: HashMap::new() })
    }

    /// The valid probes waiting: their tokens and where they came from.
    fn read(&mut self, now: Instant) -> Vec<(String, SocketAddrV6)> {
        let mut got = Vec::new();
        let mut buf = [0u8; 512];
        for _ in 0..PROBE6_READS {
            let (n, from) = match self.socket.recv_from(&mut buf) {
                Ok(r) => r,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                // ICMP errors for an earlier answer, oversized datagrams: the next one.
                Err(_) => continue,
            };
            let SocketAddr::V6(from) = from else { continue };
            if !common::probe6::reachable(from.ip(), self.loopback) {
                continue;
            }
            let Some(token) = common::probe6::parse_request(&buf[..n]) else { continue };
            if !self.allow(from, now) {
                continue;
            }
            got.push((token.to_string(), SocketAddrV6::new(*from.ip(), from.port(), 0, 0)));
        }
        got
    }

    fn allow(&mut self, from: SocketAddrV6, now: Instant) -> bool {
        if self.counts.len() > 10_000 {
            self.counts.retain(|_, (_, since)| now.duration_since(*since) < PROBE6_WINDOW);
        }
        let net = (u128::from(*from.ip()) >> 64) as u64;
        let e = self.counts.entry(net).or_insert((0, now));
        if now.duration_since(e.1) >= PROBE6_WINDOW {
            *e = (0, now);
        }
        e.0 += 1;
        e.0 <= PROBE6_PER_WINDOW
    }

    fn answer(&self, to: SocketAddrV6) {
        let _ = self.socket.send_to(&common::probe6::reply(to), to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A games table of `version` with one more release of Cobalt (`id`), as `pp-admin games publish` stores it.
    fn published(version: u64, id: &str) -> String {
        let mut table: serde_json::Value = serde_json::from_str(crate::games::DEFAULT_GAMES).unwrap();
        table["version"] = serde_json::json!(version);
        let games = table["games"].as_array_mut().unwrap();
        let mut new = games.iter().find(|g| g["id"] == "cobalt-1.35.2").unwrap().clone();
        new["id"] = serde_json::json!(id);
        new["codes"] = serde_json::json!(["33333333333333333333333333333333"]);
        games.push(new);
        table.to_string()
    }

    #[test]
    fn plays_a_published_games_table_only_when_it_is_newer_than_its_own() {
        let built_in = Games::parse(crate::games::DEFAULT_GAMES).unwrap();
        let v = built_in.version();
        assert!(v >= 1);
        let ids = |g: &Games| g.all().iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        // None published, or only older ones (a deploy of a newer file came after): its own.
        assert_eq!(games_table_to_play(&built_in, None).unwrap(), built_in);
        let old = published(v, "cobalt-old");
        assert_eq!(games_table_to_play(&built_in, Some((v as i64, old))).unwrap(), built_in);
        // A newer one: that one.
        let new = published(v + 1, "cobalt-new");
        let table = games_table_to_play(&built_in, Some(((v + 1) as i64, new.clone()))).unwrap();
        assert!(ids(&table).contains(&"cobalt-new".to_string()));
        assert_eq!(&*table.json(), new);
        // A newer one mm can't play, or whose file says another version: refused (the loop keeps what it plays).
        let bad = new.replace("\"cobalt-new\"", "\"pplus\"");
        assert!(games_table_to_play(&built_in, Some(((v + 1) as i64, bad))).is_err());
        assert!(games_table_to_play(&built_in, Some(((v + 2) as i64, new))).is_err());
    }

    /// Each pair goes to the engine once as it holds and once as it ends; a pair first read already ended never.
    #[test]
    fn search_pairs_are_told_once_and_their_ends_once() {
        let pair = |id: i64, ended: bool| db::SearchPair {
            id,
            uid_a: uuid::Uuid::nil(),
            uid_b: uuid::Uuid::max(),
            mode: "ranked".into(),
            game: String::new(),
            age_secs: 1.0,
            ended,
        };
        let ids = |v: Vec<db::SearchPair>| v.iter().map(|p| (p.id, p.ended)).collect::<Vec<_>>();
        let mut sent = HashMap::new();
        assert_eq!(ids(news_of_search_pairs(&mut sent, vec![pair(1, false), pair(2, true)])), vec![(1, false)]);
        assert!(news_of_search_pairs(&mut sent, vec![pair(1, false), pair(2, true)]).is_empty());
        assert_eq!(
            ids(news_of_search_pairs(&mut sent, vec![pair(1, true), pair(3, false)])),
            vec![(1, true), (3, false)]
        );
        assert!(news_of_search_pairs(&mut sent, vec![pair(1, true), pair(3, false)]).is_empty());
        // Out of the hold: forgotten.
        assert!(news_of_search_pairs(&mut sent, vec![]).is_empty());
        assert!(sent.is_empty());
    }

    #[test]
    fn ipv6_probes_are_read_and_answered() {
        let Ok(mut p) = Probe6::bind("[::1]:0".parse().unwrap()) else {
            eprintln!("no IPv6 here: skipped");
            return;
        };
        let to = p.socket.local_addr().unwrap();
        // An IPv4 socket on the same port number: the IPv6 one is IPv6 only.
        let v4 = std::net::UdpSocket::bind(("0.0.0.0", to.port()));
        assert!(v4.is_ok(), "MM_LISTEN6 took the IPv4 port too: {v4:?}");
        let c = std::net::UdpSocket::bind("[::1]:0").unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        c.send_to(&common::probe6::request("tokenAAAA0001"), to).unwrap();
        c.send_to(b"junk", to).unwrap();
        c.send_to(&common::probe6::request("bad token!"), to).unwrap();
        let mut got = Vec::new();
        let until = Instant::now() + Duration::from_secs(2);
        while got.is_empty() && Instant::now() < until {
            got = p.read(Instant::now());
        }
        let SocketAddr::V6(me) = c.local_addr().unwrap() else { unreachable!() };
        assert_eq!(got, vec![("tokenAAAA0001".to_string(), me)]);
        p.answer(got[0].1);
        let mut buf = [0u8; 64];
        let (n, from) = c.recv_from(&mut buf).unwrap();
        assert_eq!(from, to);
        assert_eq!(common::probe6::parse_reply(&buf[..n]), Some(me));
        // A flood from one /64 is cut off after PROBE6_PER_WINDOW.
        for _ in 0..PROBE6_PER_WINDOW + 10 {
            c.send_to(&common::probe6::request("tokenAAAA0001"), to).unwrap();
        }
        std::thread::sleep(Duration::from_millis(200));
        let n = p.read(Instant::now()).len();
        assert!(n < PROBE6_PER_WINDOW as usize, "{n} probes taken");
    }

    #[test]
    fn listen6_must_be_ipv6() {
        assert!(Probe6::bind("127.0.0.1:0".parse().unwrap()).is_err());
    }
    use std::sync::atomic::AtomicUsize;

    fn job(conn: ConnId) -> FetchJob {
        FetchJob { conn, seq: conn * 10, uid: Uuid::new_v4() }
    }

    #[test]
    fn full_or_closed_fetch_queue_answers_with_an_error() {
        let (tx, mut rx) = tk_mpsc::channel(1);
        let (done_tx, done_rx) = std_mpsc::channel();
        queue_fetch(&tx, &done_tx, job(1));
        queue_fetch(&tx, &done_tx, job(2));
        assert!(matches!(done_rx.try_recv(), Ok((2, 20, FetchResult::Error(_)))));
        assert!(done_rx.try_recv().is_err(), "the first job was queued, not answered");
        assert_eq!(rx.try_recv().unwrap().conn, 1);
        drop(rx);
        queue_fetch(&tx, &done_tx, job(3));
        assert!(matches!(done_rx.try_recv(), Ok((3, 30, FetchResult::Error(_)))));
    }

    /// A flood of lookups against a stuck database: at most `max_in_flight` run, the queue holds
    /// its capacity, everything else is refused at once, and all queued lookups finish once the
    /// database answers again.
    #[tokio::test]
    async fn fetch_worker_bounds_lookups_in_flight() {
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Semaphore::new(0));
        let (r, p, g) = (running.clone(), peak.clone(), gate.clone());
        let fetch = move |_uid| {
            let (r, p, g) = (r.clone(), p.clone(), g.clone());
            async move {
                p.fetch_max(r.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                let _open = g.acquire().await;
                r.fetch_sub(1, Ordering::SeqCst);
                FetchResult::NotFound
            }
        };
        let (tx, rx) = tk_mpsc::channel(4);
        let (done_tx, done_rx) = std_mpsc::channel();
        let worker = tokio::spawn(fetch_worker(fetch, rx, done_tx.clone(), 2));

        queue_fetch(&tx, &done_tx, job(1));
        queue_fetch(&tx, &done_tx, job(2));
        let deadline = Instant::now() + Duration::from_secs(5);
        while running.load(Ordering::SeqCst) < 2 {
            assert!(Instant::now() < deadline, "lookups did not start");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        for conn in 3..=20 {
            queue_fetch(&tx, &done_tx, job(conn));
        }
        let mut refused = vec![];
        while let Ok((conn, _, result)) = done_rx.try_recv() {
            assert!(matches!(result, FetchResult::Error(_)));
            refused.push(conn);
        }
        // The worker holds at most one job waiting for a slot; the channel holds 4.
        assert!((13..=14).contains(&refused.len()), "{refused:?}");

        gate.add_permits(1000);
        let mut found = 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while found < 20 - refused.len() {
            assert!(Instant::now() < deadline, "queued lookups did not finish ({found} done)");
            match done_rx.try_recv() {
                Ok((_, _, FetchResult::NotFound)) => found += 1,
                Ok(other) => panic!("unexpected {other:?}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
            }
        }
        assert_eq!(peak.load(Ordering::SeqCst), 2);
        drop(tx);
        tokio::time::timeout(Duration::from_secs(5), worker).await.expect("worker stops").unwrap();
    }
}
