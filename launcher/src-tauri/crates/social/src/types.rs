//! The launcher's social features (docs/social-protocol.md), as the page sees them: who is
//! online, direct message conversations, invites. The launcher (social_client.rs) holds the
//! connection, the keys and this state, and sends the page the changes.
//!
//! Fields are declared in the order the page has always seen the keys in.

use indexmap::IndexMap;
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::Value;

pub use ppo_common::badges::NameBadge;

/// A number as JavaScript has it, written to JSON without a fraction when it has none (a time in
/// ms, which a history file may hold as any number).
pub(crate) fn js_number<S: Serializer>(n: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
        serializer.serialize_i64(*n as i64)
    } else {
        serializer.serialize_f64(*n)
    }
}

/// The player's own room (from mm, through accounts), or the inviter's in an invite.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialRoom {
    pub code: String,
    pub players: u8,
    pub open_slots: u8,
    /// "1v1" | "ffa" | "teams"
    pub mode: String,
    /// "waiting" | "starting" | "in-game" | "searching" (a 2v2 party searching the queue).
    pub status: String,
    /// An open slot is empty.
    pub joinable: bool,
    /// A 2v2 party (docs/design/2v2.md), not a room: invites are to "your 2v2".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub twos: Option<bool>,
}

/// The player's own Other Games room (from mm, through accounts), or the inviter's in an invite to
/// one (bug report #470): the envelope says "Invite to <game>".
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialModsRoom {
    pub code: String,
    /// The room's game, as its host's launcher names it.
    pub game: String,
    pub players: u8,
    /// Its open seats.
    pub open: u8,
    /// An open seat is empty.
    pub joinable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialPlayer {
    pub uid: String,
    pub display_name: String,
    /// `ABCD#123`
    pub connect_code: String,
    /// They play this match on a real Wii (the queue box's opponents).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub wii: bool,
    /// Their flag code, when they show it beside their name (docs/design/profiles.md).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Their primary main's character key, when they show it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    /// The icon an admin set in place of their primary main (docs/design/profiles.md §10).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_icon: Option<String>,
    /// Its hover text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_icon_label: Option<String>,
    /// The badges an admin gave them, each with where it shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badges: Option<Vec<NameBadge>>,
}

impl SocialPlayer {
    /// `{ uid, displayName, connectCode }`
    pub fn bare(uid: &str, display_name: &str, connect_code: &str) -> Self {
        Self {
            uid: uid.into(),
            display_name: display_name.into(),
            connect_code: connect_code.into(),
            wii: false,
            country: None,
            main: None,
            main_icon: None,
            main_icon_label: None,
            badges: None,
        }
    }
}

/// A line of the launchers' global chat (docs/design/global-chat.md): its author as the online
/// list shows them, then the text. Not end-to-end encrypted.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalChatLine {
    /// React key: `g<id>` once the server has it, `p<n>` while the player's own line is on its way.
    pub key: String,
    /// The server's id (0 while pending).
    pub id: i64,
    pub author: SocialPlayer,
    pub text: String,
    /// Unix ms.
    #[serde(serialize_with = "js_number")]
    pub at: f64,
    /// The player's own line, shown before the server answered (dropped if it refuses it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<bool>,
}

impl GlobalChatLine {
    pub fn is_pending(&self) -> bool {
        self.pending == Some(true)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GlobalChatState {
    /// Oldest first.
    pub lines: Vec<GlobalChatLine>,
    /// The server keeps older lines than the first (scrolling up reads them).
    pub more: bool,
    /// Older lines are being read.
    pub loading_older: bool,
}

/// A notification an admin sent to every launcher (docs/social-protocol.md §11): the page shows it until the player
/// closes it or the server says it is gone (withdrawn, or a day old).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Notice {
    pub id: i64,
    /// Plain text, with line breaks.
    pub text: String,
    /// Unix ms.
    #[serde(serialize_with = "js_number")]
    pub at: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatLine {
    pub id: String,
    /// Sent by this launcher (else by the conversation's other player).
    pub own: bool,
    pub text: String,
    /// Unix ms.
    #[serde(serialize_with = "js_number")]
    pub at: f64,
    /// A received line's signature, kept so the line can be reported (absent on lines saved before it was kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<ChatProof>,
}

/// What proves who sent a DM line (docs/chat-protocol.md §4): its sequence number (decimal), the
/// sender's signature (hex) and, when the cleaner changed the text, the text as it was signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatProof {
    pub seq: String,
    pub sig: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
}

/// Older lines of a conversation, from the history on disk (docs/social-protocol.md §8), oldest
/// first. `before` asks for the page older than this one; null once the history's start is reached.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryPage {
    pub lines: Vec<ChatLine>,
    pub before: Option<String>,
}

impl HistoryPage {
    pub fn empty() -> Self {
        Self { lines: Vec::new(), before: None }
    }
}

/// A conversation in the messages list (the chat bar's pinned button): its player and newest line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConversationSummary {
    pub player: SocialPlayer,
    pub last: ChatLine,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conversation {
    pub player: SocialPlayer,
    pub lines: Vec<ChatLine>,
    /// Lines from the other player not yet seen. Ignored players' lines never count.
    pub unread: u32,
    pub online: bool,
}

/// A P+ room, an Other Games room, or a Direct 1v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InviteKind {
    Room,
    Mods,
    Direct,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    pub id: String,
    pub from: SocialPlayer,
    pub kind: InviteKind,
    /// `kind: "room"`: the room to join.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<SocialRoom>,
    /// `kind: "mods"`: the Other Games room to join.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mods_room: Option<SocialModsRoom>,
    /// Unix ms.
    #[serde(serialize_with = "js_number")]
    pub received_at: f64,
}

/// A friend, or a player in a friend request (docs/design/friends.md).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Friend {
    #[serde(flatten)]
    pub player: SocialPlayer,
    /// ISO 8601: when they became friends, or when the request was sent.
    pub since: String,
}

/// `GET /v1/friends`, as the launcher last read it.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct FriendsState {
    /// Read at least once since connecting.
    pub loaded: bool,
    /// By name, online or not.
    pub friends: Vec<Friend>,
    /// Requests to the player, newest first.
    pub incoming: Vec<Friend>,
    /// The player's own requests waiting for an answer, newest first.
    pub outgoing: Vec<Friend>,
}

/// The player's own search or match (docs/design/launcher-redesign.md §7), from mm through
/// accounts like `room`. The game searches; the launcher only shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum QueueState {
    #[serde(rename_all = "camelCase")]
    Searching {
        /// "unranked" | "ranked" | "twos" | "direct"
        mode: String,
        /// When this search started (ISO 8601).
        since: String,
        /// 2v2: the partner searching with the player, if any.
        #[serde(skip_serializing_if = "Option::is_none")]
        partner: Option<SocialPlayer>,
    },
    #[serde(rename_all = "camelCase")]
    Playing {
        mode: String,
        /// The other side (2v2: both opponents).
        opponents: Vec<SocialPlayer>,
        /// The game number the players see.
        game: u32,
        /// Games won in the set so far: the player's side first.
        wins: [u32; 2],
        /// The /v1/live stream, when it is listed.
        #[serde(skip_serializing_if = "Option::is_none")]
        live_id: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SocialStatus {
    /// Not logged in, or online play not set up.
    Off,
    Connecting,
    Online,
    /// Lost; retrying.
    Reconnecting,
}

/// The lists the social stream can carry instead of polls (feeds.rs): Home's room list and Spectate's live games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Feed {
    Rooms,
    Live,
}

impl Feed {
    pub const ALL: [Feed; 2] = [Feed::Rooms, Feed::Live];

    pub fn name(self) -> &'static str {
        match self {
            Feed::Rooms => "rooms",
            Feed::Live => "live",
        }
    }
}

/// `Record<Feed, boolean>`, written `{ rooms, live }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Feeds {
    pub rooms: bool,
    pub live: bool,
}

impl Feeds {
    pub fn get(&self, feed: Feed) -> bool {
        match feed {
            Feed::Rooms => self.rooms,
            Feed::Live => self.live,
        }
    }

    pub fn set(&mut self, feed: Feed, on: bool) {
        match feed {
            Feed::Rooms => self.rooms = on,
            Feed::Live => self.live = on,
        }
    }
}

/// A key of the state that `emptyState()` does not have: it is added, after the others, by the
/// first update that names it, and then stays (a JavaScript object's keys keep the order they were
/// first written in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateKey {
    Message,
    You,
    GlobalChat,
    Feeds,
    Notices,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SocialState {
    pub status: SocialStatus,
    /// Online players, the player excluded, by name.
    pub online: Vec<SocialPlayer>,
    pub room: Option<SocialRoom>,
    /// The player's own Other Games room (null when none, or from an older server).
    pub mods_room: Option<SocialModsRoom>,
    /// The player's own search or match; null when neither.
    pub queue: Option<QueueState>,
    /// The player's game online is on a real Wii: the launcher plays no sounds. In the page's state only while true.
    pub wii: bool,
    /// Ignored uids (shared with the game's chat: `<User>/Online/chat-hidden.json`).
    pub ignored: Vec<String>,
    /// By the other player's uid.
    pub conversations: IndexMap<String, Conversation>,
    pub invites: Vec<Invite>,
    pub friends: FriendsState,
    /// Friend requests that arrived while the launcher was open, shown as pop-ups until answered or
    /// closed (they don't time out; a closed one stays in Friends > Requests).
    pub request_popups: Vec<Friend>,
    /// Why the list is not there (shown while `status` isn't `online`). `None`: `undefined`.
    pub message: Option<Value>,
    pub you: Option<String>,
    /// The global chat under the online list (absent before the first welcome).
    pub global_chat: Option<GlobalChatState>,
    /// Which feeds' lists come on the stream (feeds.rs): true once its whole list came this
    /// connection; while false (or `None`: no stream) the renderer polls that list.
    pub feeds: Option<Feeds>,
    /// The notifications to every launcher, oldest first (absent before the first one, and from an older server).
    pub notices: Option<Vec<Notice>>,
    /// The keys above that have been written (with a value or with `undefined`), in the order they
    /// first were.
    pub late_keys: Vec<LateKey>,
}

impl SocialState {
    /// `emptyState()`
    pub fn empty() -> Self {
        Self {
            status: SocialStatus::Off,
            online: Vec::new(),
            room: None,
            mods_room: None,
            queue: None,
            wii: false,
            ignored: Vec::new(),
            conversations: IndexMap::new(),
            invites: Vec::new(),
            friends: FriendsState::default(),
            request_popups: Vec::new(),
            message: None,
            you: None,
            global_chat: None,
            feeds: None,
            notices: None,
            late_keys: Vec::new(),
        }
    }

    /// `{ ...state, ...emptyState() }`: the keys `emptyState()` has are as it has them; the others
    /// (`message`, `you`, `globalChat`, `feeds`, `notices`) stay as they are.
    pub fn reset(&mut self) {
        let empty = Self::empty();
        self.status = empty.status;
        self.online = empty.online;
        self.room = empty.room;
        self.mods_room = empty.mods_room;
        self.queue = empty.queue;
        self.wii = empty.wii;
        self.ignored = empty.ignored;
        self.conversations = empty.conversations;
        self.invites = empty.invites;
        self.friends = empty.friends;
        self.request_popups = empty.request_popups;
    }

    fn wrote(&mut self, key: LateKey) {
        if !self.late_keys.contains(&key) {
            self.late_keys.push(key);
        }
    }

    /// `{ ...state, message }` (`None`: `message: undefined`, the key is still written).
    pub fn set_message(&mut self, message: Option<Value>) {
        self.message = message;
        self.wrote(LateKey::Message);
    }

    pub fn set_you(&mut self, you: Option<String>) {
        self.you = you;
        self.wrote(LateKey::You);
    }

    pub fn set_global_chat(&mut self, chat: GlobalChatState) {
        self.global_chat = Some(chat);
        self.wrote(LateKey::GlobalChat);
    }

    pub fn set_feeds(&mut self, feeds: Option<Feeds>) {
        self.feeds = feeds;
        self.wrote(LateKey::Feeds);
    }

    pub fn set_notices(&mut self, notices: Vec<Notice>) {
        self.notices = Some(notices);
        self.wrote(LateKey::Notices);
    }
}

fn or_undefined<T: Serialize>(value: &Option<T>) -> Result<Value, serde_json::Error> {
    match value {
        Some(v) => serde_json::to_value(v),
        None => Ok(ppo_ipc::js::undefined()),
    }
}

impl Serialize for SocialState {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(10 + usize::from(self.wii) + self.late_keys.len()))?;
        map.serialize_entry("status", &self.status)?;
        map.serialize_entry("online", &self.online)?;
        map.serialize_entry("room", &self.room)?;
        map.serialize_entry("modsRoom", &self.mods_room)?;
        map.serialize_entry("queue", &self.queue)?;
        if self.wii {
            map.serialize_entry("wii", &true)?;
        }
        map.serialize_entry("ignored", &self.ignored)?;
        map.serialize_entry("conversations", &self.conversations)?;
        map.serialize_entry("invites", &self.invites)?;
        map.serialize_entry("friends", &self.friends)?;
        map.serialize_entry("requestPopups", &self.request_popups)?;
        for key in &self.late_keys {
            let (name, value) = match key {
                LateKey::Message => ("message", or_undefined(&self.message)),
                LateKey::You => ("you", or_undefined(&self.you)),
                LateKey::GlobalChat => ("globalChat", or_undefined(&self.global_chat)),
                LateKey::Feeds => ("feeds", or_undefined(&self.feeds)),
                LateKey::Notices => ("notices", or_undefined(&self.notices)),
            };
            map.serialize_entry(name, &value.map_err(serde::ser::Error::custom)?)?;
        }
        map.end()
    }
}

/// Who a launcher search found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchOpponent {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
}

/// A launcher search's match (docs/design/every-game.md §6): `pair` is its id (`search_pairs.id`;
/// absent from an older server), so a match told twice (the stream and `GET /v1/me/search`) is
/// acted on once.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SearchFound {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<serde_json::Number>,
    /// "unranked" | "ranked"
    pub mode: String,
    pub game: String,
    pub opponent: SearchOpponent,
}

/// Something the renderer may want to make a sound or a toast for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum SocialEvent {
    Message {
        uid: String,
    },
    Invite {
        invite: Invite,
    },
    InviteAnswer {
        player: SocialPlayer,
        kind: InviteKind,
        accept: bool,
    },
    Replaced,
    /// The account changed on the server (an admin rename): read it again.
    Account,
    /// A notification to every launcher just came (also in `notices`); `sound`: with the invite sound.
    Notice {
        sound: bool,
    },
    /// A Ranked set changed the player's rating (won, lost or abandoned): read it again.
    Rating,
    /// The account was banned: the stream is over, and the session too. `message` is the server's
    /// text, with the time left and the reason on lines of their own (none from an older server).
    Banned {
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// Someone asked the player to be friends (also in `requestPopups`).
    FriendRequest {
        player: Friend,
    },
    /// Someone accepted the player's friend request.
    FriendAccepted {
        player: Friend,
    },
    /// The player's search of several games from the launcher found someone (docs/design/every-game.md
    /// §6): `game` is the game both play (mm's id, `pplus` for Project+); the launcher sends its game
    /// to that mode's character select.
    SearchFound(SearchFound),
    /// The player's search of several games ended without a match (it waited too long, or its launcher was gone).
    SearchEnded,
    /// Something of a tournament changed for this player (docs/design/tournaments.md §16, §17): the
    /// server's notice as it came (`code`, `change`, ...) without its `type`. The page reads the
    /// tournament again or shows the chat line; nothing is kept here.
    Tournament {
        notice: serde_json::Map<String, Value>,
    },
    /// The account's links to start.gg and parry.gg, or the requests to it, changed
    /// (tournaments.md §21): the page reads the account's links again.
    Link {
        platform: String,
    },
    /// A feed's whole list (feeds.rs), as the server's feed carries it: for `rooms` what
    /// `GET /v1/rooms` answers (RoomList) with `liveGames` (the live games' count) and the
    /// friends-only rooms apart in `friendRooms` (roomListOf puts them first), for `live` what
    /// `GET /v1/live?builds=1` does (LiveList). The first send, or after setFeeds asked again for a
    /// feed that is on.
    #[serde(rename = "feed")]
    FeedFull {
        feed: Feed,
        full: serde_json::Map<String, Value>,
    },
    /// What changed in a feed's list since its last event (applyPatch), at most every
    /// FEED_EMIT_MS and only when something did.
    #[serde(rename = "feed")]
    FeedPatch {
        feed: Feed,
        patch: serde_json::Map<String, Value>,
    },
}

/// `{ ok: true } | { ok: false, message }`: `message` is the server's (`error.message`, whatever it is) or one of ours.
#[derive(Debug, Clone, PartialEq)]
pub enum SendResult {
    Ok,
    Refused(Value),
}

impl SendResult {
    pub fn refused(message: impl Into<Value>) -> Self {
        SendResult::Refused(message.into())
    }
}

impl Serialize for SendResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            SendResult::Ok => map.serialize_entry("ok", &true)?,
            SendResult::Refused(message) => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("message", message)?;
            }
        }
        map.end()
    }
}

/// A friend request sent: `sent` waits for them; `friends`: they had asked too, so they are
/// friends now (or already were).
#[derive(Debug, Clone, PartialEq)]
pub enum FriendRequestResult {
    Ok { status: &'static str, player: Friend },
    Refused(Value),
}

impl Serialize for FriendRequestResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            FriendRequestResult::Ok { status, player } => {
                map.serialize_entry("ok", &true)?;
                map.serialize_entry("status", status)?;
                map.serialize_entry("player", player)?;
            }
            FriendRequestResult::Refused(message) => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("message", message)?;
            }
        }
        map.end()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum InviteResult {
    Ok(InviteKind),
    Refused(Value),
}

impl Serialize for InviteResult {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            InviteResult::Ok(kind) => {
                map.serialize_entry("ok", &true)?;
                map.serialize_entry("kind", kind)?;
            }
            InviteResult::Refused(message) => {
                map.serialize_entry("ok", &false)?;
                map.serialize_entry("message", message)?;
            }
        }
        map.end()
    }
}
