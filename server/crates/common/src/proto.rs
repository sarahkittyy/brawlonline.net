//! The matchmaking wire protocol: JSON messages carried in reliable ENet
//! packets on channel 0, exactly as Slippi's client sends and reads them
//! (`Ishiiruka Source/Core/Core/Slippi/SlippiMatchmaking.cpp`, `create-ticket`
//! at `:426-436`, `get-ticket-resp` parsing at `:473-660`).
//!
//! The struct shapes follow openmelee (`src/matchmaking.rs:16-109`, GPL-2.0),
//! extended with every field the Slippi client reads (`chatMessages`, `rank`,
//! `isBot`, `items`, `error`, `latestVersion`) and the `search.game` block the
//! Brawlback client adds.
//!
//! Wire notes:
//! - `search.connectCode` is a JSON **array of byte values** (the game's
//!   Shift-JIS buffer), not a string. Unranked sends `[]`.
//! - Every field the client reads with `json.value(key, default)` is optional
//!   for the client, but we always send the full set so behaviour does not
//!   depend on client defaults.
//! - `players[].chatMessages` must have exactly 16 entries or the client
//!   substitutes its defaults.
//! - The client splits `ipAddress`/`ipAddressLan` on `:` so they must be
//!   IPv4 `a.b.c.d:port`.

use serde::{Deserialize, Serialize};

/// Slippi's production mm port (`SlippiMatchmaking.h:100`).
pub const MM_PORT: u16 = 43113;
/// The client sends and expects everything on channel 0.
pub const MM_CHANNEL: u8 = 0;
/// The client creates its host and connects with 3 channels.
pub const MM_CHANNEL_COUNT: usize = 3;
/// The in-game error area shows at most 120 characters.
pub const MAX_ERROR_LEN: usize = 120;

pub const CREATE_TICKET: &str = "create-ticket";
pub const CREATE_TICKET_RESP: &str = "create-ticket-resp";
pub const GET_TICKET_RESP: &str = "get-ticket-resp";

/// Online play modes (`SlippiMatchmaking.h:25-32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Ranked,
    Unranked,
    Direct,
    Teams,
    Party,
    /// The 2v2 queue (ours, 2026-11-02, `docs/design/2v2.md`): four players, two teams, every
    /// pair connected directly. A ticket names the player's 2v2 party (a room of kind `twos`) in
    /// `search.connectCode`, or nothing for a player outside one.
    Twos,
}

impl Mode {
    pub fn from_u8(v: u8) -> Option<Mode> {
        Some(match v {
            0 => Mode::Ranked,
            1 => Mode::Unranked,
            2 => Mode::Direct,
            3 => Mode::Teams,
            4 => Mode::Party,
            5 => Mode::Twos,
            _ => return None,
        })
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Mode::Ranked => 0,
            Mode::Unranked => 1,
            Mode::Direct => 2,
            Mode::Teams => 3,
            Mode::Party => 4,
            Mode::Twos => 5,
        }
    }

    /// The name used in match ids (`mode.<name>-...`). The client checks for
    /// the substring `mode.ranked` (`SlippiMatchmaking.cpp:651`).
    pub fn name(self) -> &'static str {
        match self {
            Mode::Ranked => "ranked",
            Mode::Unranked => "unranked",
            Mode::Direct => "direct",
            Mode::Teams => "teams",
            Mode::Party => "party",
            Mode::Twos => "twos",
        }
    }
}

/// `create-ticket`, client → server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTicket {
    #[serde(rename = "type")]
    pub kind: String,
    pub user: TicketUser,
    pub search: Search,
    #[serde(default)]
    pub app_version: String,
    /// The platform the build is published for (`win`, `mac`, `linux`): its update feed names
    /// the version it must have. Empty from builds older than the field.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub platform: String,
    /// The engine that runs the game (`dolphin`, `emissary`; [`crate::client_engine`]) and its own
    /// version. Empty from builds older than the field (our Dolphin).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine_version: String,
    /// Which builds it can play ([`crate::client_engine::NETCODE`]); None from builds older than
    /// the field ([`crate::client_engine::NETCODE_BEFORE_FIELD`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netcode: Option<u32>,
    /// The build of the game the ticket's game runs (`<folder>:<hash>`, the core's
    /// `Online/GameBuild.h`; `docs/design/pplus-mods.md` §2): mm pairs only tickets of one build.
    /// Empty from builds older than the field: P+.
    #[serde(
        default,
        skip_serializing_if = "String::is_empty",
        deserialize_with = "crate::rooms::string_or_empty"
    )]
    pub game: String,
    #[serde(default)]
    pub ip_address_lan: String,
    /// The token of the game's IPv6 probes (`common::probe6`): mm tells the match's players the
    /// IPv6 address they came from. None from games without IPv6 and builds before it.
    #[serde(default, rename = "ipv6Token", skip_serializing_if = "Option::is_none")]
    pub ipv6_token: Option<String>,
    /// The player's own forwarded port ("Manual Port Forward"), once the game's port check
    /// ([`crate::port_check`]) got through to it: the others are told this port instead of the one
    /// mm saw, which a router that gives every destination its own port made up for mm alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_port: Option<u16>,
}

/// `create-ticket.user`. Brawlback's client sends only `uid` and `playKey`;
/// Slippi's also sends `connectCode` and `displayName`. The server never trusts
/// the last two; it reads them from the account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketUser {
    pub uid: String,
    pub play_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub mode: u8,
    /// Shift-JIS bytes of the code typed in-game (Direct/Teams), else empty.
    #[serde(default)]
    pub connect_code: Vec<u8>,
    /// Brawlback's game block `{id, ex_id, revision, type, name}`; accepted and
    /// logged, not enforced yet (the build-hash allow-list is a later phase).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<serde_json::Value>,
    /// 2v2 (mode 5): the search starts again by itself after its four-player group broke up (a
    /// player left or did not ready up in time): it goes before the queue's other tickets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requeue: bool,
    /// 2v2: the players (uids) this game's last match could not connect to. mm keeps them out of
    /// the player's next groups for a while, and tells that match's other players it is off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avoid: Vec<String>,
    /// 2v2, with `avoid`: the match whose connect failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Unranked and Ranked (ours, `docs/design/game-switch.md` §4.2): the other builds of the game
    /// this search plays too, by their keys (as [`CreateTicket::game`]); the ticket's own `game` is
    /// the one it runs, its training game. A pair found in another of them ends the ticket with
    /// [`GetTicketResp::play_in`]. Empty: that game alone (every client before the field).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub games: Vec<String>,
}

/// `create-ticket-resp`, server → client. An `error` is shown in-game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTicketResp {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl CreateTicketResp {
    pub fn ok() -> Self {
        CreateTicketResp { kind: CREATE_TICKET_RESP.into(), error: None }
    }
    pub fn error(msg: impl Into<String>) -> Self {
        CreateTicketResp { kind: CREATE_TICKET_RESP.into(), error: Some(clamp_error(msg.into())) }
    }
}

/// `get-ticket-resp`, server → client: either a match or an error.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTicketResp {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_host: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub players: Option<Vec<Player>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<u16>>,
    /// Ranked: the starter stages struck for game 1 (ours; Slippi's client has them built in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starters: Option<Vec<u16>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<u32>,
    /// The match's rules (ours; `crate::rules`). A client without them plays P+'s competitive set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<crate::rules::MatchRules>,
    /// A room's set: the session plays it game by game (`SetTicket`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<SetTicket>,
    /// A room whose loser picks from the stage list (`StageChoice::LoserPicksList`): a stage pick
    /// must be one of `stages`. Absent: any stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick_from_stages: Option<bool>,
    /// P+'s alternate stages: a stage pick (a loser's, a set's counterpick) plays the layout the
    /// picker's held L, R or Z selects (Direct, Teams, a room whose ruleset has them on). Absent:
    /// every pick plays the stage's normal layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate_stages: Option<bool>,
    /// Every player picks the stage of every game, game 1 too, all on the stage select at once,
    /// and the first pick the session's host sees is played (Direct's default since
    /// 2026-10-29; rooms do it with their ruleset's `anyone-picks` and the pickers instead). Absent: Slippi's (Direct: game 1 random, then
    /// the loser picks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anyone_picks: Option<bool>,
    /// With the rules' `icsFdClause`: Meta Knight against Ice Climbers strikes, bans and picks as
    /// usual, Final Destination among the stages (`MatchRules::mk_ics_strikes`: every player's build
    /// knows it). Absent: Final Destination is out there too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mk_ics_strikes: Option<bool>,
    /// Ranked: the winner's bans before the loser picks (`ModeRules::bans`; Brawl Minus: 3), when every player's
    /// build knows it. Absent: two.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bans: Option<u8>,
    /// Lucario's 999% taunt is off in this match (mm's games table, `noMaxAura`: Brawl Minus), when every player's
    /// build knows it. Absent: it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_max_aura: Option<bool>,
    /// 2v2 (ours, 2026-11-02): the team splits the session may play, each a team (0 red, 1 blue)
    /// per in-game port (index 0 = P1), the most even first by the players' 2v2 ratings. Game 1
    /// plays the first; every later game the most even one that is not the last game's (the
    /// teams shuffle). A pair that queued together is on one team in every split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub splits: Option<Vec<Vec<u8>>>,
    /// A search of several games (`Search::games`) found its opponent in another game than the
    /// one it runs (ours, `docs/design/game-switch.md` §4.2): the ticket ends, and the two are held
    /// for each other in that game for a while; the game switches to it and searches there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_in: Option<PlayIn>,
}

/// [`GetTicketResp::play_in`]: where the found pair plays.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayIn {
    /// The game's key, as the ticket named it in `search.games`.
    pub game: String,
    /// What players read ("Cobalt X 1.34").
    pub name: String,
    /// The opponent, for the character select's line.
    pub opponent_name: String,
    pub opponent_code: String,
}

/// A room's set as its session starts it (ours; Dolphin's `Online/SetFormat.h` `Format` and
/// `SetState`): the format and the score so far. Sides are the set's two players, side 0 the lower
/// slot; `sides` gives each side's in-game port (0-3).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTicket {
    /// 3, 5, 7; 0 with `strikeEveryGame` (no set, every game struck).
    pub best_of: u8,
    pub strike_every_game: bool,
    pub starters: Vec<u16>,
    /// The stages of games 2+: the starters and the counterpicks.
    pub counterpicks: Vec<u16>,
    pub strikes: Vec<u8>,
    pub bans: u8,
    pub dsr: bool,
    /// Bit (game - 1) % 32: the side that strikes first in that game.
    pub first_striker_bits: u32,
    pub sides: [u8; 2],
    /// Each side's ports (0-3), lowest first: one player in 1v1, a team in 2v2.
    #[serde(default)]
    pub members: Vec<Vec<u8>>,
    /// The set's game the session starts with (1 for a new set).
    pub game: u32,
    pub wins: [u8; 2],
    /// The last game's winning side; 0xFE a draw, 0xFF none yet.
    pub last_winner: u8,
    /// Each side's stage of its last win (0xFFFF none).
    pub last_win_stage: [u16; 2],
    /// The game's stage actions so far, per side (`room-step`): a session that starts again in the
    /// middle of a game's strikes goes on from them. Empty for a game not set up yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<Vec<u8>>,
}

impl GetTicketResp {
    pub fn error(msg: impl Into<String>, latest_version: Option<String>) -> Self {
        GetTicketResp {
            kind: GET_TICKET_RESP.into(),
            error: Some(clamp_error(msg.into())),
            latest_version,
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// Controller port, 1-4.
    pub port: u8,
    pub is_local_player: bool,
    /// External `ip:port` as the mm server saw it (the hole-punched mapping).
    pub ip_address: String,
    /// The `ipAddressLan` the client reported (may be empty).
    pub ip_address_lan: String,
    /// `[ip]:port`: where the player's IPv6 probe came from (`common::probe6`), if it sent one.
    /// The game tries it beside `ipAddress` and uses IPv4 whenever IPv4 connects.
    #[serde(default, rename = "ipAddress6", skip_serializing_if = "Option::is_none")]
    pub ip_address6: Option<String>,
    pub chat_messages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<Rank>,
    #[serde(default)]
    pub is_bot: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rank {
    pub rating: f32,
    pub update_count: u32,
    pub global_placement: u16,
    pub regional_placement: u16,
    /// Ours: the held rank, [`crate::ranked::Rank::index`] (0 Bronze 3 .. 18 Legendary); absent
    /// while placing. The game shows its badge on Ranked's stage select (card 2177).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u8>,
}

/// Truncates an error string to what the game can show (120 characters).
pub fn clamp_error(mut msg: String) -> String {
    if msg.chars().count() > MAX_ERROR_LEN {
        msg = msg.chars().take(MAX_ERROR_LEN).collect();
    }
    msg
}

/// What a client message turned out to be.
#[derive(Debug)]
pub enum ClientMessage {
    CreateTicket(Box<CreateTicket>),
    /// `hello`: opens an online connection (rooms, the online count).
    Hello(Box<crate::rooms::Hello>),
    /// A `room-*` request, or why it could not be read.
    Room(Result<crate::rooms::RoomRequest, String>),
    /// A `chat-*` request (`docs/chat-protocol.md`), or why it could not be read: the `op` to
    /// answer in `chat-error` (the message type, `invalid` for an unknown `chat-*` type) and the
    /// reason.
    Chat(Result<crate::chat::ChatRequest, (&'static str, String)>),
    /// A `mods-*` request (Brawl Mods rooms, `crate::mods`), or why it could not be read.
    Mods(Result<crate::mods::ModsRequest, String>),
    /// `mods-endpoint`: a member's session probing from its P2P socket (no `hello`).
    ModsEndpoint(crate::mods::EndpointProbe),
    /// A `spectate-*` message (`docs/spectate-protocol.md` §1), or why it could not be read: the
    /// `op` to answer in `spectate-error` and the reason.
    Spectate(Result<crate::spectate::SpectateRequest, (&'static str, String)>),
    /// `speed-check`: the waiting room's frame rate (`crate::speed`), or why it could not be read.
    SpeedCheck(Result<crate::speed::SpeedCheck, String>),
    /// `game-alive`: the game's emulation is running ([`GAME_ALIVE`]). `ranked`: it plays a Ranked
    /// set and sends them every [`GAME_ALIVE_RANKED_EVERY`].
    GameAlive {
        ranked: bool,
    },
    /// `wii-signin`: a real Wii with no account wants a code to show (`crate::wii_signin`; no `hello`).
    WiiSignin(crate::wii_signin::WiiSignin),
    /// `account-call`: a real Wii's call to accounts (`crate::account_call`), or why it could not be read.
    AccountCall(Result<crate::account_call::AccountCall, String>),
    /// Valid JSON object with a `type` we do not handle.
    Unknown(String),
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("packet is not UTF-8")]
    NotUtf8,
    #[error("packet is not valid JSON: {0}")]
    Json(String),
    #[error("message has no string `type`")]
    NoType,
    #[error("malformed {0}: {1}")]
    Malformed(&'static str, String),
}

/// `game-alive`, client → server on an online connection, no other fields: the game's emulation
/// ran in the last [`GAME_ALIVE_EVERY`], sent that often while it does (bug report #105,
/// 2026-10-22). The game ticks it from its CPU thread at every emulated field, every game frame
/// and every round of a wait on its peer, so a game waiting on a slow or silent peer still sends
/// it; one whose emulation froze (or was paused) does not, while its online connection, served by
/// another thread, stays up. A `hello` with `gameAlive` says the game sends it.
pub const GAME_ALIVE: &str = "game-alive";

/// How often a running game sends [`GAME_ALIVE`].
pub const GAME_ALIVE_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// How often a game in a Ranked set sends [`GAME_ALIVE`], with `"ranked": true` (2026-10-29): mm
/// times them, and one that comes late is a silence on that player's own connection
/// (`ranked_net_events`), which tells whose end a broken link or an aborted game was on. An older
/// mm ignores the field.
pub const GAME_ALIVE_RANKED_EVERY: std::time::Duration = std::time::Duration::from_millis(500);

/// Parses one client packet. Never panics on any input.
pub fn parse_client_message(data: &[u8]) -> Result<ClientMessage, ParseError> {
    let text = std::str::from_utf8(data).map_err(|_| ParseError::NotUtf8)?;
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| ParseError::Json(e.to_string()))?;
    let kind = value.get("type").and_then(|t| t.as_str()).ok_or(ParseError::NoType)?.to_string();
    match kind.as_str() {
        CREATE_TICKET => serde_json::from_value::<CreateTicket>(value)
            .map(|t| ClientMessage::CreateTicket(Box::new(t)))
            .map_err(|e| ParseError::Malformed(CREATE_TICKET, e.to_string())),
        crate::rooms::HELLO => serde_json::from_value::<crate::rooms::Hello>(value)
            .map(|h| ClientMessage::Hello(Box::new(h)))
            .map_err(|e| ParseError::Malformed(crate::rooms::HELLO, e.to_string())),
        k if k.starts_with("room-") => Ok(ClientMessage::Room(crate::rooms::RoomRequest::parse(k, &value))),
        crate::mods::MODS_ENDPOINT => serde_json::from_value::<crate::mods::EndpointProbe>(value)
            .map(ClientMessage::ModsEndpoint)
            .map_err(|e| ParseError::Malformed(crate::mods::MODS_ENDPOINT, e.to_string())),
        k if k.starts_with("mods-") => Ok(ClientMessage::Mods(crate::mods::ModsRequest::parse(k, &value))),
        k if k.starts_with("chat-") => {
            Ok(ClientMessage::Chat(crate::chat::ChatRequest::parse(k, &value).map_err(|e| (crate::chat::op_of(k), e))))
        }
        k if k.starts_with("spectate-") => {
            Ok(ClientMessage::Spectate(crate::spectate::SpectateRequest::parse(k, &value)))
        }
        crate::speed::SPEED_CHECK => Ok(ClientMessage::SpeedCheck(crate::speed::SpeedCheck::parse(&value))),
        GAME_ALIVE => {
            Ok(ClientMessage::GameAlive { ranked: value.get("ranked").and_then(|r| r.as_bool()).unwrap_or(false) })
        }
        crate::wii_signin::WII_SIGNIN => serde_json::from_value::<crate::wii_signin::WiiSignin>(value)
            .map(ClientMessage::WiiSignin)
            .map_err(|e| ParseError::Malformed(crate::wii_signin::WII_SIGNIN, e.to_string())),
        crate::account_call::ACCOUNT_CALL => {
            Ok(ClientMessage::AccountCall(crate::account_call::AccountCall::parse(&value)))
        }
        _ => Ok(ClientMessage::Unknown(kind)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// openmelee's direct-mode fixture, which is what Slippi 2.5.1 sent.
    const SLIPPI_DIRECT: &str = r#"
        {
            "type": "create-ticket",
            "appVersion": "2.5.1",
            "ipAddressLan": "127.0.0.2:50285",
            "search": {
                "connectCode": [130, 115, 130, 100, 130, 114, 130, 115, 129, 148, 130, 79, 130, 79, 130, 81],
                "mode": 2
            },
            "user": {
                "connectCode": "TEST#001",
                "displayName": "test",
                "playKey": "1",
                "uid": "1"
            }
        }"#;

    /// Brawlback Gen 1's ticket (`Matchmaking.cpp:493-511`): no connectCode or
    /// displayName in `user`, plus `search.game`.
    const BRAWLBACK_DIRECT: &str = r#"
        {
            "type": "create-ticket",
            "appVersion": "0.0.1",
            "ipAddressLan": "192.168.1.20:45123",
            "search": {
                "mode": 2,
                "connectCode": [65, 66, 35, 49],
                "game": {"id": "RSBE01", "ex_id": "RSBE01", "revision": 1, "type": 1, "name": "Super Smash Bros. Brawl"}
            },
            "user": {"uid": "u", "playKey": "k"}
        }"#;

    #[test]
    fn parses_slippi_ticket() {
        let ClientMessage::CreateTicket(t) = parse_client_message(SLIPPI_DIRECT.as_bytes()).unwrap() else {
            panic!("expected create-ticket");
        };
        assert_eq!(t.app_version, "2.5.1");
        assert_eq!(t.ip_address_lan, "127.0.0.2:50285");
        assert_eq!(Mode::from_u8(t.search.mode), Some(Mode::Direct));
        assert_eq!(crate::codes::decode_search_code(&t.search.connect_code).unwrap().to_string(), "TEST#2");
        assert_eq!(t.user.connect_code.as_deref(), Some("TEST#001"));
    }

    #[test]
    fn parses_brawlback_ticket() {
        let ClientMessage::CreateTicket(t) = parse_client_message(BRAWLBACK_DIRECT.as_bytes()).unwrap() else {
            panic!("expected create-ticket");
        };
        assert_eq!(t.user.connect_code, None);
        assert_eq!(t.search.game.as_ref().unwrap()["id"], "RSBE01");
        assert_eq!(crate::codes::decode_search_code(&t.search.connect_code).unwrap().to_string(), "AB#1");
    }

    #[test]
    fn unranked_ticket_with_empty_code() {
        let msg = r#"{"type":"create-ticket","user":{"uid":"1","playKey":"2"},"search":{"mode":1,"connectCode":[]},"appVersion":"3.4.0","ipAddressLan":""}"#;
        let ClientMessage::CreateTicket(t) = parse_client_message(msg.as_bytes()).unwrap() else { panic!() };
        assert!(t.search.connect_code.is_empty());
    }

    #[test]
    fn malformed_inputs_are_errors_not_panics() {
        let cases: Vec<&[u8]> = vec![
            b"",
            b"\xff\xfe",
            b"not json",
            b"[]",
            b"{}",
            b"{\"type\":5}",
            b"{\"type\":\"create-ticket\"}",
            b"{\"type\":\"create-ticket\",\"user\":{},\"search\":{\"mode\":2}}",
            b"{\"type\":\"create-ticket\",\"user\":{\"uid\":\"a\",\"playKey\":\"b\"},\"search\":{\"mode\":2,\"connectCode\":[256]}}",
            b"{\"type\":\"create-ticket\",\"user\":{\"uid\":\"a\",\"playKey\":\"b\"},\"search\":{\"mode\":-1}}",
            b"{\"type\":\"create-ticket\",\"user\":{\"uid\":\"a\",\"playKey\":\"b\"},\"search\":\"x\"}",
        ];
        for c in cases {
            assert!(parse_client_message(c).is_err(), "{:?}", String::from_utf8_lossy(c));
        }
        assert!(matches!(parse_client_message(br#"{"type":"get-ticket"}"#), Ok(ClientMessage::Unknown(_))));
    }

    #[test]
    fn chat_requests_are_routed() {
        let ok = br#"{"type":"chat-leave","group":"room-KFQB-1"}"#;
        assert!(matches!(parse_client_message(ok), Ok(ClientMessage::Chat(Ok(_)))));
        let bad = br#"{"type":"chat-leave","group":"no spaces"}"#;
        assert!(matches!(parse_client_message(bad), Ok(ClientMessage::Chat(Err(("chat-leave", _))))));
        let unknown = br#"{"type":"chat-bogus"}"#;
        assert!(matches!(parse_client_message(unknown), Ok(ClientMessage::Chat(Err(("invalid", _))))));
    }

    #[test]
    fn get_ticket_resp_wire_format() {
        let resp = GetTicketResp {
            kind: GET_TICKET_RESP.into(),
            match_id: Some("mode.direct-x".into()),
            is_host: Some(true),
            players: Some(vec![Player {
                uid: "u1".into(),
                display_name: "one".into(),
                connect_code: "ONE#1".into(),
                port: 1,
                is_local_player: true,
                ip_address: "1.2.3.4:41000".into(),
                ip_address_lan: "192.168.0.2:41000".into(),
                ip_address6: None,
                chat_messages: crate::DEFAULT_CHAT_MESSAGES.iter().map(|s| s.to_string()).collect(),
                rank: None,
                is_bot: false,
            }]),
            stages: Some(vec![]),
            items: Some(0),
            ..Default::default()
        };
        let v: serde_json::Value = serde_json::to_value(&resp).unwrap();
        assert_eq!(v["type"], "get-ticket-resp");
        assert_eq!(v["matchId"], "mode.direct-x");
        assert_eq!(v["isHost"], true);
        assert!(v.get("error").is_none());
        let p = &v["players"][0];
        for key in [
            "uid",
            "displayName",
            "connectCode",
            "port",
            "isLocalPlayer",
            "ipAddress",
            "ipAddressLan",
            "chatMessages",
            "isBot",
        ] {
            assert!(p.get(key).is_some(), "missing {key}");
        }
        assert_eq!(p["chatMessages"].as_array().unwrap().len(), 16);
        assert_eq!(v["items"], 0);

        let err = serde_json::to_value(GetTicketResp::error("x".repeat(500), None)).unwrap();
        assert_eq!(err["error"].as_str().unwrap().len(), MAX_ERROR_LEN);
        assert!(err.get("players").is_none());
    }
}
