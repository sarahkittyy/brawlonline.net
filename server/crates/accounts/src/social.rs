//! The launcher's social features (`docs/social-protocol.md`): who is online, end-to-end
//! encrypted direct messages and room invites.
//!
//! A logged-in launcher holds one `GET /v1/social/stream` open (server-sent events). The stream
//! is the launcher's presence: while it is open the player is listed as online, and every event
//! for the player arrives on it. Sending is ordinary requests (`POST /v1/social/dm`,
//! `POST /v1/social/invite`). One stream per account: a second one (another launcher logged in
//! to the same account) replaces the first, which gets `replaced` and ends. A launcher's own
//! reconnect (`X-Social-Resume`) takes the stream from another launcher only when that one does
//! not answer a `check` (bug report #835: a sleeping Mac's reconnects, every time macOS woke it
//! for a moment, took chat from the PC in use).
//!
//! The hub lives in this process's memory, like mm's rooms: accounts runs as one process. A DM is
//! a box sealed to the recipient's session key (the chat crypto of `docs/chat-protocol.md` §4),
//! so accounts relays bytes it can't read. Invites name the inviter's room, which only mm knows:
//! accounts reads where every room player is from mm's status snapshot (`MmStatus::members`, and
//! `MmStatus::mod_members` for Other Games rooms), and [`room_watcher`] tells each launcher when its
//! own player's room changes.
//!
//! Events are queued per stream, bounded: a launcher that stops reading is dropped (its stream
//! ends, it reconnects) instead of the queue growing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use axum::Json;
use common::chat::{decode_hex, decode_hex_exact, is_uid, parse_identity_key, verify_kx, MAX_BOX_BYTES, MIN_BOX_BYTES};
use common::mods::PublicModRoom;
use common::ratelimit::{RateLimiter, Window};
use common::rooms::{ModRoomMember, RoomMember};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::sync::mpsc;

use crate::api::{current_user, me};
use crate::error::{ApiError, ApiResult};
use crate::global_chat::{GlobalLine, CHAT_HISTORY, CHAT_WINDOWS};
use crate::notices::Notice;
use crate::AppState;

/// Events waiting for one launcher. A launcher reads them as they come; one that falls this far
/// behind is dropped.
pub const QUEUE: usize = 256;
/// Launchers connected at once.
pub const MAX_CLIENTS: usize = 5000;
/// A comment line keeps idle streams open through nginx (`proxy_read_timeout 30s`) and
/// Cloudflare (100 s).
pub const KEEP_ALIVE: Duration = Duration::from_secs(15);
/// How often [`room_watcher`] reads mm's status while launchers are connected.
pub const ROOM_POLL: Duration = Duration::from_secs(1);

/// Stream (re)connects per account: a launcher retries with a backoff, so this only stops loops.
const CONNECT_WINDOWS: [Window; 2] =
    [Window::new(10, Duration::from_secs(60)), Window::new(60, Duration::from_secs(3600))];
/// DMs per account, as mm's chat (`docs/chat-protocol.md` §3).
const DM_WINDOWS: [Window; 2] = [Window::new(5, Duration::from_secs(5)), Window::new(30, Duration::from_secs(60))];
/// Invites per account.
const INVITE_WINDOWS: [Window; 2] =
    [Window::new(10, Duration::from_secs(60)), Window::new(60, Duration::from_secs(3600))];
/// How long an invite can be answered.
pub const INVITE_TTL: Duration = Duration::from_secs(120);
/// Invites from one account to another.
const INVITE_PAIR_WINDOWS: [Window; 1] = [Window::new(1, Duration::from_secs(5))];
/// Chat reports per account (global chat lines and DMs together), as mm's `chat-report` and
/// spectator chat allow.
const REPORT_WINDOWS: [Window; 1] = [Window::new(5, Duration::from_secs(3600))];
/// Feed changes per account (`POST /v1/social/feeds`): each one turned on sends a whole list.
const FEED_WINDOWS: [Window; 2] =
    [Window::new(30, Duration::from_secs(60)), Window::new(300, Duration::from_secs(3600))];

pub const HEADER_CHAT_KEY: &str = "x-chat-key";
pub const HEADER_CHAT_KX: &str = "x-chat-kx";
pub const HEADER_CHAT_KX_SIG: &str = "x-chat-kx-sig";
/// `1` on a launcher's reconnect: its stream ended without the player asking (a lost connection,
/// a sleep, another launcher's `replaced`), so it doesn't take the account's stream from another
/// launcher that is still there.
pub const HEADER_SOCIAL_RESUME: &str = "x-social-resume";

/// How long a resume waits for the other launcher to answer its `check` before taking over.
pub const CHECK_WAIT: Duration = Duration::from_secs(10);
/// An answer to a `check` keeps the other launcher's stream for this long: resumes in it are
/// refused at once, and a `check` unanswered this long is sent again (the launcher may be back).
pub const ALIVE_FOR: Duration = Duration::from_secs(60);

/// The group id a launcher signs its session key under (`docs/social-protocol.md` §2).
pub fn session_group(uid: &str) -> String {
    format!("dm-{uid}")
}

/// The group id of a DM conversation: both uids in byte order.
pub fn dm_group(a: &str, b: &str) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    format!("dm-{lo}-{hi}")
}

/// A player online, as every launcher sees them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// The install's Ed25519 identity key (hex).
    pub id_key: String,
    /// This launcher session's X25519 key (hex), signed by `id_key` under [`session_group`].
    pub kx: String,
    pub kx_sig: String,
    /// When the account was made (not told to launchers): it gets no notification sent before.
    #[serde(skip)]
    pub created: chrono::DateTime<chrono::Utc>,
    /// Their flag and primary main, when they show them beside their name (`profile::NameTag`).
    #[serde(flatten)]
    pub tag: crate::profile::NameTag,
}

/// The inviter's room, as the invite shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnRoom {
    pub code: String,
    pub players: usize,
    pub open_slots: usize,
    pub mode: common::rooms::RoomMode,
    pub status: common::rooms::RoomStatus,
    pub joinable: bool,
    /// A 2v2 party (docs/design/2v2.md): the launcher's envelope says "Invite to your 2v2".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub twos: bool,
}

impl From<&RoomMember> for OwnRoom {
    fn from(m: &RoomMember) -> Self {
        OwnRoom {
            code: m.code.clone(),
            players: m.players,
            open_slots: m.open_slots,
            mode: m.mode,
            status: m.status,
            joinable: m.joinable,
            twos: m.twos,
        }
    }
}

/// The player's Other Games (Brawl Mods) room, as their launcher's envelope and an invite to it show
/// it (bug report #470: "no ability to invite directly to room"): its code, game and seats.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnModsRoom {
    pub code: String,
    /// The room's game, as the host's launcher names it (`build.name`).
    pub game: String,
    pub players: u8,
    pub open: u8,
    /// An open seat is empty.
    pub joinable: bool,
}

impl OwnModsRoom {
    fn of(room: &PublicModRoom) -> Self {
        OwnModsRoom {
            code: room.code.clone(),
            game: room.build.name.clone(),
            players: room.players,
            open: room.open,
            joinable: room.players < room.open,
        }
    }
}

/// Each Other Games room player's room by uid, from mm's members and room index.
pub fn mods_rooms_by_uid(members: &[ModRoomMember], index: &[PublicModRoom]) -> HashMap<String, OwnModsRoom> {
    let rooms: HashMap<&str, OwnModsRoom> = index.iter().map(|r| (r.code.as_str(), OwnModsRoom::of(r))).collect();
    members.iter().filter_map(|m| Some((m.uid.clone(), rooms.get(m.code.as_str())?.clone()))).collect()
}

/// A player as the queue box names them (the launcher's `SocialPlayer`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuePlayer {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// They play on a real Wii.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wii: bool,
    /// Their flag and primary main as their launcher's listing has them (none while it is offline).
    #[serde(flatten)]
    pub tag: crate::profile::NameTag,
}

impl From<&common::rooms::QueuePlayer> for QueuePlayer {
    fn from(p: &common::rooms::QueuePlayer) -> Self {
        QueuePlayer {
            uid: p.uid.clone(),
            display_name: p.display_name.clone(),
            connect_code: p.connect_code.clone(),
            wii: p.wii,
            tag: Default::default(),
        }
    }
}

/// The player's own search or match (`queue {queue}`, the launcher's sidebar queue box), from
/// mm's status (`MmStatus::searching`, `MmStatus::matched`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum QueueState {
    Searching {
        /// `unranked`, `ranked` or `twos`.
        mode: String,
        /// RFC 3339: when the search's ticket came.
        since: String,
        /// 2v2: the party's other player.
        #[serde(skip_serializing_if = "Option::is_none")]
        partner: Option<QueuePlayer>,
    },
    Playing {
        /// `direct`, `unranked`, `ranked` or `twos`.
        mode: String,
        /// The other side (2v2: both opponents).
        opponents: Vec<QueuePlayer>,
        /// The game number the players see.
        game: u32,
        /// Games won in the set so far: the player's side first.
        wins: [u32; 2],
        /// The match's stream in `GET /v1/live`, when it is listed.
        #[serde(rename = "liveId", skip_serializing_if = "Option::is_none")]
        live_id: Option<String>,
    },
}

impl QueueState {
    fn players_mut(&mut self) -> Vec<&mut QueuePlayer> {
        match self {
            QueueState::Searching { partner, .. } => partner.iter_mut().collect(),
            QueueState::Playing { opponents, .. } => opponents.iter_mut().collect(),
        }
    }
}

/// Every searching or matched player's [`QueueState`], by uid. A search comes before a match (a
/// new search leaves the match). The other side of a match: the other team once a game streamed
/// says who is on which (2v2); before that in 2v2, those not queued with the player (a pair stays
/// on one team, so two who searched alone face the pair), or the three others when all four
/// searched alone; in 1v1, the other player.
pub fn queue_states(
    searching: &[common::rooms::QueueSearcher],
    matched: &[common::rooms::QueueMatch],
) -> HashMap<String, QueueState> {
    let mut out = HashMap::new();
    for m in matched {
        let any_pair = |except: u8| m.players.iter().any(|p| p.pair != 0 && p.pair != except);
        for me in &m.players {
            let others = m.players.iter().filter(|p| p.player.uid != me.player.uid);
            let opponents: Vec<&common::rooms::QueueMatchPlayer> =
                if me.team.is_some() && m.players.iter().all(|p| p.team.is_some()) {
                    others.filter(|p| p.team != me.team).collect()
                } else if m.mode == "twos" && me.pair != 0 {
                    others.filter(|p| p.pair != me.pair).collect()
                } else if m.mode == "twos" && any_pair(0) {
                    others.filter(|p| p.pair != 0).collect()
                } else {
                    others.collect()
                };
            let theirs = opponents.iter().map(|p| p.wins).max().unwrap_or(0);
            out.insert(
                me.player.uid.clone(),
                QueueState::Playing {
                    mode: m.mode.clone(),
                    opponents: opponents.iter().map(|p| QueuePlayer::from(&p.player)).collect(),
                    game: m.game.max(1),
                    wins: [me.wins, theirs],
                    live_id: m.live_id.clone(),
                },
            );
        }
    }
    for s in searching {
        out.insert(
            s.uid.clone(),
            QueueState::Searching {
                mode: s.mode.clone(),
                since: s.since.clone(),
                partner: s.partner.as_ref().map(QueuePlayer::from),
            },
        );
    }
    out
}

struct Client {
    conn: u64,
    member: Member,
    tx: mpsc::Sender<String>,
    room: Option<OwnRoom>,
    mods_room: Option<OwnModsRoom>,
    queue: Option<QueueState>,
    /// The player's game online is on a real Wii.
    wii: bool,
    /// The room list feed (`crate::feeds`), when the launcher asked for it.
    rooms_feed: Feed,
    /// The live games feed.
    live_feed: Feed,
    /// The tournament whose page it has open, and whether it has their list open (`crate::tournaments::changes`).
    tournament: Option<String>,
    tournaments: bool,
    /// The `check` sent for another launcher's resume: its id and when.
    check: Option<(u64, Instant)>,
    /// When it last answered a `check`.
    alive_at: Option<Instant>,
}

/// One launcher's side of a feed (`crate::feeds`).
#[derive(Default)]
struct Feed {
    on: bool,
    /// When it last got the whole list; `None`: it gets it next.
    full_at: Option<Instant>,
    /// The part of the list only this launcher gets, as last sent (the room list's friends' rooms and its own room).
    own: serde_json::Map<String, serde_json::Value>,
}

impl Feed {
    fn needs_full(&self, now: Instant) -> bool {
        self.full_at.is_none_or(|t| now.saturating_duration_since(t) >= crate::feeds::FULL_EVERY)
    }
}

struct Hub {
    clients: HashMap<String, Client>,
    next_conn: u64,
    connects: RateLimiter<String>,
    dms: RateLimiter<String>,
    invites: RateLimiter<String>,
    invite_pairs: RateLimiter<(String, String)>,
    /// The last snapshot's rooms by uid (for a new stream's `welcome`).
    rooms: HashMap<String, OwnRoom>,
    /// The last snapshot's Other Games rooms by uid (for `welcome`).
    mods_rooms: HashMap<String, OwnModsRoom>,
    /// The last snapshot's searches and matches by uid ([`queue_states`], for `welcome`).
    queues: HashMap<String, QueueState>,
    /// The last snapshot's players on a real Wii, by uid (for `welcome`).
    on_wii: HashSet<String>,
    /// Invites waiting for an answer, by (inviter, invitee).
    pending: HashMap<(String, String), Pending>,
    /// The global chat's last lines, oldest first (`welcome` sends them).
    chat: VecDeque<GlobalLine>,
    /// The notifications a new stream still gets, each only if it is for that player (`crate::notices`), oldest first.
    notices: Vec<Notice>,
    chat_rate: RateLimiter<String>,
    reports: RateLimiter<String>,
    feed_asks: RateLimiter<String>,
    /// The room list as the feed last sent it to everyone (its shared part), for the next patch.
    rooms_feed: Option<serde_json::Map<String, serde_json::Value>>,
    /// The live games as the feed last sent them.
    live_feed: Option<serde_json::Map<String, serde_json::Value>>,
}

/// What an invite asks the invitee to join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InviteKind {
    /// The inviter's room (the invitee joins it by code).
    Room,
    /// A Direct 1v1: both games search each other's connect code once the invitee accepts.
    Direct,
    /// The inviter's Other Games room: the invitee's launcher joins it by code, as a code typed in
    /// Other Games. An older launcher ignores the kind.
    Mods,
}

impl InviteKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            InviteKind::Room => "room",
            InviteKind::Direct => "direct",
            InviteKind::Mods => "mods",
        }
    }
}

struct Pending {
    kind: InviteKind,
    /// A P+ room invite's room code: accepting it lets the invitee into that room while it is
    /// invite only (mm `POST /room-invite`, `docs/design/rooms.md` §1.5).
    room: Option<String>,
    expires: Instant,
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocialError {
    Full,
    TooManyConnects(Duration),
    NotConnected,
    Offline,
    ToSelf,
    TooFast(Duration),
    RoomFull,
    AlreadyInRoom,
    NoInvite,
    TooManyReports(Duration),
    /// Another launcher holds the account's stream (a resume was refused); ask again after this.
    Elsewhere(Duration),
}

impl From<SocialError> for ApiError {
    fn from(e: SocialError) -> Self {
        let rate = |wait: Duration, msg: &str| ApiError::rate_limited(wait).with_message(msg.to_string());
        match e {
            SocialError::Full => {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "social_full", "Too many players online. Try later.")
            }
            SocialError::TooManyConnects(w) => rate(w, "Reconnecting too often. Wait a moment."),
            SocialError::NotConnected => ApiError::conflict("not_connected", "You're not connected. Try again."),
            SocialError::Offline => ApiError::new(StatusCode::NOT_FOUND, "offline", "That player is offline."),
            SocialError::ToSelf => ApiError::bad_request("invalid", "That's you."),
            SocialError::TooFast(w) => rate(w, "You're sending messages too fast."),
            SocialError::RoomFull => ApiError::conflict("room_full", "Your room has no open slot."),
            SocialError::AlreadyInRoom => ApiError::conflict("already_in_room", "That player is already in your room."),
            SocialError::NoInvite => ApiError::new(StatusCode::NOT_FOUND, "no_invite", "That invite has expired."),
            SocialError::TooManyReports(w) => rate(w, "Too many reports. Try later."),
            SocialError::Elsewhere(w) => ApiError {
                retry_after: Some(w.as_secs().max(1)),
                ..ApiError::conflict("elsewhere", "You're signed in on another launcher.")
            },
        }
    }
}

/// Who is online and their event queues.
pub struct SocialHub {
    hub: Mutex<Hub>,
    limits: bool,
}

impl SocialHub {
    /// `limits: false` turns the rate limits off (tests, `DISABLE_RATE_LIMITS`).
    pub fn new(limits: bool) -> Self {
        SocialHub {
            hub: Mutex::new(Hub {
                clients: HashMap::new(),
                next_conn: 1,
                connects: RateLimiter::new(&CONNECT_WINDOWS),
                dms: RateLimiter::new(&DM_WINDOWS),
                invites: RateLimiter::new(&INVITE_WINDOWS),
                invite_pairs: RateLimiter::new(&INVITE_PAIR_WINDOWS),
                rooms: HashMap::new(),
                mods_rooms: HashMap::new(),
                queues: HashMap::new(),
                on_wii: HashSet::new(),
                pending: HashMap::new(),
                chat: VecDeque::new(),
                notices: Vec::new(),
                chat_rate: RateLimiter::new(&CHAT_WINDOWS),
                reports: RateLimiter::new(&REPORT_WINDOWS),
                feed_asks: RateLimiter::new(&FEED_WINDOWS),
                rooms_feed: None,
                live_feed: None,
            }),
            limits,
        }
    }

    pub fn online_count(&self) -> usize {
        self.hub.lock().unwrap().clients.len()
    }

    pub fn is_empty(&self) -> bool {
        self.online_count() == 0
    }

    /// Registers a launcher: replaces the account's earlier stream, queues `welcome` for this
    /// one and tells everyone else. Returns the stream's id and its queue.
    pub fn connect(&self, member: Member, now: Instant) -> Result<(u64, mpsc::Receiver<String>), SocialError> {
        self.connect_as(member, false, now)
    }

    /// [`connect`](Self::connect), or for a `resume` (the launcher's own reconnect): when another
    /// launcher (another identity key) holds the account's stream, that one is sent a `check`
    /// first, and the resume is refused ([`SocialError::Elsewhere`]) while it answers. One that
    /// leaves the `check` unanswered for [`CHECK_WAIT`] is replaced as before. Refusals don't
    /// count as connects.
    pub fn connect_as(
        &self,
        member: Member,
        resume: bool,
        now: Instant,
    ) -> Result<(u64, mpsc::Receiver<String>), SocialError> {
        let mut hub = self.hub.lock().unwrap();
        if resume {
            Self::hold_for_other(&mut hub, &member, now)?;
        }
        if self.limits {
            hub.connects.check(&member.uid, now).map_err(SocialError::TooManyConnects)?;
        }
        if let Some(old) = hub.clients.remove(&member.uid) {
            // Its stream ends once the event is read (the sender goes with `old`).
            let _ = old.tx.try_send(json!({"type": "replaced"}).to_string());
        } else if hub.clients.len() >= MAX_CLIENTS {
            return Err(SocialError::Full);
        }
        let conn = hub.next_conn;
        hub.next_conn += 1;
        let (tx, rx) = mpsc::channel(QUEUE);
        let room = hub.rooms.get(&member.uid).cloned();
        let mods_room = hub.mods_rooms.get(&member.uid).cloned();
        let queue = hub.queues.get(&member.uid).cloned().map(|q| Self::tagged(&hub, q));
        let wii = hub.on_wii.contains(&member.uid);
        let fakes = crate::staging_fake::members();
        let mut online: Vec<&Member> = hub.clients.values().map(|c| &c.member).collect();
        online.extend(fakes.iter().filter(|m| m.uid != member.uid && !hub.clients.contains_key(&m.uid)));
        online.sort_by(|a, b| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()));
        let notices: Vec<&Notice> = hub.notices.iter().filter(|n| n.is_for(&member.uid, member.created)).collect();
        let welcome = json!({
            "type": "welcome", "you": member.uid, "online": online, "room": room, "modsRoom": mods_room,
            "queue": queue, "wii": wii, "chat": hub.chat, "notices": notices,
            // The player as the others see them (their own global chat lines show so at once).
            "self": member,
            // Resumes are held for another launcher that answers its `check` (`connect_as`).
            "resume": true,
        })
        .to_string();
        tx.try_send(welcome).expect("a new queue has room");
        let joined = json!({"type": "online", "member": member}).to_string();
        let uid = member.uid.clone();
        Self::broadcast(&mut hub, &uid, &joined);
        hub.clients.insert(
            uid,
            Client {
                conn,
                member,
                tx,
                room,
                mods_room,
                queue,
                wii,
                rooms_feed: Feed::default(),
                live_feed: Feed::default(),
                tournament: None,
                tournaments: false,
                check: None,
                alive_at: None,
            },
        );
        Ok((conn, rx))
    }

    /// A resume's turn: `Err` while another launcher of the account answers (or may still answer)
    /// its `check`.
    fn hold_for_other(hub: &mut Hub, member: &Member, now: Instant) -> Result<(), SocialError> {
        let Some(other) = hub.clients.get_mut(&member.uid) else { return Ok(()) };
        if other.member.id_key == member.id_key {
            // The launcher's own earlier stream, which it has left.
            return Ok(());
        }
        if other.alive_at.is_some_and(|at| now.duration_since(at) < ALIVE_FOR) {
            return Err(SocialError::Elsewhere(ALIVE_FOR));
        }
        if let Some((_, sent)) = other.check {
            let waited = now.duration_since(sent);
            if waited < CHECK_WAIT {
                return Err(SocialError::Elsewhere(CHECK_WAIT - waited));
            }
            if waited < ALIVE_FOR {
                // Not answered: a launcher that isn't reading (asleep, or gone without closing).
                return Ok(());
            }
        }
        hub.next_conn += 1;
        let id = hub.next_conn;
        let other = hub.clients.get_mut(&member.uid).expect("still there");
        other.check = Some((id, now));
        if other.tx.try_send(json!({"type": "check", "id": id}).to_string()).is_err() {
            // Its queue is full: it isn't reading.
            return Ok(());
        }
        Err(SocialError::Elsewhere(CHECK_WAIT))
    }

    /// `POST /v1/social/alive`: the account's launcher answers the `check` `id`.
    pub fn alive(&self, uid: &str, id: u64, now: Instant) {
        let mut hub = self.hub.lock().unwrap();
        if let Some(c) = hub.clients.get_mut(uid) {
            if c.check.is_some_and(|(sent, _)| sent == id) {
                c.check = None;
                c.alive_at = Some(now);
            }
        }
    }

    /// A stream ended: forgets the launcher unless a newer stream replaced it.
    pub fn disconnect(&self, uid: &str, conn: u64) {
        let mut hub = self.hub.lock().unwrap();
        if hub.clients.get(uid).is_some_and(|c| c.conn == conn) {
            hub.clients.remove(uid);
            Self::broadcast(&mut hub, uid, &json!({"type": "offline", "uid": uid}).to_string());
        }
    }

    /// Queues `event` for everyone but `except`; drops launchers whose queue is full (each drop
    /// is told to the rest in turn).
    fn broadcast(hub: &mut Hub, except: &str, event: &str) {
        let mut dropped = Vec::new();
        for (uid, c) in &hub.clients {
            if uid != except && c.tx.try_send(event.to_string()).is_err() {
                dropped.push(uid.clone());
            }
        }
        for uid in dropped {
            Self::drop_client(hub, &uid);
        }
    }

    fn drop_client(hub: &mut Hub, uid: &str) {
        if hub.clients.remove(uid).is_some() {
            tracing::info!(%uid, "social stream dropped: queue full");
            Self::broadcast(hub, uid, &json!({"type": "offline", "uid": uid}).to_string());
        }
    }

    fn send_to(hub: &mut Hub, uid: &str, event: String) -> bool {
        let Some(c) = hub.clients.get(uid) else { return false };
        if c.tx.try_send(event).is_err() {
            Self::drop_client(hub, uid);
            return false;
        }
        true
    }

    /// The launcher of a global chat line's author, if it is connected: who they are as the
    /// online list shows them. Checks the author's chat rate too.
    pub fn chat_author(&self, uid: &str, now: Instant) -> Result<Member, SocialError> {
        let mut hub = self.hub.lock().unwrap();
        let member = hub.clients.get(uid).ok_or(SocialError::NotConnected)?.member.clone();
        if self.limits {
            hub.chat_rate.check(&uid.to_string(), now).map_err(SocialError::TooFast)?;
        }
        Ok(member)
    }

    /// Counts a chat report (a global chat line's or a DM's) against `uid`'s report limit.
    pub fn report_check(&self, uid: &str, now: Instant) -> Result<(), SocialError> {
        if self.limits {
            self.hub.lock().unwrap().reports.check(&uid.to_string(), now).map_err(SocialError::TooManyReports)?;
        }
        Ok(())
    }

    /// Sends a global chat line to every launcher and keeps it for `welcome`. A `muted` author's
    /// line (a shadow mute) goes only to their own launcher and is not kept.
    pub fn chat_send(&self, line: &GlobalLine, muted: bool) {
        let mut hub = self.hub.lock().unwrap();
        let event = json!({"type": "chat", "line": line}).to_string();
        if muted {
            Self::send_to(&mut hub, &line.uid, event);
            return;
        }
        if hub.chat.len() >= CHAT_HISTORY {
            hub.chat.pop_front();
        }
        hub.chat.push_back(line.clone());
        Self::broadcast(&mut hub, "", &event);
    }

    /// Removes a global chat line for everyone (an admin's delete, or the filter's late answer).
    pub fn chat_delete(&self, id: i64) {
        let mut hub = self.hub.lock().unwrap();
        hub.chat.retain(|l| l.id != id);
        Self::broadcast(&mut hub, "", &json!({"type": "chat-delete", "id": id}).to_string());
    }

    /// The global chat's last lines at start-up (read from the database), oldest first.
    pub fn chat_restore(&self, lines: Vec<GlobalLine>) {
        let mut hub = self.hub.lock().unwrap();
        let skip = lines.len().saturating_sub(CHAT_HISTORY);
        hub.chat = lines.into_iter().skip(skip).collect();
    }

    /// The notifications at start-up (read from the database), sent to nobody anew.
    pub fn restore_notices(&self, notices: Vec<Notice>) {
        self.hub.lock().unwrap().notices = notices;
    }

    /// The notifications as the database has them now (`crate::notices::watcher`): the new ones go to the launchers
    /// they are for as `notice`, those withdrawn or past their `until` go from them (`notice-gone`).
    pub fn update_notices(&self, now_current: Vec<Notice>) {
        let mut hub = self.hub.lock().unwrap();
        if hub.notices == now_current {
            return;
        }
        let before = std::mem::replace(&mut hub.notices, now_current.clone());
        for n in now_current.iter().filter(|n| !before.iter().any(|b| b.id == n.id)) {
            Self::send_notice(&mut hub, n, json!({"type": "notice", "notice": n}).to_string());
        }
        for b in before.iter().filter(|b| !now_current.iter().any(|n| n.id == b.id)) {
            Self::send_notice(&mut hub, b, json!({"type": "notice-gone", "id": b.id}).to_string());
        }
    }

    /// `event` about `notice` to the launchers the notice is for ([`Notice::is_for`]).
    fn send_notice(hub: &mut Hub, notice: &Notice, event: String) {
        let to: Vec<String> = (hub.clients.iter())
            .filter(|(uid, c)| notice.is_for(uid, c.member.created))
            .map(|(uid, _)| uid.clone())
            .collect();
        for uid in to {
            Self::send_to(hub, &uid, event.clone());
        }
    }

    /// Relays a DM box from `from` (connected) to `to` (online): `dm {from, kx, box}`, with the
    /// sender's session key so the recipient can tell which key it was sealed with. A `muted`
    /// sender (`pp-admin mute`) is checked and answered as anyone, and its box goes nowhere.
    pub fn dm(&self, from: &str, to: &str, sealed: &[u8], muted: bool, now: Instant) -> Result<(), SocialError> {
        let mut hub = self.hub.lock().unwrap();
        let kx = hub.clients.get(from).ok_or(SocialError::NotConnected)?.member.kx.clone();
        if from == to {
            return Err(SocialError::ToSelf);
        }
        if !hub.clients.contains_key(to) {
            return Err(SocialError::Offline);
        }
        if self.limits {
            hub.dms.check(&from.to_string(), now).map_err(SocialError::TooFast)?;
        }
        if muted {
            tracing::debug!(%from, "muted sender: DM dropped");
            return Ok(());
        }
        let event = json!({"type": "dm", "from": from, "kx": kx, "box": hex_lower(sealed)}).to_string();
        if Self::send_to(&mut hub, to, event) {
            Ok(())
        } else {
            Err(SocialError::Offline)
        }
    }

    /// Sends an invite from a connected player to an online one. `room` is the inviter's room from
    /// mm's latest snapshot: in a P+ room, the invite is to that room (it needs an empty open slot),
    /// else in an Other Games room to that one (the same); in none, it is a Direct invite naming
    /// the inviter's connect code. `to_room` is the invitee's room code, if any (either kind).
    pub fn invite(
        &self,
        from: &str,
        to: &str,
        room: InviterRoom<'_>,
        to_room: Option<&str>,
        now: Instant,
    ) -> Result<InviteKind, SocialError> {
        let mut hub = self.hub.lock().unwrap();
        let inviter = hub.clients.get(from).ok_or(SocialError::NotConnected)?.member.clone();
        if from == to {
            return Err(SocialError::ToSelf);
        }
        if !hub.clients.contains_key(to) {
            return Err(SocialError::Offline);
        }
        if let Some((code, joinable)) = room.code_and_joinable() {
            if to_room == Some(code) {
                return Err(SocialError::AlreadyInRoom);
            }
            if !joinable {
                return Err(SocialError::RoomFull);
            }
        }
        if self.limits {
            hub.invite_pairs.check(&(from.to_string(), to.to_string()), now).map_err(SocialError::TooFast)?;
            hub.invites.check(&from.to_string(), now).map_err(SocialError::TooFast)?;
        }
        let room_code = match &room {
            InviterRoom::Pplus(r) => Some(r.code.clone()),
            _ => None,
        };
        let (kind, event) = match room {
            InviterRoom::Pplus(room) => {
                (InviteKind::Room, json!({"type": "invite", "from": from, "kind": "room", "room": OwnRoom::from(room)}))
            }
            InviterRoom::Mods(room) => {
                (InviteKind::Mods, json!({"type": "invite", "from": from, "kind": "mods", "room": room}))
            }
            InviterRoom::None => (
                InviteKind::Direct,
                json!({"type": "invite", "from": from, "kind": "direct", "connectCode": inviter.connect_code}),
            ),
        };
        hub.pending.retain(|_, p| p.expires > now);
        hub.pending.insert(
            (from.to_string(), to.to_string()),
            Pending { kind: kind.clone(), room: room_code, expires: now + INVITE_TTL },
        );
        if Self::send_to(&mut hub, to, event.to_string()) {
            Ok(kind)
        } else {
            Err(SocialError::Offline)
        }
    }

    /// The invitee's answer to `from`'s invite: `invite-answer {by, kind, accept, connectCode}` to
    /// the inviter (for a Direct invite, its game then searches `connectCode`). An invite is
    /// answered once, within [`INVITE_TTL`]. With the kind, a P+ room invite's room code.
    pub fn answer(
        &self,
        by: &str,
        from: &str,
        accept: bool,
        now: Instant,
    ) -> Result<(InviteKind, Option<String>), SocialError> {
        let mut hub = self.hub.lock().unwrap();
        let code = hub.clients.get(by).ok_or(SocialError::NotConnected)?.member.connect_code.clone();
        let pending = hub.pending.remove(&(from.to_string(), by.to_string())).ok_or(SocialError::NoInvite)?;
        if pending.expires <= now {
            return Err(SocialError::NoInvite);
        }
        let event = json!({
            "type": "invite-answer", "by": by, "kind": pending.kind.as_str(), "accept": accept, "connectCode": code,
        });
        if Self::send_to(&mut hub, from, event.to_string()) {
            Ok((pending.kind, pending.room))
        } else {
            Err(SocialError::Offline)
        }
    }

    /// Accounts changed in the database (`common::db::changed_users`). A banned one's stream gets
    /// `banned` (with its message, [`crate::store::ban_message`], where `ban_messages` has one) and ends, and the rest see it go offline. A renamed one (or one with a new connect code,
    /// the slur filter's) is listed again with the new name (`online`), and its own launcher gets `account` to read `/v1/me` again (its name,
    /// and the `user.json` its game reads). A mute changes nothing here: [`Self::dm`] reads it from
    /// the sender's account with each DM, and the muted player must not be able to tell.
    pub fn accounts_changed(
        &self,
        users: &[common::db::MmUser],
        ban_messages: &HashMap<uuid::Uuid, String>,
        wall: chrono::DateTime<chrono::Utc>,
    ) {
        let mut hub = self.hub.lock().unwrap();
        for u in users {
            let uid = u.uid.to_string();
            if u.is_banned(wall) {
                let Some(old) = hub.clients.remove(&uid) else { continue };
                tracing::info!(%uid, "account banned: social stream ended");
                // Its stream ends once the event is read (the sender goes with `old`).
                let mut event = json!({"type": "banned"});
                if let Some(message) = ban_messages.get(&u.uid) {
                    event["message"] = json!(message);
                }
                let _ = old.tx.try_send(event.to_string());
                hub.pending.retain(|(from, to), _| *from != uid && *to != uid);
                Self::broadcast(&mut hub, &uid, &json!({"type": "offline", "uid": uid}).to_string());
                continue;
            }
            let code = u.connect_code.clone().unwrap_or_default();
            let Some(c) = hub
                .clients
                .get_mut(&uid)
                .filter(|c| c.member.display_name != u.display_name || c.member.connect_code != code)
            else {
                continue;
            };
            c.member.display_name = u.display_name.clone();
            c.member.connect_code = code;
            let listed = json!({"type": "online", "member": c.member}).to_string();
            Self::broadcast(&mut hub, &uid, &listed);
            Self::send_to(&mut hub, &uid, json!({"type": "account"}).to_string());
        }
    }

    /// Queues `event` for a player's launcher, if it is connected (friend requests and the like,
    /// `friends.rs`).
    pub fn notify(&self, uid: &str, event: String) {
        let mut hub = self.hub.lock().unwrap();
        Self::send_to(&mut hub, uid, event);
    }

    /// Those of `uids` whose launchers are connected.
    pub fn connected(&self, uids: &[uuid::Uuid]) -> Vec<uuid::Uuid> {
        let hub = self.hub.lock().unwrap();
        uids.iter().filter(|u| hub.clients.contains_key(&u.to_string())).copied().collect()
    }

    /// A player changed their profile's flag or primary main, or whether they show them, or an
    /// admin changed their badges or main icon: listed again (`online`) with the new ones.
    pub fn name_tag_changed(&self, uid: &str, tag: crate::profile::NameTag) {
        let mut hub = self.hub.lock().unwrap();
        let Some(c) = hub.clients.get_mut(uid).filter(|c| c.member.tag != tag) else {
            return;
        };
        c.member.tag = tag;
        let listed = json!({"type": "online", "member": c.member}).to_string();
        Self::broadcast(&mut hub, uid, &listed);
    }

    /// Takes mm's latest rooms by uid and sends `room {room}` to every launcher whose player's
    /// room changed (joined, left, or the room's slots or status changed), and `mods-room {room}`
    /// to those whose Other Games room changed (its seats too).
    pub fn update_rooms(&self, members: &[RoomMember], mods_rooms: HashMap<String, OwnModsRoom>) {
        let mut hub = self.hub.lock().unwrap();
        hub.rooms = members.iter().map(|m| (m.uid.clone(), OwnRoom::from(m))).collect();
        hub.mods_rooms = mods_rooms;
        let mut changed = Vec::new();
        let mut mods_changed = Vec::new();
        for (uid, c) in hub.clients.iter() {
            let now = hub.rooms.get(uid);
            if c.room.as_ref() != now {
                changed.push((uid.clone(), now.cloned()));
            }
            let mods_now = hub.mods_rooms.get(uid);
            if c.mods_room.as_ref() != mods_now {
                mods_changed.push((uid.clone(), mods_now.cloned()));
            }
        }
        for (uid, room) in changed {
            if let Some(c) = hub.clients.get_mut(&uid) {
                c.room = room.clone();
            }
            Self::send_to(&mut hub, &uid, json!({"type": "room", "room": room}).to_string());
        }
        for (uid, room) in mods_changed {
            if let Some(c) = hub.clients.get_mut(&uid) {
                c.mods_room = room.clone();
            }
            Self::send_to(&mut hub, &uid, json!({"type": "mods-room", "room": room}).to_string());
        }
    }

    /// `q` with each named player's flag and main from their launcher's listing (online ones).
    fn tagged(hub: &Hub, mut q: QueueState) -> QueueState {
        for p in q.players_mut() {
            if let Some(c) = hub.clients.get(&p.uid) {
                p.tag = c.member.tag.clone();
            }
        }
        q
    }

    /// Takes mm's latest searches and matches ([`queue_states`]) and sends `queue {queue}` to
    /// every launcher whose player's changed (a search started or ended, a match began, a game or
    /// a win went by, or the match ended).
    pub fn update_queues(&self, states: HashMap<String, QueueState>) {
        let mut hub = self.hub.lock().unwrap();
        hub.queues = states;
        let mut changed = Vec::new();
        for (uid, c) in hub.clients.iter() {
            let now = hub.queues.get(uid).cloned().map(|q| Self::tagged(&hub, q));
            if c.queue != now {
                changed.push((uid.clone(), now));
            }
        }
        for (uid, queue) in changed {
            if let Some(c) = hub.clients.get_mut(&uid) {
                c.queue = queue.clone();
            }
            Self::send_to(&mut hub, &uid, json!({"type": "queue", "queue": queue}).to_string());
        }
    }

    /// Takes mm's latest players on a real Wii (`MmStatus::on_wii`) and sends `wii {on}` to every launcher whose player
    /// went on or off one: it plays no sounds meanwhile.
    pub fn update_wiis(&self, on_wii: &[String]) {
        let mut hub = self.hub.lock().unwrap();
        hub.on_wii = on_wii.iter().cloned().collect();
        let mut changed = Vec::new();
        for (uid, c) in hub.clients.iter() {
            let now = hub.on_wii.contains(uid);
            if c.wii != now {
                changed.push((uid.clone(), now));
            }
        }
        for (uid, on) in changed {
            if let Some(c) = hub.clients.get_mut(&uid) {
                c.wii = on;
            }
            Self::send_to(&mut hub, &uid, json!({"type": "wii", "on": on}).to_string());
        }
    }

    /// Turns the launcher's feeds on or off (`None`: as they are). One turned on gets its whole list with the next
    /// snapshot (within [`ROOM_POLL`]).
    pub fn set_feeds(
        &self,
        uid: &str,
        rooms: Option<bool>,
        live: Option<bool>,
        now: Instant,
    ) -> Result<(), SocialError> {
        let mut hub = self.hub.lock().unwrap();
        if !hub.clients.contains_key(uid) {
            return Err(SocialError::NotConnected);
        }
        if self.limits {
            hub.feed_asks.check(&uid.to_string(), now).map_err(SocialError::TooFast)?;
        }
        let c = hub.clients.get_mut(uid).expect("checked above");
        for (feed, on) in [(&mut c.rooms_feed, rooms), (&mut c.live_feed, live)] {
            if let Some(on) = on {
                if on != feed.on {
                    *feed = Feed { on, ..Feed::default() };
                }
            }
        }
        Ok(())
    }

    /// What of tournaments the launcher has open (`crate::tournaments::changes`), in place of what it said before.
    pub fn watch_tournaments(&self, uid: &str, code: Option<String>, list: bool) -> Result<(), SocialError> {
        let mut hub = self.hub.lock().unwrap();
        let c = hub.clients.get_mut(uid).ok_or(SocialError::NotConnected)?;
        c.tournament = code;
        c.tournaments = list;
        Ok(())
    }

    /// Tells the launchers with this tournament's page open, or for an empty `code` the ones with the list open, to
    /// read it again.
    pub fn tournament_changed(&self, code: &str) {
        let change = if code.is_empty() { "list" } else { "changed" };
        let event = json!({"type": "tournament", "code": code, "event": 0, "change": change}).to_string();
        self.send_where(&event, |_, c| if code.is_empty() { c.tournaments } else { c.tournament.as_deref() == Some(code) });
    }

    /// The accounts whose launchers have this tournament's page open.
    pub fn tournament_watchers(&self, code: &str) -> Vec<uuid::Uuid> {
        let hub = self.hub.lock().unwrap();
        let watching = hub.clients.iter().filter(|(_, c)| c.tournament.as_deref() == Some(code));
        watching.filter_map(|(uid, _)| uid.parse().ok()).collect()
    }

    /// Tells accounts (all of them without `uids`) that whether tournaments are there for them may have changed.
    /// What they had open is forgotten: a launcher that still sees them says so again.
    pub fn tournament_access(&self, uids: Option<&HashSet<uuid::Uuid>>) {
        let uids: Option<HashSet<String>> = uids.map(|uids| uids.iter().map(ToString::to_string).collect());
        let whose = |uid: &str| uids.as_ref().is_none_or(|uids| uids.contains(uid));
        for (_, client) in self.hub.lock().unwrap().clients.iter_mut().filter(|(uid, _)| whose(uid)) {
            (client.tournament, client.tournaments) = (None, false);
        }
        let event = json!({"type": "tournament", "code": "", "event": 0, "change": "access"}).to_string();
        self.send_where(&event, |uid, _| whose(uid));
    }

    fn send_where(&self, event: &str, to: impl Fn(&str, &Client) -> bool) {
        let mut hub = self.hub.lock().unwrap();
        let uids: Vec<String> = hub.clients.iter().filter(|(uid, c)| to(uid, c)).map(|(uid, _)| uid.clone()).collect();
        for uid in uids {
            Self::send_to(&mut hub, &uid, event.to_string());
        }
    }

    /// Whether any launcher has the room list feed and the live games feed on.
    pub fn feeds_wanted(&self) -> (bool, bool) {
        let hub = self.hub.lock().unwrap();
        let rooms = hub.clients.values().any(|c| c.rooms_feed.on);
        let live = hub.clients.values().any(|c| c.live_feed.on);
        (rooms, live)
    }

    /// Sends the room list to the launchers with its feed on: `shared` is everyone's part, `own(uid)` the part only
    /// that launcher gets. Each gets `rooms {full}` when it is due one, otherwise `rooms {patch}` when something
    /// changed since the last send.
    pub fn send_rooms(
        &self,
        shared: serde_json::Map<String, serde_json::Value>,
        own: impl Fn(&str) -> serde_json::Map<String, serde_json::Value>,
        now: Instant,
    ) {
        let mut hub = self.hub.lock().unwrap();
        let hub = &mut *hub;
        let patch = hub.rooms_feed.as_ref().and_then(|old| crate::feeds::diff(old, &shared));
        let patch_event = patch.as_ref().map(|p| json!({"type": "rooms", "patch": p}).to_string());
        let mut dropped = Vec::new();
        for (uid, c) in hub.clients.iter_mut() {
            if !c.rooms_feed.on {
                continue;
            }
            let mine = own(uid);
            let event = if c.rooms_feed.needs_full(now) || hub.rooms_feed.is_none() {
                c.rooms_feed.full_at = Some(now);
                let mut full = shared.clone();
                full.extend(mine.clone());
                Some(json!({"type": "rooms", "full": full}).to_string())
            } else {
                match crate::feeds::diff(&c.rooms_feed.own, &mine) {
                    None => patch_event.clone(),
                    Some(mut p) => {
                        if let Some(shared) = &patch {
                            p.extend(shared.clone());
                        }
                        Some(json!({"type": "rooms", "patch": p}).to_string())
                    }
                }
            };
            c.rooms_feed.own = mine;
            if let Some(e) = event {
                if c.tx.try_send(e).is_err() {
                    dropped.push(uid.clone());
                }
            }
        }
        hub.rooms_feed = Some(shared);
        for uid in dropped {
            Self::drop_client(hub, &uid);
        }
    }

    /// Sends the live games to the launchers with their feed on, as [`SocialHub::send_rooms`] (`live {full}` or
    /// `live {patch}`; nothing is any one launcher's own).
    pub fn send_live(&self, list: serde_json::Map<String, serde_json::Value>, now: Instant) {
        let mut hub = self.hub.lock().unwrap();
        let hub = &mut *hub;
        let first = hub.live_feed.is_none();
        let patch_event = hub
            .live_feed
            .as_ref()
            .and_then(|old| crate::feeds::diff(old, &list))
            .map(|p| json!({"type": "live", "patch": p}).to_string());
        let mut full_event: Option<String> = None;
        let mut dropped = Vec::new();
        for (uid, c) in hub.clients.iter_mut() {
            if !c.live_feed.on {
                continue;
            }
            let event = if first || c.live_feed.needs_full(now) {
                c.live_feed.full_at = Some(now);
                Some(full_event.get_or_insert_with(|| json!({"type": "live", "full": list}).to_string()).clone())
            } else {
                patch_event.clone()
            };
            if let Some(e) = event {
                if c.tx.try_send(e).is_err() {
                    dropped.push(uid.clone());
                }
            }
        }
        hub.live_feed = Some(list);
        for uid in dropped {
            Self::drop_client(hub, &uid);
        }
    }
}

fn hex_lower(b: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(DIGITS[(x >> 4) as usize] as char);
        s.push(DIGITS[(x & 15) as usize] as char);
    }
    s
}

/// A stream's events; forgets the launcher when the response is dropped (the client went away
/// or the queue's sender was dropped).
struct SocialStream {
    rx: mpsc::Receiver<String>,
    hub: Arc<SocialHub>,
    uid: String,
    conn: u64,
}

impl futures_core::Stream for SocialStream {
    type Item = Result<Event, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|ev| ev.map(|data| Ok(Event::default().data(data))))
    }
}

impl Drop for SocialStream {
    fn drop(&mut self) {
        self.hub.disconnect(&self.uid, self.conn);
    }
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

/// `GET /v1/social/stream`: session auth, an account that can play online, and the launcher's
/// keys in `X-Chat-Key` (identity), `X-Chat-Kx` (session) and `X-Chat-Kx-Sig`. Server-sent
/// events, one JSON object per `data:` line (`docs/social-protocol.md` §3).
pub async fn stream(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let user = current_user(&state, &headers).await?;
    let profile = me(&state, &user);
    let Some(code) = profile.connect_code.filter(|_| profile.user_json.is_some()) else {
        return Err(ApiError::forbidden("online_required", "Set up online play first."));
    };
    let uid = user.uid.to_string();
    let bad = || ApiError::bad_request("invalid_keys", "Invalid chat keys. Update the launcher.");
    let id_key = header(&headers, HEADER_CHAT_KEY).and_then(parse_identity_key).ok_or_else(bad)?;
    let kx = header(&headers, HEADER_CHAT_KX).and_then(decode_hex_exact::<32>).ok_or_else(bad)?;
    let kx_sig = header(&headers, HEADER_CHAT_KX_SIG).and_then(decode_hex_exact::<64>).ok_or_else(bad)?;
    if !verify_kx(&id_key, &session_group(&uid), &kx, &kx_sig) {
        return Err(bad());
    }
    let member = Member {
        uid: uid.clone(),
        display_name: user.display_name.clone(),
        connect_code: code,
        id_key: hex_lower(&id_key),
        kx: hex_lower(&kx),
        kx_sig: hex_lower(&kx_sig),
        created: user.created_at,
        tag: crate::profile::name_tags(&state.pool, &[user.uid]).await?.remove(&user.uid).unwrap_or_default(),
    };
    let resume = header(&headers, HEADER_SOCIAL_RESUME) == Some("1");
    let (conn, rx) = state.social.connect_as(member, resume, Instant::now())?;
    let pool = state.pool.clone();
    let account = user.uid;
    tokio::spawn(async move {
        if let Err(e) = common::db::record_chat_key(&pool, account, &id_key).await {
            tracing::error!(uid = %account, "recording chat key failed: {e}");
        }
    });
    let events = SocialStream { rx, hub: state.social.clone(), uid, conn };
    let sse = Sse::new(events).keep_alive(KeepAlive::new().interval(KEEP_ALIVE).text("ping"));
    // nginx passes the events on as they come instead of buffering the response.
    Ok(([(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"))], sse))
}

#[derive(Debug, Deserialize)]
pub struct DmBody {
    pub to: String,
    #[serde(rename = "box")]
    pub sealed: String,
}

/// `POST /v1/social/dm {to, box}` → 204. The box is `docs/chat-protocol.md` §4's, 114 to 512
/// bytes as hex, sealed to the recipient's session key.
pub async fn dm(State(state): State<AppState>, headers: HeaderMap, Json(body): Json<DmBody>) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    if !is_uid(&body.to) {
        return Err(ApiError::bad_request("invalid", "Invalid message."));
    }
    let sealed = decode_hex(&body.sealed, MAX_BOX_BYTES)
        .filter(|b| b.len() >= MIN_BOX_BYTES)
        .ok_or_else(|| ApiError::bad_request("invalid", "Invalid message."))?;
    state.social.dm(&user.uid.to_string(), &body.to, &sealed, user.chat_muted_at.is_some(), Instant::now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /v1/social/dm/report {from, reason?, messages}` → 204: a player reports DMs `from` sent
/// them (Sarah's board, 2026-12-04: Report message for global chat and launcher DMs).
/// `messages` is mm's `chat-report` list (`docs/chat-protocol.md` §3: `{seq, text, sig}`, at most
/// 20, the text as it came out of the box) in the conversation's group, which accounts names
/// itself (`dm-<lo>-<hi>`), so a report only ever proves lines of the reporter's own conversation.
/// Each signature is checked against `from`'s identity keys and the report is stored in
/// `chat_reports` like an in-game one (`admin chat-reports`, the board's Chat reports). Lines
/// without a signature (history from before launchers kept them) aren't sent; a report with none
/// is still stored.
pub async fn report_dm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut body): Json<serde_json::Value>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let me = user.uid.to_string();
    let invalid = || ApiError::bad_request("invalid", "Invalid message.");
    let from = body.get("from").and_then(|f| f.as_str()).filter(|f| is_uid(f)).ok_or_else(invalid)?.to_string();
    if from == me {
        return Err(SocialError::ToSelf.into());
    }
    let group = dm_group(&me, &from);
    body["group"] = serde_json::Value::String(group.clone());
    let common::chat::ChatRequest::Report { reason, messages, .. } =
        common::chat::ChatRequest::parse(common::chat::CHAT_REPORT, &body).map_err(|_| invalid())?
    else {
        return Err(invalid());
    };
    let reported = uuid::Uuid::parse_str(&from).map_err(|_| invalid())?;
    state.social.report_check(&me, Instant::now())?;
    let keys = common::db::fetch_chat_keys(&state.pool, reported).await.unwrap_or_else(|e| {
        // Stored anyway, with nothing verified: the report is not lost.
        tracing::error!(%reported, "reading chat keys failed: {e}");
        Vec::new()
    });
    let reporter = user.uid;
    let row = tokio::task::spawn_blocking(move || {
        common::chat::signed_report_row(reporter, reported, &group, &reason, &messages, &keys)
    })
    .await
    .map_err(|e| {
        tracing::error!("checking a DM report failed: {e}");
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "Couldn't send the report. Try again later.")
    })?;
    common::db::insert_chat_report(&state.pool, &row).await.map_err(|e| {
        tracing::error!("storing a DM report failed: {e}");
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "Couldn't send the report. Try again later.")
    })?;
    tracing::info!(%reporter, %reported, verified = row.verified, total = row.total, "DM report stored");
    Ok(StatusCode::NO_CONTENT)
}

/// The room an invite is to: the inviter's P+ room, else their Other Games room, else none (a
/// Direct 1v1).
#[derive(Debug, Clone, Copy)]
pub enum InviterRoom<'a> {
    Pplus(&'a RoomMember),
    Mods(&'a OwnModsRoom),
    None,
}

impl InviterRoom<'_> {
    fn code_and_joinable(&self) -> Option<(&str, bool)> {
        match self {
            InviterRoom::Pplus(r) => Some((r.code.as_str(), r.joinable)),
            InviterRoom::Mods(r) => Some((r.code.as_str(), r.joinable)),
            InviterRoom::None => None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct InviteBody {
    pub to: String,
}

/// `POST /v1/social/invite {to}` → `{kind}`: invites an online player to the room the sender is
/// in (`room`, it needs an empty open slot), else to their Other Games room (`mods`, the same) or,
/// when the sender is in no room, to a Direct 1v1 (`direct`).
pub async fn invite(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<InviteBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    if !is_uid(&body.to) {
        return Err(ApiError::bad_request("invalid", "Invalid player."));
    }
    let status = state.mm_status.get().await.map_err(|e| {
        tracing::warn!("mm status unavailable: {e}");
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "mm_unavailable",
            "The matchmaking server is not answering. Try again later.",
        )
    })?;
    let from = user.uid.to_string();
    let mods_room = status
        .mod_members
        .iter()
        .find(|m| m.uid == from)
        .and_then(|m| status.mod_room_index.iter().find(|r| r.code == m.code))
        .map(OwnModsRoom::of);
    let room = match (status.members.iter().find(|m| m.uid == from), &mods_room) {
        (Some(r), _) => InviterRoom::Pplus(r),
        (None, Some(r)) => InviterRoom::Mods(r),
        (None, None) => InviterRoom::None,
    };
    let to_room = status
        .members
        .iter()
        .find(|m| m.uid == body.to)
        .map(|m| m.code.as_str())
        .or_else(|| status.mod_members.iter().find(|m| m.uid == body.to).map(|m| m.code.as_str()));
    let kind = state.social.invite(&from, &body.to, room, to_room, Instant::now())?;
    Ok(Json(json!({"kind": kind.as_str()})))
}

#[derive(Debug, Deserialize)]
pub struct AnswerBody {
    /// The inviter.
    pub from: String,
    pub accept: bool,
}

/// `POST /v1/social/invite/answer {from, accept}` → 204: answers an invite (tells the inviter).
pub async fn answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AnswerBody>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    if !is_uid(&body.from) {
        return Err(ApiError::bad_request("invalid", "Invalid player."));
    }
    let (_, room) = state.social.answer(&user.uid.to_string(), &body.from, body.accept, Instant::now())?;
    // An accepted room invite lets the invitee in while the room is invite only (rooms.md §1.5).
    // Told before the answer, so the invitee's game joins after mm has it.
    if let (true, Some(code)) = (body.accept, room) {
        if let Err(e) = state.mm_status.allow_invited(&code, user.uid).await {
            tracing::warn!(%code, uid = %user.uid, "mm did not take the accepted room invite: {e}");
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeedsBody {
    /// Home's room list (`GET /v1/rooms`) as `rooms` events.
    #[serde(default)]
    pub rooms: Option<bool>,
    /// Spectate's live games (`GET /v1/live?builds=1`) as `live` events.
    #[serde(default)]
    pub live: Option<bool>,
}

/// `POST /v1/social/feeds {rooms?, live?}` → 204: turns this launcher's feeds on or off (`crate::feeds`,
/// `docs/social-protocol.md` §3.5); a field left out stays as it is. They last as long as the stream: a launcher asks
/// again after each `welcome`. 409 `not_connected` without a stream; limited per account.
pub async fn feeds(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<FeedsBody>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    state.social.set_feeds(&user.uid.to_string(), body.rooms, body.live, Instant::now()).map_err(|e| match e {
        SocialError::TooFast(w) => {
            ApiError::rate_limited(w).with_message("Too many feed changes. Try later.".to_string())
        }
        e => e.into(),
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct AliveBody {
    pub id: u64,
}

/// `POST /v1/social/alive {id}` → 204: the launcher holding the account's stream answers the
/// `check` `id` (another launcher of the account asked to resume), so it keeps the stream.
pub async fn alive(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AliveBody>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    state.social.alive(&user.uid.to_string(), body.id, Instant::now());
    Ok(StatusCode::NO_CONTENT)
}

/// Reads the accounts that changed every [`common::db::ACCOUNT_POLL`] for
/// [`SocialHub::accounts_changed`] (`pp-admin` bans and renames write only the database).
pub async fn account_watcher(state: AppState) {
    let mut since = chrono::Utc::now() - common::db::ACCOUNT_POLL_OVERLAP;
    loop {
        tokio::time::sleep(common::db::ACCOUNT_POLL).await;
        let read = common::db::changed_users(&state.pool, since);
        match tokio::time::timeout(Duration::from_secs(10), read).await {
            Ok(Ok((users, now))) => {
                since = now - common::db::ACCOUNT_POLL_OVERLAP;
                if !users.is_empty() {
                    let wall = chrono::Utc::now();
                    let banned: Vec<uuid::Uuid> = users.iter().filter(|u| u.is_banned(wall)).map(|u| u.uid).collect();
                    let mut ban_messages = HashMap::new();
                    for uid in state.social.connected(&banned) {
                        match crate::store::user_by_uid(&state.pool, uid).await {
                            Ok(Some(u)) if u.is_banned() => drop(ban_messages.insert(uid, u.ban_message())),
                            Ok(_) => {}
                            // The launcher has its own words for a ban without a message.
                            Err(e) => tracing::warn!("reading a banned account's reason failed: {e}"),
                        }
                    }
                    state.social.accounts_changed(&users, &ban_messages, wall);
                    // pp-admin's badges and main icons (`icons.rs`) touch the account too.
                    let uids: Vec<uuid::Uuid> = users.iter().map(|u| u.uid).collect();
                    let online = state.social.connected(&uids);
                    match crate::profile::name_tags(&state.pool, &online).await {
                        Ok(mut tags) => {
                            for uid in online {
                                let tag = tags.remove(&uid).unwrap_or_default();
                                state.social.name_tag_changed(&uid.to_string(), tag);
                            }
                        }
                        Err(e) => tracing::warn!("reading changed accounts' name tags failed: {e}"),
                    }
                }
            }
            Ok(Err(e)) => tracing::warn!("reading changed accounts failed: {e}"),
            Err(_) => tracing::warn!("reading changed accounts timed out"),
        }
    }
}

/// Reads mm's status every [`ROOM_POLL`] while launchers are connected and passes the rooms to
/// the hub, and the feeds' lists to the launchers that asked for them (`crate::feeds`). An
/// unreachable mm changes nothing (the last rooms stay).
pub async fn room_watcher(state: AppState) {
    let mut failing = false;
    loop {
        tokio::time::sleep(ROOM_POLL).await;
        if state.social.is_empty() {
            continue;
        }
        match state.mm_status.get().await {
            Ok(s) => {
                failing = false;
                // First: a launcher must know its player is on a Wii before the match or room it would play a sound for.
                state.social.update_wiis(&s.on_wii);
                state.social.update_rooms(&s.members, mods_rooms_by_uid(&s.mod_members, &s.mod_room_index));
                state.social.update_queues(queue_states(&s.searching, &s.matched));
                let (rooms, live) = state.social.feeds_wanted();
                if rooms {
                    if let Err(e) = crate::rooms::feed(&state).await {
                        tracing::warn!("room list feed: {e}");
                    }
                }
                if live {
                    crate::live::feed(&state, s).await;
                }
            }
            Err(e) => {
                if !failing {
                    tracing::warn!("mm status unavailable for room updates: {e}");
                }
                failing = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use common::rooms::{RoomMode, RoomStatus};

    fn member(n: u8) -> Member {
        let uid = format!(
            "{0}{0}{0}{0}{0}{0}{0}{0}-{0}{0}{0}{0}-4{0}{0}{0}-8{0}{0}{0}-{0}{0}{0}{0}{0}{0}{0}{0}{0}{0}{0}{0}",
            n
        );
        Member {
            uid,
            display_name: format!("p{n}"),
            connect_code: format!("P#{n}"),
            id_key: "00".repeat(32),
            kx: format!("{n:02x}").repeat(32),
            kx_sig: "00".repeat(64),
            created: Default::default(),
            tag: Default::default(),
        }
    }

    fn next(rx: &mut mpsc::Receiver<String>) -> serde_json::Value {
        serde_json::from_str(&rx.try_recv().expect("an event")).unwrap()
    }

    fn account(m: &Member, name: &str, banned: bool) -> common::db::MmUser {
        common::db::MmUser {
            uid: m.uid.parse().unwrap(),
            display_name: name.into(),
            connect_code: Some(m.connect_code.clone()),
            play_key_version: 1,
            banned_until: banned.then(|| chrono::Utc::now() + chrono::Duration::days(1)),
            email_verified: true,
            rating: 0.0,
            ranked_sets: 0,
            unranked_rating: 0.0,
            twos_rating: 0.0,
            chat_muted: false,
            room_name: None,
            mods_room_name: None,
            ranked_cooldown_until: None,
            ranked_cooldown_reason: None,
            mod_ratings: Default::default(),
            ranked_rank: None,
            mod_ranks: Default::default(),
        }
    }

    fn line(id: i64, by: &Member, text: &str) -> GlobalLine {
        GlobalLine {
            id,
            uid: by.uid.clone(),
            display_name: by.display_name.clone(),
            connect_code: by.connect_code.clone(),
            tag: Default::default(),
            text: text.into(),
            at: "2026-12-02T20:00:00Z".into(),
        }
    }

    /// A global chat line reaches every launcher, its author's too, and a new stream's `welcome`
    /// has the last ones; a delete reaches everyone and leaves `welcome`.
    #[test]
    fn global_chat_reaches_everyone_and_deletes_go_too() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        assert_eq!(next(&mut ra)["chat"], json!([]));
        next(&mut ra); // b online
        next(&mut rb);
        assert_eq!(hub.chat_author(&a.uid, now).unwrap().display_name, "p1");
        hub.chat_send(&line(7, &a, "hi all"), false);
        for rx in [&mut ra, &mut rb] {
            let ev = next(rx);
            assert_eq!((ev["type"].as_str(), ev["line"]["id"].as_i64()), (Some("chat"), Some(7)));
            assert_eq!((ev["line"]["displayName"].as_str(), ev["line"]["text"].as_str()), (Some("p1"), Some("hi all")));
        }
        hub.chat_send(&line(8, &b, "hey"), false);
        next(&mut ra);
        next(&mut rb);
        hub.chat_delete(7);
        for rx in [&mut ra, &mut rb] {
            assert_eq!(next(rx), json!({"type": "chat-delete", "id": 7}));
        }
        let (_, mut rc) = hub.connect(member(3), now).unwrap();
        let w = next(&mut rc);
        assert_eq!(w["chat"].as_array().unwrap().iter().map(|l| l["id"].as_i64().unwrap()).collect::<Vec<_>>(), [8]);
    }

    /// A muted author's line goes to their own launcher only and is not kept.
    #[test]
    fn a_muted_authors_global_line_reaches_only_them() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        next(&mut ra);
        next(&mut ra);
        next(&mut rb);
        hub.chat_send(&line(1, &a, "psst"), true);
        assert_eq!(next(&mut ra)["line"]["text"], "psst");
        assert!(rb.try_recv().is_err());
        let (_, mut rc) = hub.connect(member(3), now).unwrap();
        assert_eq!(next(&mut rc)["chat"], json!([]));
    }

    /// Only a connected launcher's account may chat, at the DMs' rate; the hub keeps the last
    /// [`CHAT_HISTORY`] lines.
    #[test]
    fn global_chat_needs_a_stream_and_keeps_the_last_lines() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let a = member(1);
        assert_eq!(hub.chat_author(&a.uid, now), Err(SocialError::NotConnected));
        let _ra = hub.connect(a.clone(), now).unwrap();
        for _ in 0..5 {
            hub.chat_author(&a.uid, now).unwrap();
        }
        assert!(matches!(hub.chat_author(&a.uid, now), Err(SocialError::TooFast(_))));
        assert!(hub.chat_author(&a.uid, now + Duration::from_secs(6)).is_ok());
        hub.chat_restore((0..60).map(|i| line(i, &a, "x")).collect());
        for i in 60..65 {
            hub.chat_send(&line(i, &a, "y"), false);
        }
        let (_, mut rb) = hub.connect(member(2), now).unwrap();
        let ids: Vec<i64> =
            next(&mut rb)["chat"].as_array().unwrap().iter().map(|l| l["id"].as_i64().unwrap()).collect();
        assert_eq!(ids, (15..65).collect::<Vec<_>>());
    }

    /// A rename is listed to the others and tells the renamed launcher to read its account again;
    /// a ban ends the banned launcher's stream and takes it off the list.
    #[test]
    fn renames_and_bans_reach_the_launchers() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        while ra.try_recv().is_ok() {}
        while rb.try_recv().is_ok() {}
        let none = HashMap::new();
        hub.accounts_changed(
            &[account(&b, "Bee", false), account(&a, &a.display_name, false)],
            &none,
            chrono::Utc::now(),
        );
        let ev = next(&mut ra);
        assert_eq!((ev["type"].as_str(), ev["member"]["displayName"].as_str()), (Some("online"), Some("Bee")));
        assert!(ra.try_recv().is_err(), "nothing for an unchanged account");
        assert_eq!(next(&mut rb), json!({"type": "account"}));
        // Seen again by the next look: nothing.
        hub.accounts_changed(&[account(&b, "Bee", false)], &none, chrono::Utc::now());
        assert!(ra.try_recv().is_err() && rb.try_recv().is_err());
        let message = "This account is banned.\nTime: 24h".to_string();
        let messages = HashMap::from([(b.uid.parse().unwrap(), message.clone())]);
        hub.accounts_changed(&[account(&b, "Bee", true)], &messages, chrono::Utc::now());
        assert_eq!(next(&mut rb), json!({"type": "banned", "message": message}));
        assert!(rb.try_recv().is_err(), "its stream is over");
        assert_eq!(next(&mut ra), json!({"type": "offline", "uid": b.uid}));
        assert_eq!(hub.online_count(), 1);
    }

    /// A muted sender's DM is answered as sent and goes nowhere.
    #[test]
    fn a_muted_senders_dms_go_nowhere() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, _ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        while rb.try_recv().is_ok() {}
        let sealed = vec![7u8; MIN_BOX_BYTES];
        hub.dm(&a.uid, &b.uid, &sealed, true, now).unwrap();
        assert!(rb.try_recv().is_err());
        assert_eq!(hub.dm(&a.uid, &member(3).uid, &sealed, true, now), Err(SocialError::Offline));
    }

    fn room(uid: &str, code: &str, joinable: bool) -> RoomMember {
        RoomMember {
            uid: uid.into(),
            code: code.into(),
            players: 1,
            open_slots: 2,
            mode: RoomMode::OneVsOne,
            status: RoomStatus::Waiting,
            joinable,
            host: false,
            name: None,
            twos: false,
        }
    }

    #[test]
    fn presence_dm_and_replace() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let w = next(&mut ra);
        assert_eq!(w["type"], "welcome");
        assert_eq!(w["online"].as_array().unwrap().len(), 0);
        let (cb, mut rb) = hub.connect(b.clone(), now).unwrap();
        assert_eq!(next(&mut rb)["online"][0]["uid"], a.uid.as_str());
        let ev = next(&mut ra);
        assert_eq!((ev["type"].as_str(), ev["member"]["kx"].as_str()), (Some("online"), Some(b.kx.as_str())));

        let sealed = vec![7u8; MIN_BOX_BYTES];
        hub.dm(&a.uid, &b.uid, &sealed, false, now).unwrap();
        let ev = next(&mut rb);
        assert_eq!(ev["type"], "dm");
        assert_eq!(ev["from"], a.uid.as_str());
        assert_eq!(ev["kx"], a.kx.as_str());
        assert_eq!(ev["box"], "07".repeat(MIN_BOX_BYTES));
        assert_eq!(hub.dm(&a.uid, &a.uid, &sealed, false, now), Err(SocialError::ToSelf));
        assert_eq!(hub.dm(&a.uid, &member(3).uid, &sealed, false, now), Err(SocialError::Offline));
        assert_eq!(hub.dm(&member(3).uid, &a.uid, &sealed, false, now), Err(SocialError::NotConnected));
        for _ in 0..4 {
            hub.dm(&a.uid, &b.uid, &sealed, false, now).unwrap();
        }
        assert!(matches!(hub.dm(&a.uid, &b.uid, &sealed, false, now), Err(SocialError::TooFast(_))));

        // B logs in elsewhere: the old stream gets `replaced` and ends; A sees B's new key only.
        let mut b2 = b.clone();
        b2.kx = "ee".repeat(32);
        let (cb2, mut rb2) = hub.connect(b2, now).unwrap();
        while let Ok(ev) = rb.try_recv() {
            let ev: serde_json::Value = serde_json::from_str(&ev).unwrap();
            if ev["type"] == "replaced" {
                break;
            }
            assert_eq!(ev["type"], "dm");
        }
        assert!(rb.try_recv().is_err(), "the old stream's sender is gone");
        assert_eq!(next(&mut rb2)["type"], "welcome");
        // The old stream's end does not take the new one offline.
        hub.disconnect(&b.uid, cb);
        assert_eq!(hub.online_count(), 2);
        let ev = next(&mut ra);
        assert_eq!(ev["member"]["kx"], "ee".repeat(32));
        assert!(ra.try_recv().is_err());
        hub.disconnect(&b.uid, cb2);
        assert_eq!(next(&mut ra), json!({"type": "offline", "uid": b.uid}));
        assert_eq!(hub.online_count(), 1);
    }

    /// Bug report #835: a launcher's reconnect doesn't take the stream from another launcher of
    /// the account that answers its `check`; one that doesn't answer is replaced.
    #[test]
    fn a_resume_takes_over_only_from_a_launcher_that_does_not_answer() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let pc = member(1);
        let mut mac = member(1);
        mac.id_key = "11".repeat(32);
        let (_, mut rpc) = hub.connect(pc.clone(), now).unwrap();
        assert_eq!(next(&mut rpc)["type"], "welcome");

        // The Mac wakes and reconnects: the PC is asked first.
        let refused = hub.connect_as(mac.clone(), true, now).unwrap_err();
        assert_eq!(refused, SocialError::Elsewhere(CHECK_WAIT));
        let check = next(&mut rpc);
        assert_eq!(check["type"], "check");
        let id = check["id"].as_u64().unwrap();
        let later = now + Duration::from_secs(3);
        assert_eq!(
            hub.connect_as(mac.clone(), true, later).unwrap_err(),
            SocialError::Elsewhere(CHECK_WAIT - Duration::from_secs(3))
        );
        assert!(rpc.try_recv().is_err(), "one check at a time");
        // The PC answers (a wrong id is no answer): the Mac is refused for a minute, without more checks.
        hub.alive(&pc.uid, id + 1000, later);
        hub.alive(&pc.uid, id, later);
        let t = now + CHECK_WAIT + Duration::from_secs(1);
        assert_eq!(hub.connect_as(mac.clone(), true, t).unwrap_err(), SocialError::Elsewhere(ALIVE_FOR));
        assert!(rpc.try_recv().is_err());
        assert_eq!(hub.online_count(), 1);

        // A minute on, it is asked again; this time nothing answers (the PC went to sleep).
        let t = later + ALIVE_FOR;
        assert!(hub.connect_as(mac.clone(), true, t).is_err());
        assert_eq!(next(&mut rpc)["type"], "check");
        let (_, mut rmac) = hub.connect_as(mac.clone(), true, t + CHECK_WAIT).unwrap();
        assert_eq!(next(&mut rpc)["type"], "replaced");
        assert_eq!(next(&mut rmac)["type"], "welcome");

        // The launcher's own earlier stream (same key) is replaced at once, as is any stream by a
        // fresh connect (a launcher started, a log in).
        let (_, mut rmac2) = hub.connect_as(mac.clone(), true, t + CHECK_WAIT).unwrap();
        assert_eq!(next(&mut rmac)["type"], "replaced");
        assert_eq!(next(&mut rmac2)["type"], "welcome");
        let (_, mut rpc2) = hub.connect(pc.clone(), t + CHECK_WAIT).unwrap();
        assert_eq!(next(&mut rmac2)["type"], "replaced");
        assert_eq!(next(&mut rpc2)["type"], "welcome");
        assert_eq!(hub.online_count(), 1);
    }

    #[test]
    fn invites_need_a_joinable_room() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        next(&mut ra);
        next(&mut ra);
        next(&mut rb);
        let full = room(&a.uid, "KFQB", false);
        assert_eq!(hub.invite(&a.uid, &b.uid, InviterRoom::Pplus(&full), None, now), Err(SocialError::RoomFull));
        let open = room(&a.uid, "KFQB", true);
        assert_eq!(
            hub.invite(&a.uid, &b.uid, InviterRoom::Pplus(&open), Some("KFQB"), now),
            Err(SocialError::AlreadyInRoom)
        );
        assert_eq!(hub.invite(&a.uid, &a.uid, InviterRoom::Pplus(&open), None, now), Err(SocialError::ToSelf));
        assert_eq!(hub.invite(&a.uid, &b.uid, InviterRoom::Pplus(&open), Some("BCDF"), now), Ok(InviteKind::Room));
        let ev = next(&mut rb);
        assert_eq!(ev["type"], "invite");
        assert_eq!(ev["kind"], "room");
        assert_eq!(ev["from"], a.uid.as_str());
        assert_eq!(ev["room"]["code"], "KFQB");
        assert_eq!(ev["room"]["openSlots"], 2);
        assert!(matches!(
            hub.invite(&a.uid, &b.uid, InviterRoom::Pplus(&open), None, now),
            Err(SocialError::TooFast(_))
        ));
        hub.invite(&a.uid, &b.uid, InviterRoom::Pplus(&open), None, now + Duration::from_secs(6)).unwrap();
        next(&mut rb);
        // Answered once: B declines, A hears it; a second answer finds nothing.
        hub.answer(&b.uid, &a.uid, false, now).unwrap();
        let ev = next(&mut ra);
        assert_eq!(
            (ev["type"].as_str(), ev["accept"].as_bool(), ev["kind"].as_str()),
            (Some("invite-answer"), Some(false), Some("room"))
        );
        assert_eq!(hub.answer(&b.uid, &a.uid, true, now), Err(SocialError::NoInvite));
    }

    #[test]
    fn direct_invites_outside_rooms() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        next(&mut ra);
        next(&mut ra);
        next(&mut rb);
        assert_eq!(hub.invite(&a.uid, &b.uid, InviterRoom::None, Some("KFQB"), now), Ok(InviteKind::Direct));
        let ev = next(&mut rb);
        assert_eq!(ev, json!({"type": "invite", "from": a.uid, "kind": "direct", "connectCode": a.connect_code}));
        assert_eq!(hub.answer(&a.uid, &b.uid, true, now), Err(SocialError::NoInvite), "only the invitee answers");
        hub.answer(&b.uid, &a.uid, true, now).unwrap();
        let ev = next(&mut ra);
        assert_eq!(
            ev,
            json!({"type": "invite-answer", "by": b.uid, "kind": "direct", "accept": true, "connectCode": b.connect_code})
        );
        // Expired invites can't be answered.
        hub.invite(&a.uid, &b.uid, InviterRoom::None, None, now + Duration::from_secs(6)).unwrap();
        let late = now + INVITE_TTL + Duration::from_secs(7);
        assert_eq!(hub.answer(&b.uid, &a.uid, true, late), Err(SocialError::NoInvite));
    }

    #[test]
    fn room_changes_reach_their_player() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let a = member(1);
        hub.update_rooms(&[room(&a.uid, "KFQB", true)], HashMap::new());
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        assert_eq!(next(&mut ra)["room"]["code"], "KFQB");
        hub.update_rooms(&[room(&a.uid, "KFQB", true)], HashMap::new());
        assert!(ra.try_recv().is_err(), "nothing changed");
        hub.update_rooms(&[room(&a.uid, "KFQB", false)], HashMap::new());
        assert_eq!(next(&mut ra)["room"]["joinable"], false);
        hub.update_rooms(&[], HashMap::new());
        assert_eq!(next(&mut ra), json!({"type": "room", "room": null}));
    }

    fn mods_index(code: &str, players: u8, open: u8) -> PublicModRoom {
        serde_json::from_value(json!({
            "code": code, "build": {"hash": "ab".repeat(32), "name": "REX Raturdays TE"},
            "hostName": "p1", "players": players, "open": open,
        }))
        .unwrap()
    }

    fn mods_member(m: &Member, code: &str) -> ModRoomMember {
        ModRoomMember { uid: m.uid.clone(), code: code.into(), host: true, name: None }
    }

    #[test]
    fn other_games_rooms_reach_their_player() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let rooms = |players| mods_rooms_by_uid(&[mods_member(&a, "PXPH")], &[mods_index("PXPH", players, 2)]);
        hub.update_rooms(&[], rooms(1));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let welcome = next(&mut ra);
        assert_eq!(welcome["room"], json!(null));
        assert_eq!(
            welcome["modsRoom"],
            json!({"code": "PXPH", "game": "REX Raturdays TE", "players": 1, "open": 2, "joinable": true})
        );
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        assert_eq!(next(&mut rb)["modsRoom"], json!(null), "B is in no room");
        next(&mut ra);
        hub.update_rooms(&[], rooms(1));
        assert!(ra.try_recv().is_err(), "nothing changed");
        hub.update_rooms(&[], rooms(2));
        let ev = next(&mut ra);
        assert_eq!((ev["type"].as_str(), ev["room"]["joinable"].as_bool()), (Some("mods-room"), Some(false)));
        assert!(rb.try_recv().is_err(), "B's room did not change");
        hub.update_rooms(&[], HashMap::new());
        assert_eq!(next(&mut ra), json!({"type": "mods-room", "room": null}));
    }

    #[test]
    fn invites_to_other_games_rooms() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        next(&mut ra);
        next(&mut ra);
        next(&mut rb);
        let full = OwnModsRoom::of(&mods_index("PXPH", 2, 2));
        assert_eq!(hub.invite(&a.uid, &b.uid, InviterRoom::Mods(&full), None, now), Err(SocialError::RoomFull));
        let open = OwnModsRoom::of(&mods_index("PXPH", 1, 2));
        assert_eq!(
            hub.invite(&a.uid, &b.uid, InviterRoom::Mods(&open), Some("PXPH"), now),
            Err(SocialError::AlreadyInRoom)
        );
        assert_eq!(hub.invite(&a.uid, &b.uid, InviterRoom::Mods(&open), None, now), Ok(InviteKind::Mods));
        assert_eq!(
            next(&mut rb),
            json!({"type": "invite", "from": a.uid, "kind": "mods", "room": {
                "code": "PXPH", "game": "REX Raturdays TE", "players": 1, "open": 2, "joinable": true,
            }})
        );
        hub.answer(&b.uid, &a.uid, true, now).unwrap();
        let ev = next(&mut ra);
        assert_eq!((ev["kind"].as_str(), ev["accept"].as_bool()), (Some("mods"), Some(true)));
    }

    fn qp(m: &Member) -> common::rooms::QueuePlayer {
        common::rooms::QueuePlayer {
            uid: m.uid.clone(),
            display_name: m.display_name.clone(),
            connect_code: m.connect_code.clone(),
            wii: false,
        }
    }

    fn in_match(m: &Member, wins: u32, team: Option<u32>, pair: u8) -> common::rooms::QueueMatchPlayer {
        common::rooms::QueueMatchPlayer { player: qp(m), wins, team, pair }
    }

    #[test]
    fn searches_and_matches_reach_their_player() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let mut b_tagged = b.clone();
        b_tagged.tag.main = Some("fox".into());
        let since = "2026-11-14T21:00:00.000Z".to_string();
        let search = common::rooms::QueueSearcher {
            uid: a.uid.clone(),
            mode: "ranked".into(),
            since: since.clone(),
            partner: None,
            game: "pplus".into(),
            held: false,
        };
        // A's search is in the snapshot before A's launcher connects: `welcome` has it.
        hub.update_queues(queue_states(std::slice::from_ref(&search), &[]));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let w = next(&mut ra);
        assert_eq!(w["queue"], json!({"state": "searching", "mode": "ranked", "since": since}));
        let (_, mut rb) = hub.connect(b_tagged.clone(), now).unwrap();
        assert!(next(&mut rb)["queue"].is_null(), "B searches nothing");
        next(&mut ra); // B online
        hub.update_queues(queue_states(std::slice::from_ref(&search), &[]));
        assert!(ra.try_recv().is_err() && rb.try_recv().is_err(), "nothing changed");

        // Matched: game 1, 0-0, the other player with their main; then a game goes by.
        let mut m = common::rooms::QueueMatch {
            mode: "ranked".into(),
            players: vec![in_match(&a, 0, None, 0), in_match(&b, 0, None, 0)],
            game: 1,
            live_id: None,
        };
        hub.update_queues(queue_states(&[], std::slice::from_ref(&m)));
        let ev = next(&mut ra);
        assert_eq!(
            ev,
            json!({"type": "queue", "queue": {"state": "playing", "mode": "ranked", "game": 1, "wins": [0, 0],
                "opponents": [{"uid": b.uid, "displayName": "p2", "connectCode": "P#2", "main": "fox"}]}})
        );
        assert_eq!(next(&mut rb)["queue"]["opponents"][0]["uid"], a.uid.as_str());
        m.game = 2;
        m.players[1].wins = 1;
        m.live_id = Some("s1".into());
        hub.update_queues(queue_states(&[], std::slice::from_ref(&m)));
        let ev = next(&mut ra);
        assert_eq!((ev["queue"]["game"].as_u64(), &ev["queue"]["wins"]), (Some(2), &json!([0, 1])));
        assert_eq!(ev["queue"]["liveId"], "s1");
        assert_eq!(next(&mut rb)["queue"]["wins"], json!([1, 0]), "the player's side first");
        // The match ends.
        hub.update_queues(HashMap::new());
        assert_eq!(next(&mut ra), json!({"type": "queue", "queue": null}));
        assert_eq!(next(&mut rb), json!({"type": "queue", "queue": null}));
    }

    #[test]
    fn a_launcher_is_told_its_player_is_on_a_wii() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        // On the Wii before the launcher connects: `welcome` has it.
        hub.update_wiis(std::slice::from_ref(&a.uid));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        assert_eq!(next(&mut ra)["wii"], true);
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        assert_eq!(next(&mut rb)["wii"], false);
        next(&mut ra); // B online
        hub.update_wiis(std::slice::from_ref(&a.uid));
        assert!(ra.try_recv().is_err() && rb.try_recv().is_err(), "nothing changed");
        // A switches the Wii off, B turns one on; each is told only of their own.
        hub.update_wiis(std::slice::from_ref(&b.uid));
        assert_eq!(next(&mut ra), json!({"type": "wii", "on": false}));
        assert_eq!(next(&mut rb), json!({"type": "wii", "on": true}));
        assert!(ra.try_recv().is_err() && rb.try_recv().is_err());
    }

    #[test]
    fn twos_opponents_are_the_other_team() {
        let (a, b, c, d) = (member(1), member(2), member(3), member(4));
        let uids = |q: &QueueState| match q {
            QueueState::Playing { opponents, .. } => opponents.iter().map(|p| p.display_name.clone()).collect(),
            _ => Vec::new(),
        };
        // A and B queued together; C and D alone: before a game, the pair faces the two others.
        let m = common::rooms::QueueMatch {
            mode: "twos".into(),
            players: vec![
                in_match(&a, 0, None, 1),
                in_match(&b, 0, None, 1),
                in_match(&c, 0, None, 0),
                in_match(&d, 0, None, 0),
            ],
            game: 1,
            live_id: None,
        };
        let s = queue_states(&[], std::slice::from_ref(&m));
        assert_eq!(uids(&s[&a.uid]), ["p3", "p4"]);
        assert_eq!(uids(&s[&c.uid]), ["p1", "p2"]);
        // A game streamed says the teams: A+C against B+D.
        let teams = [0, 1, 0, 1];
        let mut m2 = m.clone();
        for (p, t) in m2.players.iter_mut().zip(teams) {
            p.team = Some(t);
            p.wins = if t == 0 { 1 } else { 0 };
        }
        let s = queue_states(&[], std::slice::from_ref(&m2));
        assert_eq!(uids(&s[&a.uid]), ["p2", "p4"]);
        assert!(matches!(&s[&b.uid], QueueState::Playing { wins: [0, 1], .. }));
        // A search wins over a match, with its partner.
        let search = common::rooms::QueueSearcher {
            uid: a.uid.clone(),
            mode: "twos".into(),
            since: "2026-11-14T21:00:00.000Z".into(),
            partner: Some(qp(&b)),
            game: "pplus".into(),
            held: false,
        };
        let s = queue_states(&[search], std::slice::from_ref(&m));
        let json = serde_json::to_value(&s[&a.uid]).unwrap();
        assert_eq!(json["state"], "searching");
        assert_eq!(json["partner"], json!({"uid": b.uid, "displayName": "p2", "connectCode": "P#2"}));
    }

    #[test]
    fn a_launcher_that_stops_reading_is_dropped() {
        let hub = SocialHub::new(false);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, _ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        let sealed = vec![1u8; MIN_BOX_BYTES];
        // A's queue holds `welcome`, `online` and then fills up.
        let mut sent = 0;
        while hub.dm(&b.uid, &a.uid, &sealed, false, now).is_ok() {
            sent += 1;
            assert!(sent <= QUEUE);
        }
        assert_eq!(sent, QUEUE - 2);
        assert_eq!(hub.online_count(), 1);
        next(&mut rb);
        assert_eq!(next(&mut rb), json!({"type": "offline", "uid": a.uid}));
    }

    fn obj(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        v.as_object().unwrap().clone()
    }

    /// Reads the events waiting and applies the feed's `type` events to `copy`, as a launcher does; the other events
    /// are skipped. Returns how many feed events came.
    fn follow(
        rx: &mut mpsc::Receiver<String>,
        kind: &str,
        copy: &mut serde_json::Map<String, serde_json::Value>,
    ) -> usize {
        let mut n = 0;
        while let Ok(e) = rx.try_recv() {
            let e: serde_json::Value = serde_json::from_str(&e).unwrap();
            if e["type"] != kind {
                continue;
            }
            n += 1;
            if let Some(full) = e.get("full") {
                *copy = full.as_object().unwrap().clone();
            } else {
                crate::feeds::apply(copy, e["patch"].as_object().unwrap());
            }
        }
        n
    }

    #[test]
    fn the_room_list_feed_sends_the_list_then_its_changes() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        assert_eq!(hub.feeds_wanted(), (false, false));
        assert_eq!(hub.set_feeds(&member(3).uid, Some(true), None, now), Err(SocialError::NotConnected));
        hub.set_feeds(&a.uid, Some(true), None, now).unwrap();
        assert_eq!(hub.feeds_wanted(), (true, false));
        let room = |code: &str, players: u32| json!({"code": code, "players": players});
        let own = |uid: &str| {
            if uid == a.uid {
                obj(json!({"yourRoom": {"code": "AAAA"}}))
            } else {
                serde_json::Map::new()
            }
        };
        let list1 = obj(json!({"online": 2, "rooms": [room("AAAA", 1)], "updatedAt": "1"}));
        hub.send_rooms(list1.clone(), own, now);
        let mut copy = serde_json::Map::new();
        assert_eq!(follow(&mut ra, "rooms", &mut copy), 1);
        assert_eq!(copy["rooms"], json!([room("AAAA", 1)]));
        assert_eq!(copy["yourRoom"]["code"], "AAAA");
        assert_eq!(follow(&mut rb, "rooms", &mut serde_json::Map::new()), 0, "B didn't ask");

        // Nothing changed but the time: nothing goes out.
        let t = now + Duration::from_secs(1);
        hub.send_rooms(obj(json!({"online": 2, "rooms": [room("AAAA", 1)], "updatedAt": "2"})), own, t);
        assert!(ra.try_recv().is_err());

        // A change goes as a patch; A leaving its room clears `yourRoom`.
        let list3 = obj(json!({"online": 3, "rooms": [room("BBBB", 2), room("AAAA", 2)], "updatedAt": "3"}));
        hub.send_rooms(list3.clone(), |_| serde_json::Map::new(), t);
        let e = next(&mut ra);
        assert!(e.get("patch").is_some(), "{e}");
        crate::feeds::apply(&mut copy, e["patch"].as_object().unwrap());
        assert_eq!(copy["rooms"], list3["rooms"]);
        assert_eq!(copy["online"], 3);
        assert!(!copy.contains_key("yourRoom"));

        // B asks now: the whole list at the next send, while A gets the change only.
        hub.set_feeds(&b.uid, Some(true), Some(false), t).unwrap();
        let list4 = obj(json!({"online": 3, "rooms": [room("BBBB", 2)], "updatedAt": "4"}));
        hub.send_rooms(list4.clone(), |_| serde_json::Map::new(), t);
        let mut copy_b = serde_json::Map::new();
        assert_eq!(follow(&mut rb, "rooms", &mut copy_b), 1);
        assert_eq!(copy_b["rooms"], list4["rooms"]);
        assert_eq!(next(&mut ra)["patch"]["rooms"], json!({"remove": ["AAAA"]}));

        // A minute on, the whole list again even without a change.
        hub.send_rooms(list4.clone(), |_| serde_json::Map::new(), t + crate::feeds::FULL_EVERY);
        assert_eq!(next(&mut ra)["full"]["updatedAt"], "4");

        // Turned off: nothing more.
        hub.set_feeds(&a.uid, Some(false), None, t).unwrap();
        hub.send_rooms(list1, |_| serde_json::Map::new(), t);
        assert!(ra.try_recv().is_err());
    }

    #[test]
    fn the_live_feed_reaches_those_who_asked() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let (a, b) = (member(1), member(2));
        let (_, mut ra) = hub.connect(a.clone(), now).unwrap();
        let (_, mut rb) = hub.connect(b.clone(), now).unwrap();
        hub.set_feeds(&a.uid, None, Some(true), now).unwrap();
        assert_eq!(hub.feeds_wanted(), (false, true));
        let g = |id: &str, n: u32| json!({"id": id, "game": {"number": n}});
        hub.send_live(obj(json!({"games": [g("a", 1)]})), now);
        let mut copy = serde_json::Map::new();
        assert_eq!(follow(&mut ra, "live", &mut copy), 1);
        hub.send_live(obj(json!({"games": [g("b", 1), g("a", 2)]})), now);
        assert_eq!(follow(&mut ra, "live", &mut copy), 1);
        assert_eq!(copy["games"], json!([g("b", 1), g("a", 2)]));
        assert_eq!(follow(&mut rb, "live", &mut serde_json::Map::new()), 0);
    }

    #[test]
    fn feed_changes_are_limited() {
        let hub = SocialHub::new(true);
        let now = Instant::now();
        let a = member(1);
        let (_, _ra) = hub.connect(a.clone(), now).unwrap();
        let mut ok = 0;
        while hub.set_feeds(&a.uid, Some(ok % 2 == 0), None, now).is_ok() {
            ok += 1;
            assert!(ok <= 30);
        }
        assert_eq!(ok, 30);
    }

    #[test]
    fn group_ids() {
        let (a, b) = (member(1).uid, member(2).uid);
        assert_eq!(dm_group(&a, &b), dm_group(&b, &a));
        assert!(common::chat::is_group_id(&dm_group(&a, &b)));
        assert_eq!(session_group(&a), format!("dm-{a}"));
    }
}
