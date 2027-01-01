//! Spectating, the launcher's side (`docs/spectate-protocol.md` §3): the live games, a watch
//! stream per spectator, and spectator chat.
//!
//! The games live in mm, which keeps the chunks players' games upload. accounts reads the list
//! from mm's status snapshot (like the public rooms) and, for each spectator, opens mm's loopback
//! `GET /live/{stream}` and passes its lines on as server-sent events, together with the stream's
//! chat. Launchers only ever talk to accounts.
//!
//! **Spectator chat is not end-to-end encrypted** (`docs/design/spectating.md` §6.4): anyone
//! logged in can watch and read it, and pairwise boxes don't scale to a crowd. accounts sees the
//! text, cleans it, rate-limits it and keeps the last [`HISTORY`] lines per stream in memory for
//! late joiners and reports. It is never sent to a game's online connection: **the players of a
//! game never see its spectator chat**, and they may not watch their own game.

use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::Json;
use common::ratelimit::{RateLimiter, Window};
use common::spectate::{LiveEntry, LiveTournament};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::api::{current_user, limit, me};
use crate::error::{ApiError, ApiResult};
use crate::store::UserRow;
use crate::AppState;

/// Events waiting for one spectator. One that falls this far behind is dropped (it reconnects
/// from its newest chunk).
pub const QUEUE: usize = 512;
/// Spectators watching at once, over all streams.
pub const MAX_WATCHERS: usize = 20_000;
/// Chat lines kept per stream.
pub const HISTORY: usize = 200;
/// Chat lines a new spectator gets.
pub const WELCOME_LINES: usize = 20;
/// Lines delivered per stream per second, at most.
pub const DELIVER_PER_SECOND: usize = 5;
/// Context sent with a report: the reported line and this many before it.
pub const REPORT_CONTEXT: usize = 20;
/// How often spectator counts are sent to the spectators (when they changed).
pub const COUNT_EVERY: Duration = Duration::from_secs(5);
/// Spectators named in `welcome` and `spectators` events (the count says how many watch in all).
pub const NAMES_LISTED: usize = 100;
/// `GET /v1/live/{id}/spectators`: a page's default and largest size.
pub const PAGE_DEFAULT: usize = 100;
pub const PAGE_MAX: usize = 200;
/// A stream's chat is forgotten this long after its last spectator left.
pub const FORGET_AFTER: Duration = Duration::from_secs(600);
/// mm sends an empty line every 15 s; nothing for this long means it is gone.
const MM_SILENCE: Duration = Duration::from_secs(45);

const CHAT_WINDOWS: [Window; 2] = [Window::new(5, Duration::from_secs(5)), Window::new(30, Duration::from_secs(60))];
const REPORT_WINDOWS: [Window; 1] = [Window::new(5, Duration::from_secs(3600))];
const WATCH_WINDOWS: [Window; 1] = [Window::new(30, Duration::from_secs(60))];
/// Pages of who watches: scrolling through 10,000 spectators is 50 pages of 200.
const PAGE_WINDOWS: [Window; 2] =
    [Window::new(30, Duration::from_secs(10)), Window::new(200, Duration::from_secs(600))];

/// Slow mode: one line per this long per account, by spectator count.
pub fn slow_mode(spectators: usize) -> Option<Duration> {
    match spectators {
        0..=50 => None,
        51..=200 => Some(Duration::from_secs(3)),
        _ => Some(Duration::from_secs(10)),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLine {
    pub id: u64,
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    pub text: String,
    pub at: String,
}

/// Who writes a line: their account's name and code.
#[derive(Debug, Clone)]
pub struct Author {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
}

struct Watcher {
    who: Author,
    tx: mpsc::Sender<String>,
}

/// One spectator in the list of who watches (the chat window's eye, `docs/design/spectating.md` §6.4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpectatorName {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
}

#[derive(Default)]
struct Room {
    watchers: HashMap<u64, Watcher>,
    lines: VecDeque<ChatLine>,
    next_line: u64,
    /// When the last second's lines went out.
    delivered: VecDeque<Instant>,
    /// Slow mode: each account's last line.
    last_by: HashMap<String, Instant>,
    /// The count last sent to the spectators.
    count_sent: usize,
    /// Who watches changed since the last `spectators` event (someone came or went).
    names_changed: bool,
    /// The names that event last sent: they go again only when they changed (with a crowd, the first
    /// [`NAMES_LISTED`] who came seldom change while the rest come and go).
    names_sent: Vec<SpectatorName>,
    empty_since: Option<Instant>,
}

struct Hub {
    rooms: HashMap<String, Room>,
    next_conn: u64,
    watching: usize,
    chat: RateLimiter<String>,
    reports: RateLimiter<String>,
    watches: RateLimiter<String>,
    pages: RateLimiter<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveError {
    Full,
    TooManyWatches(Duration),
    NotWatching,
    TooFast(Duration),
    Busy,
    Invalid,
    NoLine,
    TooManyReports(Duration),
}

impl From<LiveError> for ApiError {
    fn from(e: LiveError) -> Self {
        let rate = |wait: Duration, msg: &str| ApiError::rate_limited(wait).with_message(msg.to_string());
        match e {
            LiveError::Full => {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "live_full", "Too many spectators right now. Try later.")
            }
            LiveError::TooManyWatches(w) => rate(w, "Reconnecting too often. Wait a moment."),
            LiveError::NotWatching => ApiError::forbidden("not_watching", "Watch the game to chat."),
            LiveError::TooFast(w) => {
                let mut e = rate(w, "You're sending messages too fast.");
                e.code = "too_fast";
                e
            }
            LiveError::Busy => {
                let mut e = rate(Duration::from_secs(1), "Chat is busy. Try again in a moment.");
                e.code = "busy";
                e
            }
            LiveError::Invalid => ApiError::bad_request("invalid", "Invalid message."),
            LiveError::NoLine => ApiError::new(StatusCode::NOT_FOUND, "no_line", "That message is gone."),
            LiveError::TooManyReports(w) => rate(w, "Too many reports. Try later."),
        }
    }
}

/// A spectator just added by [`LiveHub::watch`].
pub struct Watching {
    pub conn: u64,
    /// For the first event (`welcome`) and the relay's lines.
    pub tx: mpsc::Sender<String>,
    pub rx: mpsc::Receiver<String>,
    /// The stream's last chat lines.
    pub chat: Vec<ChatLine>,
    /// How many accounts watch the stream, this spectator included.
    pub count: usize,
    /// Who watches (this spectator included), at most [`NAMES_LISTED`].
    pub names: Vec<SpectatorName>,
}

/// Every stream's spectators and chat.
pub struct LiveHub {
    hub: Mutex<Hub>,
    limits: bool,
}

/// How many accounts watch the stream: what spectators are shown as the count (bug report #299:
/// "game in prod says 5 spectators but the list only shows 2"). An account's watch connections
/// are counted once, as the list names it once: a launcher reconnecting while its last stream is
/// still open, or one client watching a game over several connections, is one spectator.
fn audience(room: &Room) -> usize {
    room.watchers.values().map(|w| w.who.uid.as_str()).collect::<std::collections::HashSet<_>>().len()
}

/// The stream's spectators in the order they came, each account once, at most [`NAMES_LISTED`].
fn names_of(room: &Room) -> Vec<SpectatorName> {
    page_of(room, 0, NAMES_LISTED).0
}

/// A page of who watches, in the order they came, each account once: at most `limit` who came after
/// the watch `after` (0: from the first), and where the next page starts (none: this was the last).
fn page_of(room: &Room, after: u64, limit: usize) -> (Vec<SpectatorName>, Option<u64>) {
    let mut conns: Vec<(u64, &Watcher)> = room.watchers.iter().map(|(c, w)| (*c, w)).collect();
    conns.sort_unstable_by_key(|(conn, _)| *conn);
    let mut seen = std::collections::HashSet::new();
    let mut names = Vec::new();
    let mut last = None;
    for (conn, w) in conns {
        // (An account watching twice is named where it first came.)
        let first = seen.insert(w.who.uid.as_str());
        if conn <= after || !first {
            continue;
        }
        if names.len() == limit {
            return (names, last);
        }
        names.push(SpectatorName {
            uid: w.who.uid.clone(),
            display_name: w.who.display_name.clone(),
            connect_code: w.who.connect_code.clone(),
        });
        last = Some(conn);
    }
    (names, None)
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

impl LiveHub {
    /// `limits: false` turns the per-account limits off (tests, `DISABLE_RATE_LIMITS`). The
    /// per-stream delivery cap and slow mode always apply.
    pub fn new(limits: bool) -> Self {
        LiveHub {
            hub: Mutex::new(Hub {
                rooms: HashMap::new(),
                next_conn: 1,
                watching: 0,
                chat: RateLimiter::new(&CHAT_WINDOWS),
                reports: RateLimiter::new(&REPORT_WINDOWS),
                watches: RateLimiter::new(&WATCH_WINDOWS),
                pages: RateLimiter::new(&PAGE_WINDOWS),
            }),
            limits,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Hub> {
        self.hub.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds a spectator: its id, its event queue, the stream's last chat lines, how many watch and who.
    pub fn watch(&self, stream: &str, who: &Author, now: Instant) -> Result<Watching, LiveError> {
        let mut hub = self.lock();
        if self.limits {
            hub.watches.check(&who.uid, now).map_err(LiveError::TooManyWatches)?;
        }
        if hub.watching >= MAX_WATCHERS {
            return Err(LiveError::Full);
        }
        let conn = hub.next_conn;
        hub.next_conn += 1;
        hub.watching += 1;
        let (tx, rx) = mpsc::channel(QUEUE);
        let room = hub.rooms.entry(stream.to_string()).or_default();
        room.watchers.insert(conn, Watcher { who: who.clone(), tx: tx.clone() });
        room.empty_since = None;
        room.names_changed = true;
        let skip = room.lines.len().saturating_sub(WELCOME_LINES);
        let lines = room.lines.iter().skip(skip).cloned().collect();
        Ok(Watching { conn, tx, rx, chat: lines, count: audience(room), names: names_of(room) })
    }

    /// A spectator's stream ended (both its pump and its response call this; the second does
    /// nothing).
    pub fn unwatch(&self, stream: &str, conn: u64, now: Instant) {
        let mut hub = self.lock();
        let gone = hub.rooms.get_mut(stream).and_then(|r| {
            let w = r.watchers.remove(&conn);
            if w.is_some() {
                r.names_changed = true;
            }
            if r.watchers.is_empty() {
                r.empty_since = Some(now);
            }
            w
        });
        if gone.is_some() {
            hub.watching -= 1;
        }
    }

    pub fn counts(&self) -> HashMap<String, usize> {
        self.lock().rooms.iter().map(|(id, r)| (id.clone(), audience(r))).collect()
    }

    fn deliver(room: &mut Room, event: &str) {
        let mut slow = Vec::new();
        for (conn, w) in &room.watchers {
            if w.tx.try_send(event.to_string()).is_err() {
                slow.push(*conn);
            }
        }
        // A spectator that stopped reading is dropped; its stream ends and it reconnects.
        for conn in slow {
            room.watchers.remove(&conn);
            room.names_changed = true;
        }
    }

    /// A spectator's chat line: checked, cleaned, rate-limited, then sent to every spectator of
    /// the stream (and kept for late joiners and reports). A `muted` author's line (`pp-admin
    /// mute`, a shadowban) goes only to the author's own streams and is not kept.
    pub fn chat(
        &self,
        stream: &str,
        author: &Author,
        text: &str,
        muted: bool,
        now: Instant,
    ) -> Result<ChatLine, LiveError> {
        let text = common::chat::clean_text(text.as_bytes(), 100).ok_or(LiveError::Invalid)?;
        let mut hub = self.lock();
        let Hub { rooms, chat, .. } = &mut *hub;
        let room = rooms.get_mut(stream).ok_or(LiveError::NotWatching)?;
        if !room.watchers.values().any(|w| w.who.uid == author.uid) {
            return Err(LiveError::NotWatching);
        }
        if let Some(gap) = slow_mode(audience(room)) {
            if let Some(last) = room.last_by.get(&author.uid) {
                let since = now.duration_since(*last);
                if since < gap {
                    return Err(LiveError::TooFast(gap - since));
                }
            }
        }
        while room.delivered.front().is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1)) {
            room.delivered.pop_front();
        }
        if room.delivered.len() >= DELIVER_PER_SECOND {
            return Err(LiveError::Busy);
        }
        if self.limits {
            chat.check(&author.uid, now).map_err(LiveError::TooFast)?;
        }
        room.delivered.push_back(now);
        room.last_by.insert(author.uid.clone(), now);
        room.next_line += 1;
        let line = ChatLine {
            id: room.next_line,
            uid: author.uid.clone(),
            display_name: author.display_name.clone(),
            connect_code: author.connect_code.clone(),
            text,
            at: now_rfc3339(),
        };
        let event = json!({"type": "chat", "line": line}).to_string();
        if muted {
            for w in room.watchers.values().filter(|w| w.who.uid == author.uid) {
                let _ = w.tx.try_send(event.clone());
            }
            return Ok(line);
        }
        if room.lines.len() >= HISTORY {
            room.lines.pop_front();
        }
        room.lines.push_back(line.clone());
        Self::deliver(room, &event);
        Ok(line)
    }

    /// A page of who watches the stream (`GET /v1/live/{id}/spectators`), for a spectator of it:
    /// the count, the names and where the next page starts.
    pub fn spectators(
        &self,
        stream: &str,
        uid: &str,
        after: u64,
        limit: usize,
        now: Instant,
    ) -> Result<(usize, Vec<SpectatorName>, Option<u64>), LiveError> {
        let mut hub = self.lock();
        let Hub { rooms, pages, .. } = &mut *hub;
        let room = rooms.get(stream).ok_or(LiveError::NotWatching)?;
        if !room.watchers.values().any(|w| w.who.uid == uid) {
            return Err(LiveError::NotWatching);
        }
        if self.limits {
            pages.check(&uid.to_string(), now).map_err(LiveError::TooManyWatches)?;
        }
        let (names, next) = page_of(room, after, limit.clamp(1, PAGE_MAX));
        Ok((audience(room), names, next))
    }

    /// A report of line `id`: the line's author and the line with up to [`REPORT_CONTEXT`] lines
    /// before it (oldest first). Nobody reports their own line.
    pub fn report_lines(
        &self,
        stream: &str,
        id: u64,
        reporter: &str,
        now: Instant,
    ) -> Result<(String, Vec<ChatLine>), LiveError> {
        let mut hub = self.lock();
        let Hub { rooms, reports, .. } = &mut *hub;
        let room = rooms.get(stream).ok_or(LiveError::NoLine)?;
        let at = room.lines.iter().position(|l| l.id == id).ok_or(LiveError::NoLine)?;
        let author = room.lines[at].uid.clone();
        if author == reporter {
            return Err(LiveError::Invalid);
        }
        if self.limits {
            reports.check(&reporter.to_string(), now).map_err(LiveError::TooManyReports)?;
        }
        let from = at.saturating_sub(REPORT_CONTEXT);
        Ok((author, room.lines.iter().skip(from).take(at - from + 1).cloned().collect()))
    }

    /// Sends each stream's spectator count and who watches to its spectators when they changed,
    /// and forgets the chat of streams nobody watched for [`FORGET_AFTER`].
    pub fn tick(&self, now: Instant) {
        let mut hub = self.lock();
        hub.rooms.retain(|_, r| !r.empty_since.is_some_and(|t| now.duration_since(t) >= FORGET_AFTER));
        for room in hub.rooms.values_mut() {
            let n = audience(room);
            if (n != room.count_sent || room.names_changed) && n > 0 {
                room.count_sent = n;
                room.names_changed = false;
                let names = names_of(room);
                let event = if names == room.names_sent {
                    json!({"type": "spectators", "count": n})
                } else {
                    room.names_sent = names.clone();
                    json!({"type": "spectators", "count": n, "names": names})
                };
                Self::deliver(room, &event.to_string());
            }
        }
        let watching = hub.rooms.values().map(|r| r.watchers.len()).sum();
        hub.watching = watching;
    }
}

/// One of mm's relay lines as a launcher event: `{"t": "chunk", ...}` → `{"type": "chunk", ...}`.
/// `None` for an empty (keep-alive) line or anything that isn't a JSON object with `t`.
pub fn relay_event(line: &str) -> Option<(String, bool)> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let mut v: serde_json::Map<String, serde_json::Value> = serde_json::from_str(line).ok()?;
    let t = v.remove("t")?;
    let over = t == "over";
    v.insert("type".into(), t);
    Some((serde_json::Value::Object(v).to_string(), over))
}

fn valid_stream_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn mm_unavailable(e: impl std::fmt::Display) -> ApiError {
    tracing::warn!("mm unavailable for spectating: {e}");
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "mm_unavailable",
        "The matchmaking server is not answering. Try again later.",
    )
}

fn ended() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "not_found", "This game has ended.")
}

async fn entry(state: &AppState, id: &str) -> ApiResult<LiveEntry> {
    if !valid_stream_id(id) {
        return Err(ended());
    }
    let status = state.mm_status.get().await.map_err(mm_unavailable)?;
    status.live.into_iter().find(|e| e.id == id).ok_or_else(ended)
}

/// `GET /v1/live`: the live games, newest first, each with its spectator count. A mod's games only with `?builds=1`.
pub async fn list(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.live.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let status = state.mm_status.get().await.map_err(mm_unavailable)?;
    Ok(Json(json!({ "games": games(&state, status, q.builds).await })))
}

/// The live games feed (`crate::feeds`): `GET /v1/live?builds=1`'s answer, with mm's snapshot `status`.
pub async fn feed(state: &AppState, status: common::rooms::MmStatus) {
    let list = json!({ "games": games(state, status, Some(1)).await });
    if let serde_json::Value::Object(list) = list {
        state.social.send_live(list, std::time::Instant::now());
    }
}

/// The live games of `status`, newest first, each with its spectator count, its players' ranks and flags, and the
/// tournament whose set it is.
async fn games(state: &AppState, status: common::rooms::MmStatus, builds: Option<u8>) -> Vec<LiveEntry> {
    let counts = state.live.counts();
    let sets = status.tournament_rooms;
    let mut games: Vec<LiveEntry> = status
        .live
        .into_iter()
        .filter(|e| watchable(e, builds))
        .map(|mut e| {
            e.spectators = Some(counts.get(&e.id).copied().unwrap_or(0) as u32);
            e
        })
        .collect();
    crate::staging_fake::spectators(&mut games);
    // The list still goes out without them if the ratings or flags can't be read.
    let (ratings, flags, tournaments) = tokio::join!(
        placed_ratings(&state.pool, &games),
        flags_of(&state.pool, &games),
        tournaments_of(&state.pool, &games, &sets)
    );
    match tournaments {
        Ok(tournaments) => {
            for g in &mut games {
                g.tournament = g.room.as_ref().and_then(|room| tournaments.get(room)).cloned();
            }
        }
        Err(e) => tracing::warn!("reading the live games' tournaments failed: {e}"),
    }
    match ratings {
        Ok(ratings) => fill_ratings(&mut games, &ratings),
        Err(e) => tracing::warn!("reading the live players' ratings failed: {e}"),
    }
    match flags {
        Ok(flags) => fill_flags(&mut games, &flags),
        Err(e) => tracing::warn!("reading the live players' flags failed: {e}"),
    }
    games
}

/// The tournaments whose sets the live games' rooms are, by the room's code. `sets`: the rooms mm keeps for sets.
async fn tournaments_of(
    pool: &sqlx::PgPool,
    games: &[LiveEntry],
    sets: &[common::rooms::TournamentRoomStatus],
) -> sqlx::Result<HashMap<String, LiveTournament>> {
    let live: Vec<(&str, (&str, i16, u32))> = sets
        .iter()
        .filter(|set| games.iter().any(|g| g.room.as_deref() == Some(set.code.as_str())))
        .filter_map(|set| Some((set.code.as_str(), crate::tournaments::played::parse_key(&set.key)?)))
        .collect();
    if live.is_empty() {
        return Ok(HashMap::new());
    }
    let codes: Vec<&str> = live.iter().map(|(_, (code, _, _))| *code).collect();
    let rows: Vec<(String, i16, String, String)> = sqlx::query_as(
        "SELECT t.code, e.event, t.name, e.name FROM tournaments t
         JOIN tournament_events e ON e.code = t.code WHERE t.code = ANY($1)",
    )
    .bind(&codes)
    .fetch_all(pool)
    .await?;
    Ok(live
        .into_iter()
        .filter_map(|(room, (code, event, set))| {
            let (_, _, name, event_name) = rows.iter().find(|(c, e, _, _)| c == code && *e == event)?;
            let (code, name, event_name) = (code.to_string(), name.clone(), event_name.clone());
            Some((room.to_string(), LiveTournament { code, name, event, event_name, set }))
        })
        .collect())
}

/// A placed player's Ranked rating and rank.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub rating: f64,
    pub rank: Option<common::spectate::LiveRank>,
}

/// A `ratings` row of a live player: uid, ladder, rating, stored rank and rating deviation.
type LadderRow = (Uuid, String, f64, Option<i16>, Option<f64>);

/// A live game's ladder: `ratings.game` of its build (`''` for Project+).
fn ladder_of(e: &LiveEntry) -> String {
    e.build.clone().unwrap_or_default()
}

/// The Ranked ratings and ranks of the live games' placed players in each game's own ladder (a mod's game shows its
/// players' rank in that mod, games-review.md §8), by (player, ladder); a player still placing has neither, as on
/// the leaderboard.
async fn placed_ratings(pool: &sqlx::PgPool, games: &[LiveEntry]) -> sqlx::Result<HashMap<(Uuid, String), Placed>> {
    let mut uids: Vec<Uuid> =
        games.iter().flat_map(|g| &g.players).filter_map(|p| Uuid::parse_str(&p.uid).ok()).collect();
    uids.sort_unstable();
    uids.dedup();
    if uids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut ladders: Vec<String> = games.iter().map(ladder_of).collect();
    ladders.sort_unstable();
    ladders.dedup();
    let rows: Vec<LadderRow> = sqlx::query_as(
        "SELECT uid, game, rating, rank, rd FROM ratings WHERE uid = ANY($1) AND sets_played >= $2 AND game = ANY($3)",
    )
    .bind(&uids)
    .bind(common::ranked::PLACEMENT_SETS as i32)
    .bind(&ladders)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(uid, game, rating, rank, rd)| {
            let rank = crate::ranked::RankView::of(crate::ranked::stored_tier(rank, rd).rank)
                .map(|r| common::spectate::LiveRank { tier: r.tier.to_string(), division: r.division });
            ((uid, game), Placed { rating, rank })
        })
        .collect())
}

/// Every player gets their rating in the game's ladder (none while placing) and their rank (null while placing).
fn fill_ratings(games: &mut [LiveEntry], ratings: &HashMap<(Uuid, String), Placed>) {
    for g in games.iter_mut() {
        let ladder = ladder_of(g);
        for p in &mut g.players {
            let placed = Uuid::parse_str(&p.uid).ok().and_then(|uid| ratings.get(&(uid, ladder.clone())));
            p.rating = placed.map(|r| r.rating);
            p.rank = Some(placed.and_then(|r| r.rank.clone()));
        }
    }
}

/// The live games' players' flags, for those whose profile shows one.
async fn flags_of(pool: &sqlx::PgPool, games: &[LiveEntry]) -> sqlx::Result<HashMap<Uuid, String>> {
    let mut uids: Vec<Uuid> =
        games.iter().flat_map(|g| &g.players).filter_map(|p| Uuid::parse_str(&p.uid).ok()).collect();
    uids.sort_unstable();
    uids.dedup();
    let tags = crate::profile::name_tags(pool, &uids).await?;
    Ok(tags.into_iter().filter_map(|(uid, t)| t.country.map(|c| (uid, c))).collect())
}

/// Every player with a flag shown gets it; the others none.
fn fill_flags(games: &mut [LiveEntry], flags: &HashMap<Uuid, String>) {
    for p in games.iter_mut().flat_map(|g| &mut g.players) {
        p.country = Uuid::parse_str(&p.uid).ok().and_then(|uid| flags.get(&uid).cloned());
    }
}

#[derive(Debug, Deserialize)]
pub struct WatchQuery {
    pub game: Option<u32>,
    pub chunk: Option<u32>,
    /// The launcher plays a stream on its build's card ([`LiveEntry::build`]): see [`ListQuery::builds`].
    #[serde(default)]
    pub builds: Option<u8>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ListQuery {
    /// `1`: the launcher plays a mod's stream on that build's card (`LiveEntry::build`, docs/design/every-game.md).
    /// Launchers before it (0.2.34 and older) would play it on Project+'s card, so they are not given mods' games
    /// (games-review.md §8).
    #[serde(default)]
    pub builds: Option<u8>,
}

/// Whether a launcher may watch this game: Project+'s, or a mod's when it plays builds ([`ListQuery::builds`]).
pub fn watchable(e: &LiveEntry, builds: Option<u8>) -> bool {
    e.build.as_deref().is_none_or(str::is_empty) || builds == Some(1)
}

/// A spectator's events; leaves the stream when the response is dropped.
struct WatchStream {
    rx: mpsc::Receiver<String>,
    hub: Arc<LiveHub>,
    stream: String,
    conn: u64,
}

impl futures_core::Stream for WatchStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|ev| ev.map(|data| Ok(Event::default().data(data))))
    }
}

impl Drop for WatchStream {
    fn drop(&mut self) {
        self.hub.unwatch(&self.stream, self.conn, Instant::now());
    }
}

/// `GET /v1/live/{id}/watch?game=&chunk=`: server-sent events (`welcome`, mm's relay lines,
/// `chat`, `spectators`). A player of the game may not watch it.
pub async fn watch(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<WatchQuery>,
    headers: HeaderMap,
) -> ApiResult<impl IntoResponse> {
    let user = current_user(&state, &headers).await?;
    let uid = user.uid.to_string();
    let who = author_of(&state, &user);
    let mut entry = entry(&state, &id).await?;
    if entry.players.iter().any(|p| p.uid == uid) {
        return Err(ApiError::forbidden("playing", "You're playing in this game."));
    }
    if !watchable(&entry, q.builds) {
        return Err(ApiError::forbidden("update", "Update the launcher to watch this game."));
    }
    let resp = state.mm_status.open_live(&id, q.game, q.chunk).await.map_err(mm_unavailable)?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Err(ended());
    }
    if !resp.status().is_success() {
        return Err(mm_unavailable(resp.status()));
    }
    let Watching { conn, tx, rx, chat, count, names } = state.live.watch(&id, &who, Instant::now())?;
    entry.spectators = Some(count as u32);
    let welcome =
        json!({"type": "welcome", "stream": entry, "you": uid, "chat": chat, "spectators": names}).to_string();
    let _ = tx.try_send(welcome);
    tokio::spawn(pump(resp, tx, state.live.clone(), id.clone(), conn));
    let events = WatchStream { rx, hub: state.live.clone(), stream: id, conn };
    let sse = Sse::new(events).keep_alive(KeepAlive::new().interval(crate::social::KEEP_ALIVE).text("ping"));
    Ok(([(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"))], sse))
}

/// Passes mm's relay lines to one spectator until the stream is over, mm goes away, or the
/// spectator does.
async fn pump(mut resp: reqwest::Response, tx: mpsc::Sender<String>, hub: Arc<LiveHub>, stream: String, conn: u64) {
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let next = match tokio::time::timeout(MM_SILENCE, resp.chunk()).await {
            Ok(Ok(Some(bytes))) => bytes,
            Ok(Ok(None)) | Ok(Err(_)) | Err(_) => break,
        };
        buf.extend_from_slice(&next);
        // A line is at most a chunk's base64 (64 KiB → ~88 KiB): anything far longer is not mm.
        if buf.len() > 1 << 20 {
            tracing::warn!(%stream, "mm relay line too long");
            break;
        }
        let mut over = false;
        while let Some(nl) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=nl).collect();
            let Ok(text) = std::str::from_utf8(&line) else { continue };
            if let Some((event, is_over)) = relay_event(text) {
                if tx.send(event).await.is_err() {
                    return hub.unwatch(&stream, conn, Instant::now());
                }
                over |= is_over;
            }
        }
        if over {
            break;
        }
    }
    hub.unwatch(&stream, conn, Instant::now());
}

#[derive(Debug, Deserialize)]
pub struct SpectatorsQuery {
    /// The page's start: the last page's `next` (none: from the first who came).
    pub after: Option<String>,
    pub limit: Option<usize>,
}

/// `GET /v1/live/{id}/spectators?after=&limit=`: who watches, a page at a time (the chat window's
/// Spectators list, which loads more as it is scrolled). Only a spectator of the stream may ask.
/// `{"count", "spectators": [{uid, displayName, connectCode}], "next": "<after>" | null}`.
pub async fn spectators(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SpectatorsQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    let after = match q.after.as_deref() {
        None | Some("") => 0,
        Some(a) => a.parse::<u64>().map_err(|_| LiveError::Invalid)?,
    };
    let limit = q.limit.unwrap_or(PAGE_DEFAULT);
    let (count, names, next) = state.live.spectators(&id, &user.uid.to_string(), after, limit, Instant::now())?;
    Ok(Json(json!({ "count": count, "spectators": names, "next": next.map(|n| n.to_string()) })))
}

#[derive(Debug, Deserialize)]
pub struct ChatBody {
    pub text: String,
}

/// An account as spectator chat names it.
fn author_of(state: &AppState, user: &UserRow) -> Author {
    let profile = me(state, user);
    Author {
        uid: user.uid.to_string(),
        display_name: user.display_name.clone(),
        connect_code: profile.connect_code.unwrap_or_default(),
    }
}

/// `POST /v1/live/{id}/chat`: a line to the stream's spectators (the sender must be watching).
/// The answer is the line as sent, `{"line": ...}`: the same one the watch streams get.
pub async fn chat(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ChatBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    if body.text.len() > 4096 {
        return Err(LiveError::Invalid.into());
    }
    let author = author_of(&state, &user);
    let line = state.live.chat(&id, &author, &body.text, user.chat_muted_at.is_some(), Instant::now())?;
    Ok(Json(json!({ "line": line })))
}

#[derive(Debug, Deserialize)]
pub struct ReportBody {
    pub line: u64,
    #[serde(default)]
    pub reason: String,
}

/// `POST /v1/live/{id}/report`: stores the line and its context from accounts' own copy, so no
/// signatures are needed (`verified` counts every line).
pub async fn report(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ReportBody>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let (author, lines) = state.live.report_lines(&id, body.line, &user.uid.to_string(), Instant::now())?;
    let reported = uuid::Uuid::parse_str(&author).map_err(|_| LiveError::NoLine)?;
    let messages: Vec<serde_json::Value> = lines
        .iter()
        .map(|l| {
            json!({
                "seq": l.id,
                "text": format!("{} ({}): {}", l.display_name, l.connect_code, l.text),
                "raw": l.text.bytes().map(|b| format!("{b:02x}")).collect::<String>(),
                "sig": "",
                "verified": true,
            })
        })
        .collect();
    let n = messages.len() as i32;
    let row = common::db::NewChatReport {
        reporter: user.uid,
        reported,
        group_id: format!("spectate-{id}"),
        reason: common::chat::clean_text(body.reason.as_bytes(), 200).unwrap_or_default(),
        messages: serde_json::Value::Array(messages),
        verified: n,
        total: n,
    };
    common::db::insert_chat_report(&state.pool, &row).await.map_err(|e| {
        tracing::error!("storing a spectator chat report failed: {e}");
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "Couldn't send the report. Try again later.")
    })?;
    tracing::info!(reporter = %user.uid, %reported, stream = %id, "spectator chat report stored");
    Ok(StatusCode::NO_CONTENT)
}

/// Sends spectator counts and forgets old chats, every [`COUNT_EVERY`].
pub async fn ticker(hub: Arc<LiveHub>) {
    loop {
        tokio::time::sleep(COUNT_EVERY).await;
        hub.tick(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn author(n: u8) -> Author {
        Author { uid: format!("u{n}"), display_name: format!("name{n}"), connect_code: format!("C#{n}") }
    }

    fn events(rx: &mut mpsc::Receiver<String>) -> Vec<serde_json::Value> {
        let mut v = Vec::new();
        while let Ok(e) = rx.try_recv() {
            v.push(serde_json::from_str(&e).unwrap());
        }
        v
    }

    #[test]
    fn chat_reaches_every_spectator_of_the_stream_only() {
        let hub = LiveHub::new(true);
        let now = Instant::now();
        let mut a = hub.watch("s1", &author(1), now).unwrap().rx;
        let w = hub.watch("s1", &author(2), now).unwrap();
        let (mut b, n) = (w.rx, w.count);
        let mut other = hub.watch("s2", &author(3), now).unwrap().rx;
        assert_eq!(n, 2);
        hub.chat("s1", &author(1), "  hi\u{200b} there ", false, now).unwrap();
        for rx in [&mut a, &mut b] {
            let ev = events(rx);
            assert_eq!(ev.len(), 1);
            assert_eq!(ev[0]["type"], "chat");
            assert_eq!(ev[0]["line"]["text"], "hi there");
            assert_eq!(ev[0]["line"]["displayName"], "name1");
        }
        assert!(events(&mut other).is_empty());
        // Not watching that stream: refused.
        assert_eq!(hub.chat("s1", &author(3), "x", false, now), Err(LiveError::NotWatching));
        assert_eq!(hub.chat("s1", &author(1), "\u{200b} ", false, now), Err(LiveError::Invalid));
    }

    /// A muted spectator (`pp-admin mute`) sees its own line as sent; nobody else gets it, and
    /// late joiners don't either.
    #[test]
    fn a_muted_spectators_lines_reach_only_itself() {
        let hub = LiveHub::new(true);
        let now = Instant::now();
        let mut a = hub.watch("s1", &author(1), now).unwrap().rx;
        let mut b = hub.watch("s1", &author(2), now).unwrap().rx;
        events(&mut a);
        events(&mut b);
        hub.chat("s1", &author(1), "psst", true, now).unwrap();
        let ev = events(&mut a);
        assert_eq!((ev.len(), ev[0]["line"]["text"].as_str()), (1, Some("psst")));
        assert!(events(&mut b).is_empty());
        let mut c = hub.watch("s1", &author(3), now).unwrap().rx;
        assert!(events(&mut c).iter().all(|e| e["type"] != "chat"));
    }

    #[test]
    fn a_late_joiner_gets_the_last_lines() {
        let hub = LiveHub::new(false);
        let mut now = Instant::now();
        let _w = hub.watch("s", &author(1), now).unwrap();
        for i in 0..30 {
            now += Duration::from_secs(1);
            hub.chat("s", &author(1), &format!("line {i}"), false, now).unwrap();
        }
        let lines = hub.watch("s", &author(2), now).unwrap().chat;
        assert_eq!(lines.len(), WELCOME_LINES);
        assert_eq!(lines.last().unwrap().text, "line 29");
        assert_eq!(lines[0].text, "line 10");
    }

    #[test]
    fn the_stream_cap_and_account_limits() {
        let hub = LiveHub::new(true);
        let now = Instant::now();
        let _w: Vec<_> = (1..=7u8).map(|n| hub.watch("s", &author(n), now).unwrap()).collect();
        for n in 1..=5u8 {
            hub.chat("s", &author(n), "hello", false, now).unwrap();
        }
        assert_eq!(hub.chat("s", &author(6), "hello", false, now), Err(LiveError::Busy));
        let later = now + Duration::from_secs(1);
        hub.chat("s", &author(6), "hello", false, later).unwrap();
        // One account: 5 in 5 s.
        let mut t = later;
        for _ in 0..4 {
            t += Duration::from_millis(250);
            hub.chat("s", &author(7), "x", false, t).unwrap();
        }
        t += Duration::from_millis(250);
        hub.chat("s", &author(7), "x", false, t).unwrap();
        t += Duration::from_millis(250);
        assert!(matches!(hub.chat("s", &author(7), "x", false, t), Err(LiveError::TooFast(_))));
    }

    #[test]
    fn slow_mode_grows_with_the_crowd() {
        assert_eq!(slow_mode(50), None);
        assert_eq!(slow_mode(51), Some(Duration::from_secs(3)));
        assert_eq!(slow_mode(201), Some(Duration::from_secs(10)));
        let hub = LiveHub::new(false);
        let now = Instant::now();
        let mut keep = Vec::new();
        for n in 0..60 {
            keep.push(hub.watch("s", &author(n), now).unwrap());
        }
        let a = Author { uid: "u1".into(), display_name: "a".into(), connect_code: "A#1".into() };
        hub.chat("s", &a, "one", false, now).unwrap();
        assert!(matches!(hub.chat("s", &a, "two", false, now + Duration::from_secs(2)), Err(LiveError::TooFast(_))));
        hub.chat("s", &a, "two", false, now + Duration::from_secs(3)).unwrap();
    }

    #[test]
    fn reports_take_the_line_and_its_context() {
        let hub = LiveHub::new(true);
        let mut now = Instant::now();
        let _w1 = hub.watch("s", &author(1), now).unwrap();
        let _w2 = hub.watch("s", &author(2), now).unwrap();
        let mut last = 0;
        for i in 0..25 {
            now += Duration::from_secs(2);
            last = hub.chat("s", &author(if i % 2 == 0 { 1 } else { 2 }), &format!("m{i}"), false, now).unwrap().id;
        }
        let (who, lines) = hub.report_lines("s", last, "u2", now).unwrap();
        assert_eq!(who, "u1");
        assert_eq!(lines.len(), REPORT_CONTEXT + 1);
        assert_eq!(lines.last().unwrap().text, "m24");
        assert_eq!(hub.report_lines("s", last, "u1", now), Err(LiveError::Invalid), "not your own line");
        assert_eq!(hub.report_lines("s", 999, "u2", now), Err(LiveError::NoLine));
    }

    #[test]
    fn counts_go_out_when_they_change_and_old_chats_are_forgotten() {
        let hub = LiveHub::new(false);
        let now = Instant::now();
        let w1 = hub.watch("s", &author(1), now).unwrap();
        let (c1, mut a) = (w1.conn, w1.rx);
        let w2 = hub.watch("s", &author(2), now).unwrap();
        let c2 = w2.conn;
        hub.tick(now);
        let names = json!([
            {"uid": "u1", "displayName": "name1", "connectCode": "C#1"},
            {"uid": "u2", "displayName": "name2", "connectCode": "C#2"},
        ]);
        assert_eq!(events(&mut a), vec![json!({"type": "spectators", "count": 2, "names": names})]);
        hub.tick(now);
        assert!(events(&mut a).is_empty());
        hub.unwatch("s", c2, now);
        hub.unwatch("s", c2, now);
        assert_eq!(hub.counts()["s"], 1);
        // Someone else came as u2 went: the same count, other names, so it goes out.
        let _w3 = hub.watch("s", &author(3), now).unwrap();
        hub.tick(now);
        let ev = events(&mut a);
        assert_eq!((ev.len(), ev[0]["count"].as_u64()), (1, Some(2)));
        assert_eq!(ev[0]["names"][1]["uid"], "u3");
        // Past the first NAMES_LISTED, comings and goings change only the count: no names sent.
        let crowd: Vec<_> = (10..=120u8).map(|n| hub.watch("s", &author(n), now).unwrap()).collect();
        hub.tick(now);
        assert!(events(&mut a)[0].get("names").is_some());
        hub.unwatch("s", crowd.last().unwrap().conn, now);
        hub.tick(now);
        assert_eq!(events(&mut a), vec![json!({"type": "spectators", "count": 112})]);
        for w in &crowd {
            hub.unwatch("s", w.conn, now);
        }
        hub.unwatch("s", _w3.conn, now);
        hub.unwatch("s", c1, now);
        hub.tick(now + FORGET_AFTER);
        assert!(hub.counts().is_empty());
    }

    /// Who watches: in the order they came, an account with two streams open once, at most
    /// [`NAMES_LISTED`]; the welcome has them too.
    #[test]
    fn spectators_are_named_once_each() {
        let hub = LiveHub::new(false);
        let now = Instant::now();
        let first = hub.watch("s", &author(7), now).unwrap();
        assert_eq!(first.names.len(), 1);
        assert_eq!((first.names[0].uid.as_str(), first.names[0].display_name.as_str()), ("u7", "name7"));
        let again = hub.watch("s", &author(7), now).unwrap();
        // One account watching twice is one spectator, in the count as in the list.
        assert_eq!((again.count, again.names.len()), (1, 1));
        let mut keep = vec![first, again];
        for n in 0..=200u8 {
            keep.push(hub.watch("s", &author(n), now).unwrap());
        }
        let last = keep.last().unwrap();
        assert_eq!(last.count, 201);
        assert_eq!(last.names.len(), NAMES_LISTED);
        assert_eq!(last.names[0].uid, "u7");
        assert_eq!(last.names[1].uid, "u0");
        // Another stream's spectators are not named here.
        let other = hub.watch("t", &author(9), now).unwrap();
        assert_eq!(other.names.len(), 1);
    }

    /// The Spectators list, a page at a time: every account once, in the order they came, and the
    /// pages go on where the last one ended even when others leave meanwhile.
    #[test]
    fn who_watches_comes_in_pages() {
        let hub = LiveHub::new(false);
        let now = Instant::now();
        let mut keep: Vec<_> = (0..=250u8).map(|n| hub.watch("s", &author(n), now).unwrap()).collect();
        keep.push(hub.watch("s", &author(5), now).unwrap()); // u5 twice
        assert_eq!(hub.spectators("s", "nobody", 0, 10, now), Err(LiveError::NotWatching));
        assert_eq!(hub.spectators("t", "u1", 0, 10, now), Err(LiveError::NotWatching));
        let (count, page, next) = hub.spectators("s", "u1", 0, 100, now).unwrap();
        assert_eq!((count, page.len()), (251, 100));
        assert_eq!((page[0].uid.as_str(), page[99].uid.as_str()), ("u0", "u99"));
        // Some of the first page and of the next leave: the next page starts after u99 all the same.
        hub.unwatch("s", keep[3].conn, now);
        hub.unwatch("s", keep[150].conn, now);
        let (_, page2, next2) = hub.spectators("s", "u1", next.unwrap(), 100, now).unwrap();
        assert_eq!(page2.len(), 100);
        assert_eq!((page2[0].uid.as_str(), page2[99].uid.as_str()), ("u100", "u200"));
        assert!(page2.iter().all(|n| n.uid != "u150"));
        // (At most PAGE_MAX a page, whatever is asked.)
        let (_, page3, next3) = hub.spectators("s", "u1", next2.unwrap(), 1000, now).unwrap();
        // The rest: u201 to u250; u5's second watch is not named again.
        assert_eq!((page3.len(), next3), (50, None));
        assert_eq!(page3.last().unwrap().uid, "u250");
    }

    /// The count is of accounts, whatever their connections (bug report #299: the eye said 5, the
    /// list named 2), in the welcome, the `spectators` event, the live list and the pages alike.
    #[test]
    fn the_count_is_the_accounts_watching() {
        let hub = LiveHub::new(false);
        let now = Instant::now();
        let mut a = hub.watch("s", &author(1), now).unwrap();
        let b: Vec<_> = (0..4).map(|_| hub.watch("s", &author(2), now).unwrap()).collect();
        assert_eq!((b[3].count, b[3].names.len()), (2, 2));
        assert_eq!(hub.counts()["s"], 2);
        assert_eq!(hub.spectators("s", "u1", 0, 10, now).unwrap().0, 2);
        while a.rx.try_recv().is_ok() {}
        hub.tick(now);
        assert_eq!(events(&mut a.rx)[0]["count"], 2);
        // Three of u2's connections end: still 2, so no new count goes out.
        for w in &b[..3] {
            hub.unwatch("s", w.conn, now);
        }
        hub.tick(now);
        assert!(events(&mut a.rx).iter().all(|e| e["count"] == 2));
        hub.unwatch("s", b[3].conn, now);
        hub.tick(now);
        assert_eq!(events(&mut a.rx).last().unwrap()["count"], 1);
    }

    #[test]
    fn relay_lines_become_events() {
        assert_eq!(relay_event(""), None);
        assert_eq!(relay_event("\n"), None);
        assert_eq!(relay_event("not json"), None);
        let (e, over) = relay_event(r#"{"t":"chunk","game":1,"i":0,"b":"AA=="}"#).unwrap();
        let v: serde_json::Value = serde_json::from_str(&e).unwrap();
        assert_eq!((v["type"].as_str(), v["i"].as_u64(), over), (Some("chunk"), Some(0), false));
        assert!(relay_event(r#"{"t":"over"}"#).unwrap().1);
        assert!(valid_stream_id("0123456789ab"));
        assert!(!valid_stream_id("0123456789aB"));
        assert!(!valid_stream_id("../status"));
    }

    #[test]
    fn placed_players_get_their_rating_and_the_others_none() {
        use common::spectate::LivePlayer;
        let placed = Uuid::from_bytes([1; 16]);
        let placing = Uuid::from_bytes([2; 16]);
        let player = |uid: String| LivePlayer { uid, rating: Some(1.0), ..Default::default() };
        let mut games = vec![LiveEntry {
            players: vec![player(placed.to_string()), player(placing.to_string()), player("not-a-uid".into())],
            ..Default::default()
        }];
        let gold = common::spectate::LiveRank { tier: "gold".into(), division: Some(2) };
        fill_ratings(
            &mut games,
            &HashMap::from([
                ((placed, String::new()), Placed { rating: 1523.5, rank: Some(gold) }),
                ((placing, "cobalt-1.34".into()), Placed { rating: 1700.0, rank: None }),
            ]),
        );
        let ratings: Vec<_> = games[0].players.iter().map(|p| p.rating).collect();
        assert_eq!(ratings, [Some(1523.5), None, None]);
        let json = serde_json::to_value(&games[0].players).unwrap();
        assert_eq!(json[0]["rating"], 1523.5);
        assert_eq!(json[0]["rank"], json!({"tier": "gold", "division": 2}));
        assert!(json[1].get("rating").is_none(), "no rating, no key: {json}");
        assert!(json[1]["rank"].is_null() && json[1].get("rank").is_some(), "placing: rank null: {json}");
        assert!(json[2]["rank"].is_null());
        // mm's entries have no rank key at all.
        let from_mm = serde_json::to_value(LivePlayer::default()).unwrap();
        assert!(from_mm.get("rank").is_none(), "{from_mm}");
    }

    /// A mod's game shows its players' rank in that mod, and only to launchers that play mods' streams.
    #[test]
    fn a_mods_game_has_its_own_ladder_and_needs_a_launcher_that_plays_builds() {
        use common::spectate::LivePlayer;
        let a = Uuid::from_bytes([1; 16]);
        let player = |uid: Uuid| LivePlayer { uid: uid.to_string(), ..Default::default() };
        let mut games = vec![
            LiveEntry { players: vec![player(a)], ..Default::default() },
            LiveEntry { players: vec![player(a)], build: Some("cobalt-1.34".into()), ..Default::default() },
        ];
        let at = |rating: f64| Placed { rating, rank: None };
        fill_ratings(
            &mut games,
            &HashMap::from([((a, String::new()), at(1500.0)), ((a, "cobalt-1.34".into()), at(1800.0))]),
        );
        assert_eq!((games[0].players[0].rating, games[1].players[0].rating), (Some(1500.0), Some(1800.0)));
        assert!(watchable(&games[0], None) && watchable(&games[0], Some(1)));
        assert!(!watchable(&games[1], None) && watchable(&games[1], Some(1)));
    }

    #[test]
    fn players_showing_a_flag_get_it_and_the_others_none() {
        use common::spectate::LivePlayer;
        let flagged = Uuid::from_bytes([1; 16]);
        let player = |uid: String| LivePlayer { uid, country: Some("xx".into()), ..Default::default() };
        let mut games = vec![LiveEntry {
            players: vec![player(flagged.to_string()), player(Uuid::from_bytes([2; 16]).to_string())],
            ..Default::default()
        }];
        fill_flags(&mut games, &HashMap::from([(flagged, "jp".to_string())]));
        let json = serde_json::to_value(&games[0].players).unwrap();
        assert_eq!(json[0]["country"], "jp");
        assert!(json[1].get("country").is_none(), "no flag, no key: {json}");
    }
}
