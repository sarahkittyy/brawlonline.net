//! Handing a room code from the launcher to the game (docs/rooms-protocol.md, "Launcher and game").
//!
//! Two small files in Dolphin's online folder (`<User>/Online/`, next to `user.json`, which
//! Dolphin already watches):
//!
//! - `join-room.json`, launcher -> game: `{version, id, code, createdAt}`. Written (atomically) when
//!   a room in the list is clicked. A running game picks it up, deletes it and jumps to the room's
//!   character select; a game that is starting reads it once it reaches the menus.
//! - `game-status.json`, game -> launcher: `{version, state, screen, room, updatedAt, pid,
//!   lastRequest, inputDelay, scene, game}` (`scene` and `game` for the Discord activity,
//!   ppo-social's Discord presence). Rewritten on every change and at least every 5 s. `state` is `idle` (menus, an
//!   idle online character select, a room) or `busy` (a match, a search, a single-player mode);
//!   `lastRequest` answers the last `join-room.json` by its `id`.
//!
//! A Direct request (a launcher invite to a Direct 1v1, docs/social-protocol.md §5) is the same
//! file with `{version, id, kind: "direct", connectCode, createdAt}`: the game goes to Direct's
//! character select and, on lock-in, searches that code. Every function here that takes a room code
//! also takes a connect code (`ABCD#123`) for that, and `CREATE_ROOM` for a create request
//! (`{version, id, kind: "create", ruleset?, createdAt}`: the game creates a room as WITH FRIENDS >
//! Create Room does, from Home's "Create room" button or a `brawlonline://room/create` link;
//! `ruleset` is the code in Home's ruleset box, absent for P+ default; docs/rulesets-protocol.md §4;
//! `public: false` makes the room private (the website's CREATE PRIVATE ROOM), absent public).
//! `QUEUE_UNRANKED` / `QUEUE_RANKED` / `QUEUE_TWOS` make a queue request (`{version, id, kind: "queue",
//! queue, createdAt}`, Home's Play unranked / Play ranked / Play 2v2): the game goes to that mode's
//! character select (2v2's: the player's party, docs/design/2v2.md). `QUEUE_UNRANKED_PAIRED` /
//! `QUEUE_RANKED_PAIRED` (a launcher search found the opponent, docs/design/every-game.md §6) add
//! `paired: true`: its search skips the waiting room. A Dolphin without it reads a plain queue request.
//!
//! Dolphin builds without this (everything before the rooms phase) write no status. Then the
//! launcher still writes the request, and when nothing answers it within a few seconds it takes
//! the request back and tells the player the code to type in game.

use crate::error::{DolphinError, DolphinResult};
use crate::hand_off_target::{is_code_of, is_queue_target, queue_of};
use crate::js::{date_now, date_parse, json_stringify_pretty, to_iso_string};
use crate::node_path;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::Arc;
use std::time::Duration;

pub use crate::hand_off_target::{is_room_code, CREATE_ROOM, QUEUE_RANKED, QUEUE_TWOS, QUEUE_UNRANKED};

pub const ROOM_REQUEST_FILE: &str = "join-room.json";
pub const GAME_STATUS_FILE: &str = "game-status.json";
/// A status older than this is from a game that is gone (or one that does not write it).
pub const STATUS_FRESH_MS: i64 = 15_000;
/// How long a running game has to answer a request.
pub const ACK_TIMEOUT_MS: i64 = 5_000;
const ACK_POLL_MS: u64 = 200;
/// A create is answered `accepted` at once and `failed` (same id) when mm refuses it, within about a
/// second ("Too many rooms. Wait a moment."). Slower failures (no server for 20 s) show in game.
pub const FAILED_WATCH_MS: i64 = 3_000;

/// `join-room.json`. A room request has `code`; the others a `kind` ("direct" with `connectCode`,
/// "create" with `ruleset?` and `public?: false`, "queue" with `queue` and `paired?: true`). The
/// fields are written in this order, the absent ones left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRequest {
    pub version: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruleset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friends: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paired: Option<bool>,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    Idle,
    Busy,
}

/// `GameStatus.lastRequest`: the game's answer to the last `join-room.json`, by its `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastRequest {
    pub id: String,
    /// "accepted", "refused" or "failed" (anything else the game wrote is kept as it is).
    pub result: String,
    pub message: Option<String>,
}

/// `game-status.json` as the game wrote it: an object whose `state` is `idle` or `busy`. The other
/// fields are read as they are needed (nothing more is checked).
#[derive(Debug, Clone, PartialEq)]
pub struct GameStatus(pub Map<String, Value>);

impl GameStatus {
    pub fn state(&self) -> GameState {
        if self.0.get("state").and_then(Value::as_str) == Some("busy") {
            GameState::Busy
        } else {
            GameState::Idle
        }
    }

    /// What the game shows: `menus`, `online-css`, `room`, `match`, `searching`, `single-player`, `other`.
    pub fn screen(&self) -> Option<&str> {
        self.0.get("screen").and_then(Value::as_str)
    }

    /// The room the player is in, if any.
    pub fn room(&self) -> Option<&str> {
        self.0.get("room").and_then(Value::as_str)
    }

    /// Whether the game's window is the one in front, when it says.
    pub fn focused(&self) -> Option<bool> {
        self.0.get("focused").and_then(Value::as_bool)
    }

    /// Whether an Unranked or Ranked search runs (`search`): from its start until the game is connected to the
    /// opponent, so also while it connects to one the server found, and on through a connect that fails.
    pub fn searching(&self) -> bool {
        self.0.get("search").is_some_and(Value::is_object)
    }

    pub fn updated_at(&self) -> Option<&str> {
        self.0.get("updatedAt").and_then(Value::as_str)
    }

    pub fn pid(&self) -> Option<f64> {
        self.0.get("pid").and_then(Value::as_f64)
    }

    pub fn last_request(&self) -> Option<LastRequest> {
        let answer = self.0.get("lastRequest")?.as_object()?;
        Some(LastRequest {
            id: answer.get("id")?.as_str()?.to_string(),
            result: answer.get("result").and_then(Value::as_str).unwrap_or_default().to_string(),
            message: answer.get("message").and_then(Value::as_str).map(str::to_string),
        })
    }

    /// The whole status as JSON.
    pub fn value(&self) -> Value {
        Value::Object(self.0.clone())
    }
}

/// What happened to a room click while the game runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
pub enum RoomHandOffResult {
    /// The game took the code and is going to the room.
    Accepted,
    /// The game is busy (a match, a search, a single-player mode): nothing was sent.
    Busy,
    /// The game read the request and said no (`message` is its reason, if it gave one).
    Refused {
        /// (Written `message: undefined` without one, as the page has always had it.)
        #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
        message: Option<String>,
    },
    /// No game answered (an older build, or a game stuck loading): the request was taken back.
    NoResponse,
    /// No netplay Dolphin is running: the caller starts one with Play.
    NotRunning,
    /// The open Dolphin plays another game (`game`: a Brawl Mods build's name, or Project Punch),
    /// which can't go to P+'s rooms: nothing was sent, the player closes it first (bug report #281).
    OtherGame { game: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatusRead {
    Missing,
    Stale { status: GameStatus },
    Fresh { status: GameStatus },
}

impl StatusRead {
    /// "missing", "stale" or "fresh".
    pub fn kind(&self) -> &'static str {
        match self {
            StatusRead::Missing => "missing",
            StatusRead::Stale { .. } => "stale",
            StatusRead::Fresh { .. } => "fresh",
        }
    }

    pub fn status(&self) -> Option<&GameStatus> {
        match self {
            StatusRead::Missing => None,
            StatusRead::Stale { status } | StatusRead::Fresh { status } => Some(status),
        }
    }
}

pub fn request_path(online_dir: &str) -> String {
    node_path::join(&[online_dir, ROOM_REQUEST_FILE])
}

pub fn status_path(online_dir: &str) -> String {
    node_path::join(&[online_dir, GAME_STATUS_FILE])
}

/// Connect codes: a 2-4 letter prefix, `#`, a number; 8 characters at most.
pub fn is_connect_code(code: &str) -> bool {
    // code.length <= 8 && /^[A-Z]{2,4}#[1-9][0-9]{0,3}$/
    let b = code.as_bytes();
    if b.len() > 8 {
        return false;
    }
    let letters = b.iter().take_while(|c| c.is_ascii_uppercase()).count();
    if !(2..=4).contains(&letters) || b.get(letters) != Some(&b'#') {
        return false;
    }
    let number = &b[letters + 1..];
    (1..=4).contains(&number.len()) && (b'1'..=b'9').contains(&number[0]) && number.iter().all(u8::is_ascii_digit)
}

/// Ruleset codes: 6 letters of the room codes' alphabet (docs/rulesets-protocol.md).
pub fn is_ruleset_code(code: &str) -> bool {
    is_code_of(code, 6)
}

/// A room code, a connect code (Direct), `CREATE_ROOM`, `QUEUE_UNRANKED` or `QUEUE_RANKED`.
pub fn is_hand_off_code(code: &str) -> bool {
    is_room_code(code) || is_connect_code(code) || code == CREATE_ROOM || is_queue_target(code)
}

/// Who can join a created room (docs/design/rooms.md §1.5, §1.6), as the page names them (hand_off_target.ts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomVisibility {
    Public,
    Friends,
    Invite,
    Private,
}

impl RoomVisibility {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "public" => Some(Self::Public),
            "friends" => Some(Self::Friends),
            "invite" => Some(Self::Invite),
            "private" => Some(Self::Private),
            _ => None,
        }
    }

    /// For the log.
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Friends => "friends only",
            Self::Invite => "invite only",
            Self::Private => "private",
        }
    }
}

/// Writes `join-room.json` atomically (a reader never sees half a file): a room request for a room
/// code, a Direct request for a connect code, a create request (with the ruleset code, if any) for
/// `CREATE_ROOM`, a queue request for `QUEUE_UNRANKED` / `QUEUE_RANKED`.
///
/// `now`: milliseconds (`Date.now()`), the request's `createdAt`.
pub async fn write_room_request(
    online_dir: &str,
    code: &str,
    now: i64,
    ruleset: Option<&str>,
    visibility: Option<RoomVisibility>,
) -> DolphinResult<RoomRequest> {
    if !is_hand_off_code(code) {
        return Err(DolphinError::new(format!("Not a room or connect code: {code}")));
    }
    if let Some(ruleset) = ruleset {
        if code != CREATE_ROOM || !is_ruleset_code(ruleset) {
            return Err(DolphinError::new(format!("Not a ruleset code for a create request: {ruleset}")));
        }
    }
    let visibility = visibility.unwrap_or(RoomVisibility::Public);
    if visibility != RoomVisibility::Public && code != CREATE_ROOM {
        return Err(DolphinError::new(format!("Only a create request can be private: {code}")));
    }
    let id = uuid::Uuid::new_v4().to_string();
    let created_at = to_iso_string(now);
    let mut req = RoomRequest {
        version: 1,
        id: id.clone(),
        kind: None,
        code: None,
        connect_code: None,
        ruleset: None,
        public: None,
        friends: None,
        invite: None,
        queue: None,
        paired: None,
        created_at,
    };
    if code == CREATE_ROOM {
        req.kind = Some("create".into());
        req.ruleset = ruleset.map(str::to_string);
        // A game from before friends only and invite only reads `public` alone: a private room, never a listed one.
        req.public = (visibility != RoomVisibility::Public).then_some(false);
        req.friends = (visibility == RoomVisibility::Friends).then_some(true);
        req.invite = (visibility == RoomVisibility::Invite).then_some(true);
    } else if is_queue_target(code) {
        let target = queue_of(code);
        req.kind = Some("queue".into());
        req.queue = Some(target.queue);
        req.paired = target.paired.then_some(true);
    } else if is_room_code(code) {
        req.code = Some(code.to_string());
    } else {
        req.kind = Some("direct".into());
        req.connect_code = Some(code.to_string());
    }
    let file = request_path(online_dir);
    let tmp = format!("{file}.{id}.tmp");
    tokio::fs::write(&tmp, json_stringify_pretty(&req, 2)).await.map_err(|e| DolphinError::fs(&e, "open", &tmp))?;
    ppo_common::node_fs::rename(&tmp, &file).await.map_err(DolphinError::from)?;
    Ok(req)
}

/// Removes `join-room.json` if it is still this request (or any request, without `id`).
pub async fn clear_room_request(online_dir: &str, id: Option<&str>) -> bool {
    let file = request_path(online_dir);
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        let Ok(bytes) = tokio::fs::read(&file).await else {
            return false;
        };
        let Ok(current) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) else {
            return false;
        };
        match &current {
            // (`current.id` of null: false too.)
            Value::Null => return false,
            other => {
                if other.get("id").and_then(Value::as_str) != Some(id) {
                    return false;
                }
            }
        }
    }
    ppo_common::node_fs::unlink_path(&file).await.is_ok()
}

/// A file written this long before it was read is not written again with the same modified time: the file clock's
/// tick (about 16 ms on NTFS, a few ms on Linux) is well under it.
const STATUS_SETTLED: Duration = Duration::from_millis(200);

/// One read of a `game-status.json`: the file's size and modified time then, and what it held (`None`: not a status).
struct CachedStatus {
    len: u64,
    modified: std::time::SystemTime,
    status: Option<Map<String, Value>>,
}

/// The last read of each `game-status.json`, by path. Several loops read the file while a game runs (the game switch
/// request, the snapshot request, Discord's activity, the last online delay, EmissaryRecomp's update watch); the game
/// writes it at most every 5 s or when it changes (Rooms.cpp, a new file each time), so most of their reads find it as
/// it was and are answered from here without reading and parsing it again (board card, 2026-12-15).
static STATUS_CACHE: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, CachedStatus>>> = std::sync::LazyLock::new(Default::default);

/// `game-status.json`'s object when it is a status (its `state` idle or busy), read again only when its size or
/// modified time moved since a read made once the file had settled ([`STATUS_SETTLED`]).
async fn status_object(path: String) -> Option<Map<String, Value>> {
    let meta = ppo_common::fs_stat::metadata_async(&path).await.ok();
    let stat_at = std::time::SystemTime::now();
    let stamp = meta.as_ref().and_then(|m| Some((m.len(), m.modified().ok()?)));
    if let Some((len, modified)) = stamp {
        let cache = STATUS_CACHE.lock().unwrap();
        if let Some(c) = cache.get(&path).filter(|c| c.len == len && c.modified == modified) {
            return c.status.clone();
        }
    } else {
        STATUS_CACHE.lock().unwrap().remove(&path);
        if meta.is_none() {
            return None;
        }
    }
    let bytes = tokio::fs::read(&path).await.ok()?;
    let status = match serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) {
        Ok(Value::Object(status)) if matches!(status.get("state").and_then(Value::as_str), Some("idle") | Some("busy")) => Some(status),
        _ => None,
    };
    // Kept only when the file was older than a file clock tick at the stat: a later write then has a later time.
    if let Some((len, modified)) = stamp {
        let settled = stat_at.duration_since(modified).is_ok_and(|age| age >= STATUS_SETTLED);
        let mut cache = STATUS_CACHE.lock().unwrap();
        if settled {
            cache.insert(path, CachedStatus { len, modified, status: status.clone() });
        } else {
            cache.remove(&path);
        }
    }
    status
}

/// Reads `game-status.json`. Anything unreadable counts as missing. `now`: `Date.now()`.
pub async fn read_game_status(online_dir: &str, now: i64) -> StatusRead {
    let Some(status) = status_object(status_path(online_dir)).await else {
        return StatusRead::Missing;
    };
    let status = GameStatus(status);
    let at = status.updated_at().map(date_parse).unwrap_or(f64::NAN);
    if !at.is_finite() || now as f64 - at > STATUS_FRESH_MS as f64 {
        return StatusRead::Stale { status };
    }
    StatusRead::Fresh { status }
}

pub type SleepFn = Arc<dyn Fn(u64) -> BoxFuture<'static, ()> + Send + Sync>;
pub type NowFn = Arc<dyn Fn() -> i64 + Send + Sync>;

pub(crate) fn default_sleep() -> SleepFn {
    Arc::new(|ms| Box::pin(tokio::time::sleep(Duration::from_millis(ms))))
}

pub(crate) fn default_now() -> NowFn {
    Arc::new(date_now)
}

#[derive(Clone, Default)]
pub struct HandOffOptions {
    /// A create request's ruleset code (absent: P+ default).
    pub ruleset: Option<String>,
    /// Who can join a create request's room (absent: public).
    pub visibility: Option<RoomVisibility>,
    pub ack_timeout_ms: Option<i64>,
    /// How long to keep watching after `accepted` (default: a create's FAILED_WATCH_MS, else 0).
    pub watch_after_accept_ms: Option<i64>,
    pub poll_ms: Option<u64>,
    pub sleep: Option<SleepFn>,
    pub now: Option<NowFn>,
}

/// A game that is playing or searching ("Finish your current game first."). `busy` on another screen
/// (`other`: a menu page under the main menu's, a rules or controls page) is the game's to answer:
/// it says "Go back to the menus first." there, which the launcher showed as "Finish your current
/// game first." (bug report #224, on the main menu's VERSUS page).
pub fn is_busy(status: &GameStatus) -> bool {
    status.state() == GameState::Busy && status.screen() != Some("other")
}

/// Hands `code` (a room code, or a connect code for Direct) to a running game: refuses at once when its status says busy, else writes the
/// request and waits for the game's answer. Without an answer the request is taken back, so a later
/// game start does not act on it.
pub async fn hand_off_room(online_dir: &str, code: &str, opts: HandOffOptions) -> DolphinResult<RoomHandOffResult> {
    let sleep = opts.sleep.clone().unwrap_or_else(default_sleep);
    let now = opts.now.clone().unwrap_or_else(default_now);
    let before = read_game_status(online_dir, now()).await;
    if let StatusRead::Fresh { status } = &before {
        if is_busy(status) {
            return Ok(RoomHandOffResult::Busy);
        }
    }
    let req = write_room_request(online_dir, code, now(), opts.ruleset.as_deref(), opts.visibility).await?;
    let deadline = now() + opts.ack_timeout_ms.unwrap_or(ACK_TIMEOUT_MS);
    while now() < deadline {
        sleep(opts.poll_ms.unwrap_or(ACK_POLL_MS)).await;
        let s = read_game_status(online_dir, now()).await;
        let answer = s.status().and_then(GameStatus::last_request);
        if let Some(answer) = answer.filter(|a| a.id == req.id) {
            return Ok(match answer.result.as_str() {
                "accepted" => {
                    let default_ms = if code == CREATE_ROOM { FAILED_WATCH_MS } else { 0 };
                    watch_after_accept(online_dir, &req.id, &opts, default_ms).await
                }
                "refused" => match &s {
                    StatusRead::Fresh { status } if is_busy(status) => RoomHandOffResult::Busy,
                    _ => RoomHandOffResult::Refused { message: answer.message },
                },
                _ => RoomHandOffResult::Refused { message: answer.message },
            });
        }
    }
    clear_room_request(online_dir, Some(&req.id)).await;
    Ok(RoomHandOffResult::NoResponse)
}

/// Keeps reading the status for `watchMs` after `accepted`: a `failed` for the same request wins.
async fn watch_after_accept(online_dir: &str, id: &str, opts: &HandOffOptions, default_ms: i64) -> RoomHandOffResult {
    let sleep = opts.sleep.clone().unwrap_or_else(default_sleep);
    let now = opts.now.clone().unwrap_or_else(default_now);
    let until = now() + opts.watch_after_accept_ms.unwrap_or(default_ms);
    while now() < until {
        sleep(opts.poll_ms.unwrap_or(ACK_POLL_MS)).await;
        let s = read_game_status(online_dir, now()).await;
        let answer = s.status().and_then(GameStatus::last_request);
        if let Some(answer) = answer {
            if answer.id == id && answer.result != "accepted" {
                return RoomHandOffResult::Refused { message: answer.message };
            }
        }
    }
    RoomHandOffResult::Accepted
}
