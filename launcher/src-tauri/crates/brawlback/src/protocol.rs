//! What Brawlback's server and its Dolphin expect, as Brawlback's own client (v1.0.0,
//! github.com/Brawlback-Team/brawlback-client) says it: the matchmaking messages (src/types.ts,
//! src/api.ts), the game hash and the launch ticket (src-tauri/src/lib.rs,
//! protocol/managed-launch-v1.schema.json). Pure functions only: brawlback.test.ts holds a ticket
//! Brawlback's client wrote, and these must reproduce it.
//!
//! The port of `protocol.ts`. A message is what `JSON.parse` made of it (`JsValue`): a `match_found` or
//! `match_probe` is handed on as the server's own object, every field kept, as the original casts it.

use ppo_settings::js_json;
use ppo_settings::js_value::{JsObject, JsValue};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::jsv::{self, as_string, get, is_int, is_record, is_text, js_string, js_string_or_empty, n, object, s};

/// Brawlback's matchmaking key for Project+ (its GameConfigs/project-plus/game.json `key`).
pub const BRAWLBACK_PPLUS_GAME: &str = "project-plus";
/// Dolphin's ID for a launcher DOL: `ID-` + the file's name without its extension.
pub const BRAWLBACK_PPLUS_GAME_ID: &str = "ID-Project+ Netplay Launcher";
pub const BRAWLBACK_PPLUS_LAUNCHER: &str = "Project+ Netplay Launcher.dol";

/// An SD card image by its size and SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardImage {
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Project+ v3.2.1's sd.raw, byte for byte (Brawlback's src-tauri/resources/project-plus-sd.json).
pub const BRAWLBACK_PPLUS_CARD: CardImage =
    CardImage { bytes: 2_097_152_000, sha256: "c0bb317ac40e50ab5fb30b0af42cfa292226088c7c8c016b330417dcf5c7043a" };

/// game.json `frame_boundary` names, by the number the server and the ticket carry.
pub const FRAME_BOUNDARIES: [&str; 6] =
    ["brawl_hook", "vi_begin_field", "vi_end_field", "vi_new_field", "vi_pre_new_field", "vi_pre_si_poll"];

/// A roster entry, as `parseMatchFound` checked it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RosterPlayer {
    pub player_id: String,
    pub display_name: String,
    pub seat: i64,
    pub controller_type: String,
    pub controller_tag: String,
    pub controller_profile: String,
}

impl RosterPlayer {
    fn to_js(&self) -> JsValue {
        object([
            ("player_id", s(&self.player_id)),
            ("display_name", s(&self.display_name)),
            ("seat", n(self.seat as f64)),
            ("controller_type", s(&self.controller_type)),
            ("controller_tag", s(&self.controller_tag)),
            ("controller_profile", s(&self.controller_profile)),
        ])
    }
}

fn text_of(o: &JsObject, key: &str) -> String {
    o.get(key).and_then(as_string).unwrap_or_default().to_string()
}

fn int_of(o: &JsObject, key: &str) -> i64 {
    match o.get(key) {
        Some(JsValue::Number(v)) => *v as i64,
        _ => 0,
    }
}

/// The server's `match_found`, as it sent it (checked by `parse_server_event`): both players get one, each with
/// its own seat and token.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchFound(pub JsObject);

impl MatchFound {
    pub fn match_id(&self) -> String {
        text_of(&self.0, "match_id")
    }
    pub fn player_id(&self) -> String {
        text_of(&self.0, "player_id")
    }
    pub fn seat(&self) -> i64 {
        int_of(&self.0, "seat")
    }
    pub fn players(&self) -> Vec<RosterPlayer> {
        match self.0.get("players") {
            Some(JsValue::Array(items)) => items
                .iter()
                .filter_map(|p| p.as_object())
                .map(|p| RosterPlayer {
                    player_id: text_of(p, "player_id"),
                    display_name: text_of(p, "display_name"),
                    seat: int_of(p, "seat"),
                    controller_type: text_of(p, "controller_type"),
                    controller_tag: text_of(p, "controller_tag"),
                    controller_profile: text_of(p, "controller_profile"),
                })
                .collect(),
            _ => Vec::new(),
        }
    }
    pub fn rendezvous_addr(&self) -> String {
        text_of(&self.0, "rendezvous_addr")
    }
    pub fn rendezvous_token(&self) -> String {
        text_of(&self.0, "rendezvous_token")
    }
    pub fn expires_at(&self) -> String {
        text_of(&self.0, "expires_at")
    }
    pub fn test_solo(&self) -> bool {
        matches!(self.0.get("test_solo"), Some(JsValue::Bool(true)))
    }
    pub fn game(&self) -> String {
        text_of(&self.0, "game")
    }
    /// The server's value as it sent it: the check is `String(value)`, so `["safe"]` passes and is carried on.
    pub fn input_delay_mode(&self) -> JsValue {
        self.0.get("input_delay_mode").cloned().unwrap_or(JsValue::Undefined)
    }
    pub fn rollback_window_override(&self) -> Option<i64> {
        match self.0.get("rollback_window_override") {
            None | Some(JsValue::Undefined) => None,
            Some(JsValue::Number(v)) => Some(*v as i64),
            Some(_) => None,
        }
    }
    pub fn frame_boundary(&self) -> i64 {
        int_of(&self.0, "frame_boundary")
    }
    /// The object as the page or a log would see it.
    pub fn to_json(&self) -> Value {
        JsValue::Object(self.0.clone()).to_plain()
    }
}

/// The server's `match_probe`, as it sent it: ping the candidate before the match is made.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchProbe(pub JsObject);

impl MatchProbe {
    pub fn field(&self, key: &str) -> String {
        text_of(&self.0, key)
    }
    pub fn candidate_id(&self) -> String {
        self.field("candidate_id")
    }
    pub fn ping_probe_id(&self) -> String {
        self.field("ping_probe_id")
    }
    pub fn ping_probe_token(&self) -> String {
        self.field("ping_probe_token")
    }
    pub fn ping_probe_secret(&self) -> String {
        self.field("ping_probe_secret")
    }
    pub fn ping_rendezvous_addr(&self) -> String {
        self.field("ping_rendezvous_addr")
    }
    pub fn ping_player_id(&self) -> String {
        self.field("ping_player_id")
    }
    pub fn expires_at(&self) -> String {
        self.field("expires_at")
    }
    pub fn to_json(&self) -> Value {
        JsValue::Object(self.0.clone()).to_plain()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrawlbackUser {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avatar_url: Option<String>,
}

/// A room as Brawlback's server lists it (`game_lobby_list`, `game_lobby_snapshot`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LobbySummary {
    pub id: String,
    pub name: String,
    pub game: String,
    pub game_name: String,
    pub players: f64,
    pub max_players: f64,
    pub locked: bool,
}

/// The server events the launcher acts on; every other type is ignored (chat, lobbies, challenges).
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    Hello { user: BrawlbackUser, online_count: f64 },
    PresenceSummary { online_count: f64 },
    Queue { state: &'static str },
    MatchProbe(MatchProbe),
    MatchFound(MatchFound),
    MatchCancelled { match_id: String, reason: String },
    ModerationNotice { command: &'static str, reason: String, expires_at: Option<String> },
    GameLobbyList { lobbies: Vec<LobbySummary> },
    GameLobbySnapshot { lobby: LobbySummary, host_id: String, members: Vec<BrawlbackUser> },
    GameLobbyLeft,
    GameLobbyClosed { lobby_id: String, reason: String },
    Error { error: String },
    Other { name: String },
}

/// A number as JSON.stringify writes it, in a serde_json value.
pub fn num(v: f64) -> Value {
    JsValue::Number(v).to_plain()
}

/// `JSON.stringify(message)` of a message to the server (`ws.send(JSON.stringify(message))`): what
/// [`num`] kept tagged (NaN, the infinities, -0) is written `null` and `0`, and every number with
/// JavaScript's digits (serde_json's own text of the value would write the tags as objects, and a
/// double such as 0.000005 as `5e-6`).
pub fn wire_text(message: &Value) -> String {
    js_json::stringify(&JsValue::from_wire(message)).unwrap_or_default()
}

fn lobby_json(l: &LobbySummary) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), l.id.clone().into());
    m.insert("name".into(), l.name.clone().into());
    m.insert("game".into(), l.game.clone().into());
    m.insert("gameName".into(), l.game_name.clone().into());
    m.insert("players".into(), num(l.players));
    m.insert("maxPlayers".into(), num(l.max_players));
    m.insert("locked".into(), l.locked.into());
    Value::Object(m)
}

impl ServerEvent {
    /// The event as the original's object (key order, fields left out).
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        let mut put = |k: &str, v: Value| {
            m.insert(k.into(), v);
        };
        match self {
            ServerEvent::MatchFound(f) => return f.to_json(),
            ServerEvent::MatchProbe(p) => return p.to_json(),
            ServerEvent::Hello { user, online_count } => {
                put("type", "hello".into());
                put("user", serde_json::to_value(user).unwrap());
                put("online_count", num(*online_count));
            }
            ServerEvent::PresenceSummary { online_count } => {
                put("type", "presence_summary".into());
                put("online_count", num(*online_count));
            }
            ServerEvent::Queue { state } => {
                put("type", "queue".into());
                put("state", (*state).into());
            }
            ServerEvent::MatchCancelled { match_id, reason } => {
                put("type", "match_cancelled".into());
                put("match_id", match_id.clone().into());
                put("reason", reason.clone().into());
            }
            ServerEvent::ModerationNotice { command, reason, expires_at } => {
                put("type", "moderation_notice".into());
                put("command", (*command).into());
                put("reason", reason.clone().into());
                if let Some(e) = expires_at {
                    put("expires_at", e.clone().into());
                }
            }
            ServerEvent::GameLobbyList { lobbies } => {
                put("type", "game_lobby_list".into());
                put("lobbies", Value::Array(lobbies.iter().map(lobby_json).collect()));
            }
            ServerEvent::GameLobbySnapshot { lobby, host_id, members } => {
                put("type", "game_lobby_snapshot".into());
                put("lobby", lobby_json(lobby));
                put("hostId", host_id.clone().into());
                put("members", serde_json::to_value(members).unwrap());
            }
            ServerEvent::GameLobbyLeft => put("type", "game_lobby_left".into()),
            ServerEvent::GameLobbyClosed { lobby_id, reason } => {
                put("type", "game_lobby_closed".into());
                put("lobbyId", lobby_id.clone().into());
                put("reason", reason.clone().into());
            }
            ServerEvent::Error { error } => {
                put("type", "error".into());
                put("error", error.clone().into());
            }
            ServerEvent::Other { name } => {
                put("type", "other".into());
                put("name", name.clone().into());
            }
        }
        Value::Object(m)
    }
}

/// The checks Brawlback's client makes on a `match_found` (api.ts parseMatchFound), plus its roster's.
fn parse_match_found(value: &JsValue) -> Result<MatchFound, String> {
    let mut invalid: Vec<String> = Vec::new();
    let field = |k: &str| get(value, k);
    if !field("contract_version").strict_equals(&n(1.0)) {
        invalid.push("contract_version".into());
    }
    for f in ["match_id", "player_id", "rendezvous_addr", "rendezvous_token", "expires_at", "game"] {
        if is_text(field(f)).is_none() {
            invalid.push(f.into());
        }
    }
    if is_int(field("seat"), 1.0, 4.0).is_none() {
        invalid.push("seat".into());
    }
    if !matches!(field("test_solo"), JsValue::Bool(_)) {
        invalid.push("test_solo".into());
    }
    if !["safe", "normal", "aggressive"].contains(&js_string(field("input_delay_mode")).as_str()) {
        invalid.push("input_delay_mode".into());
    }
    if !field("rollback_window_override").is_undefined() && is_int(field("rollback_window_override"), 1.0, 10.0).is_none() {
        invalid.push("rollback_window_override".into());
    }
    if is_int(field("frame_boundary"), 0.0, 5.0).is_none() {
        invalid.push("frame_boundary".into());
    }
    match field("players") {
        JsValue::Array(players) if !players.is_empty() && players.len() <= 4 => {
            let mut seats: Vec<f64> = Vec::new();
            let mut ids: Vec<String> = Vec::new();
            for (index, player) in players.iter().enumerate() {
                let ok = is_record(player)
                    && is_text(get(player, "player_id")).is_some()
                    && is_text(get(player, "display_name")).is_some()
                    && is_int(get(player, "seat"), 1.0, 4.0).is_some()
                    && (get(player, "controller_type").strict_equals(&s("gamecube"))
                        || get(player, "controller_type").strict_equals(&s("wiimote")))
                    && as_string(get(player, "controller_tag")).is_some()
                    && as_string(get(player, "controller_profile")).is_some();
                if !ok {
                    invalid.push(format!("players[{index}]"));
                    continue;
                }
                let seat = is_int(get(player, "seat"), 1.0, 4.0).unwrap();
                if !seats.contains(&seat) {
                    seats.push(seat);
                }
                let id = is_text(get(player, "player_id")).unwrap().to_string();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            if seats.len() != players.len()
                || ids.len() != players.len()
                || (0..players.len()).any(|index| !seats.contains(&((index + 1) as f64)))
            {
                invalid.push("players.seats".into());
            }
            if !players.iter().any(|player| {
                is_record(player)
                    && get(player, "player_id").strict_equals(field("player_id"))
                    && get(player, "seat").strict_equals(field("seat"))
            }) {
                invalid.push("player_id/seat".into());
            }
            if !field("test_solo").strict_equals(&JsValue::Bool(players.len() == 1)) {
                invalid.push("test_solo/players".into());
            }
        }
        _ => invalid.push("players".into()),
    }
    if !invalid.is_empty() {
        let mut unique: Vec<String> = Vec::new();
        for i in invalid {
            if !unique.contains(&i) {
                unique.push(i);
            }
        }
        return Err(format!("Brawlback's server sent an invalid match_found: {}", unique.join(", ")));
    }
    Ok(MatchFound(value.as_object().cloned().unwrap_or_default()))
}

fn parse_match_probe(value: &JsValue) -> Result<MatchProbe, String> {
    let fields = [
        "candidate_id",
        "ping_probe_id",
        "ping_probe_token",
        "ping_probe_secret",
        "ping_rendezvous_addr",
        "ping_player_id",
        "expires_at",
    ];
    let invalid: Vec<&str> = fields
        .into_iter()
        .filter(|f| match is_text(get(value, f)) {
            None => true,
            Some(t) => ppo_common::js::length(t) > 512,
        })
        .collect();
    if !invalid.is_empty() {
        return Err(format!("Brawlback's server sent an invalid match_probe: {}", invalid.join(", ")));
    }
    Ok(MatchProbe(value.as_object().cloned().unwrap_or_default()))
}

fn parse_user(value: &JsValue) -> Result<BrawlbackUser, String> {
    let (Some(id), Some(username)) = (
        if is_record(value) { is_text(get(value, "id")) } else { None },
        if is_record(value) { as_string(get(value, "username")) } else { None },
    ) else {
        return Err("Brawlback's server sent an invalid user".into());
    };
    Ok(BrawlbackUser {
        id: id.into(),
        username: username.into(),
        display_name: is_text(get(value, "display_name")).unwrap_or(username).into(),
        avatar_url: is_text(get(value, "avatar_url")).map(String::from),
    })
}

/// One WebSocket message from Brawlback's server. An error for a malformed one of a type we act on.
pub fn parse_server_event(value: &JsValue) -> Result<ServerEvent, String> {
    let kind = match (is_record(value), get(value, "type")) {
        (true, JsValue::String(t)) => t.clone(),
        _ => return Err("Brawlback's server sent an invalid message".into()),
    };
    let count = is_int(get(value, "online_count"), 0.0, 10_000_000.0).unwrap_or(0.0);
    Ok(match kind.as_str() {
        "match_found" => ServerEvent::MatchFound(parse_match_found(value)?),
        "match_probe" => ServerEvent::MatchProbe(parse_match_probe(value)?),
        "hello" => ServerEvent::Hello { user: parse_user(get(value, "user"))?, online_count: count },
        "presence_summary" => ServerEvent::PresenceSummary { online_count: count },
        "queue" => {
            let state = match get(value, "state") {
                JsValue::String(s) if s == "idle" => "idle",
                JsValue::String(s) if s == "searching" => "searching",
                JsValue::String(s) if s == "checking" => "checking",
                _ => return Err("Brawlback's server sent an invalid queue state".into()),
            };
            ServerEvent::Queue { state }
        }
        "match_cancelled" => ServerEvent::MatchCancelled {
            match_id: js_string_or_empty(get(value, "match_id")),
            reason: js_string_or_empty(get(value, "reason")),
        },
        "moderation_notice" => ServerEvent::ModerationNotice {
            command: if get(value, "command").strict_equals(&s("ban")) { "ban" } else { "mute" },
            reason: js_string_or_empty(get(value, "reason")),
            expires_at: is_text(get(value, "expires_at")).map(String::from),
        },
        "game_lobby_list" => {
            let lobbies: &[JsValue] = match get(value, "lobbies") {
                JsValue::Array(items) => items,
                _ => &[],
            };
            ServerEvent::GameLobbyList { lobbies: lobbies.iter().take(500).filter_map(parse_lobby).collect() }
        }
        "game_lobby_snapshot" => {
            let lobby = parse_lobby(get(value, "lobby"));
            let host = is_text(get(value, "host_id"));
            let (Some(lobby), Some(host), JsValue::Array(members)) = (lobby, host, get(value, "members")) else {
                return Err("Brawlback's server sent an invalid room".into());
            };
            ServerEvent::GameLobbySnapshot {
                lobby,
                host_id: host.into(),
                members: members.iter().take(4).map(parse_user).collect::<Result<_, _>>()?,
            }
        }
        "game_lobby_left" => ServerEvent::GameLobbyLeft,
        "game_lobby_closed" => ServerEvent::GameLobbyClosed {
            lobby_id: js_string_or_empty(get(value, "lobby_id")),
            reason: js_string_or_empty(get(value, "reason")),
        },
        "error" => ServerEvent::Error { error: js_string_or_empty(get(value, "error")) },
        _ => ServerEvent::Other { name: kind },
    })
}

/// The game hash this setup has, and the ones it would have with each disc its config lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameHashes {
    pub game_hash: String,
    pub accepted_game_hashes: Vec<String>,
}

/// Brawlback's matchmaking identity of a launcher game (lib.rs game_hashes): SHA-256 over the
/// launcher's digest (the SHA-256 of the DOL with its SD card's SHA-256 in front as a salt) and,
/// in v1.0.0 only (`discInGameHash`), the disc's MD5. Two players pair when each one's accepted
/// hashes include the other's game hash. `disc_md5` `None`: the launcher alone, nothing else accepted.
pub fn game_hashes(launcher: &[u8], card_sha256: &str, disc_md5: Option<&str>, known_good_discs: &[String]) -> GameHashes {
    let mut h = Sha256::new();
    h.update(jsv::hex_bytes(card_sha256));
    h.update(launcher);
    let launcher_digest = h.finalize();
    let combined = |md5: Option<&str>| {
        let mut h = Sha256::new();
        h.update(launcher_digest);
        h.update(md5.map(jsv::hex_bytes).unwrap_or_default());
        hex::encode(h.finalize())
    };
    match disc_md5 {
        None => GameHashes { game_hash: combined(None), accepted_game_hashes: Vec::new() },
        Some(md5) => GameHashes {
            game_hash: combined(Some(md5)),
            accepted_game_hashes: known_good_discs.iter().map(|d| combined(Some(d))).collect(),
        },
    }
}

fn is_v1_0_0(release: Option<&str>) -> bool {
    let r = release.unwrap_or("");
    r == "1.0.0" || r == "v1.0.0"
}

/// Whether Brawlback's own client in `release` (its tag) puts the disc's MD5 into a launcher game's
/// queue identity, so only the discs its config lists pair: v1.0.0 only. Since v1.0.1 (client
/// a80087a, "Fixed matchmaking not finding games due to separating queues based on the brawl .iso
/// hash") the launcher and its card alone are hashed, and any dump of the config's base disc plays.
pub fn disc_in_game_hash(release: Option<&str>) -> bool {
    is_v1_0_0(release)
}

/// What the player proposes for a session; the server settles the match's values. The fields go out in
/// this order (the caller's object literal), those that are `None` left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionProposal {
    pub input_delay_mode: String,
    /// The player's buffer frames (1-10), when they picked some; the server settles the match's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rollback_window_override: Option<f64>,
    pub frame_boundary: f64,
    pub controller_type: String,
    /// The player's name tag and its controls (controls.ts), for a game that takes them; "" for none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub controller_profile: Option<String>,
}

/// `queue_join` (matchmaking-contract.ts buildQueueJoinRequest), as the object JSON.stringify writes.
pub fn queue_join_request(game: &str, hashes: &GameHashes, players: u32, proposal: &SessionProposal) -> Value {
    let mut m = Map::new();
    m.insert("action".into(), "queue_join".into());
    m.insert("game".into(), game.into());
    m.insert("game_hash".into(), hashes.game_hash.clone().into());
    m.insert("accepted_game_hashes".into(), hashes.accepted_game_hashes.clone().into());
    m.insert("mode".into(), "unranked".into());
    m.insert("players".into(), players.into());
    m.insert("input_delay_mode".into(), proposal.input_delay_mode.clone().into());
    if let Some(r) = proposal.rollback_window_override {
        m.insert("rollback_window_override".into(), num(r));
    }
    m.insert("frame_boundary".into(), num(proposal.frame_boundary));
    m.insert("controller_type".into(), proposal.controller_type.clone().into());
    if let Some(t) = &proposal.controller_tag {
        m.insert("controller_tag".into(), t.clone().into());
    }
    if let Some(p) = &proposal.controller_profile {
        m.insert("controller_profile".into(), p.clone().into());
    }
    Value::Object(m)
}

/// How a game's Gecko codes file goes into the session fingerprint (`codes_hashing`): as v1.0.0's
/// Windows zip has it, or with every CRLF as LF.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodesHashing {
    /// "windows-1.0.0"
    Windows100,
    /// "lf"
    Lf,
}

/// Brawlback v1.0.0's Windows zip ships Project+'s codes.ini with CRLF line ends, its Linux zip the
/// same lines with LF (vBrawl's is LF in both), and v1.0.0's client hashes the file as it lies:
/// this is the Windows one's SHA-256, by its LF form's.
const V1_0_0_WINDOWS_CODES: [(&str, &str); 1] = [(
    "0c81dc78e161849f66ec74353b4b6c1f7be4a75c693917e6e2dc31d9d6871280",
    "0a188972ed39ed5bf8df22ebf20cc531e95dc51bfdb94864aff2db08570cb43c",
)];

/// How Brawlback's own client in `release` (its tag) hashes the codes file. v1.0.0's tickets
/// differ between Windows and Linux players (the joining one's Dolphin is refused with "This
/// player is not part of the managed match roster.", bug #435), so ours hash the Windows zip's
/// file on every system: a Linux player here plays Brawlback's Windows players (most of them) and
/// every player of ours. Later releases hash every CRLF as LF (client c29ed8f, "Fix for line
/// endings causing missmatches on linux vs win", in 1.0.1), and so do ours with them.
pub fn codes_hashing(release: Option<&str>) -> CodesHashing {
    if is_v1_0_0(release) {
        CodesHashing::Windows100
    } else {
        CodesHashing::Lf
    }
}

fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn codes_sha256(codes: &[u8], hashing: CodesHashing) -> String {
    // Only CRLF pairs become LF; a lone CR stays, as in their client.
    let mut lf_bytes = Vec::with_capacity(codes.len());
    let mut i = 0;
    while i < codes.len() {
        if codes[i] == b'\r' && codes.get(i + 1) == Some(&b'\n') {
            i += 1;
            continue;
        }
        lf_bytes.push(codes[i]);
        i += 1;
    }
    let lf = sha256_hex(&lf_bytes);
    match hashing {
        CodesHashing::Lf => lf,
        CodesHashing::Windows100 => V1_0_0_WINDOWS_CODES
            .iter()
            .find(|(k, _)| *k == lf)
            .map(|(_, v)| v.to_string())
            .unwrap_or_else(|| sha256_hex(codes)),
    }
}

/// The inputs of `session_fingerprint` (the original's `opts`).
pub struct FingerprintInput<'a> {
    pub game: &'a str,
    pub game_id: &'a str,
    pub game_revision: f64,
    pub game_platform: f64,
    pub players: &'a [RosterPlayer],
    pub input_delay_mode: &'a JsValue,
    pub rollback_window_override: Option<f64>,
    pub frame_boundary: f64,
    pub gecko_codes: Option<&'a [u8]>,
    /// How they are hashed (`codes_hashing`).
    pub codes_hashing: CodesHashing,
    /// The SD card's size, `None` for a game without one.
    pub card_bytes: Option<f64>,
    /// Project+'s card only (the one image every player must have): its SHA-256. `None` for others.
    pub card_sha256: Option<&'a str>,
}

/// What both players' tickets must agree on (lib.rs managed_session_fingerprint): Dolphin refuses
/// a peer whose fingerprint differs. Brawlback's client hashes a serde_json object, whose keys
/// come out sorted, so the keys here are in that order and must stay so.
pub fn session_fingerprint(opts: &FingerprintInput<'_>) -> String {
    let nullable_s = |v: Option<&str>| v.map(s).unwrap_or(JsValue::Null);
    let nullable_n = |v: Option<f64>| v.map(n).unwrap_or(JsValue::Null);
    let shared = object([
        ("contract", n(1.0)),
        ("frame_boundary", n(opts.frame_boundary)),
        ("game", s(opts.game)),
        ("game_id", s(opts.game_id)),
        ("game_platform", n(opts.game_platform)),
        ("game_revision", n(opts.game_revision)),
        (
            "gecko_codes_sha256",
            nullable_s(opts.gecko_codes.map(|c| codes_sha256(c, opts.codes_hashing)).as_deref()),
        ),
        ("input_delay_mode", opts.input_delay_mode.clone()),
        (
            "players",
            JsValue::Array(
                opts.players
                    .iter()
                    .map(|p| {
                        object([
                            ("controller_profile", s(&p.controller_profile)),
                            ("controller_tag", s(&p.controller_tag)),
                            ("controller_type", s(&p.controller_type)),
                            ("display_name", s(&p.display_name)),
                            ("player_id", s(&p.player_id)),
                            ("seat", n(p.seat as f64)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("project_plus_sd_sha256", nullable_s(opts.card_sha256)),
        ("rollback_window_override", nullable_n(opts.rollback_window_override)),
        // A launcher without a save of its own plays from an empty NAND folder of its own.
        ("save_mode", s("wii_nand")),
        ("sd_size", nullable_n(opts.card_bytes)),
        ("wii_save_sha256", JsValue::Null),
    ]);
    sha256_hex(jsv::stringify(&shared).unwrap_or_default().as_bytes())
}

#[derive(Debug, Clone, PartialEq)]
pub struct TicketPaths {
    /// Brawlback's `GameConfigs/project-plus/codes.ini`.
    pub gecko_codes: String,
    /// Project+'s unchanged sd.raw.
    pub card: String,
    /// `Project+ Netplay Launcher.dol` in Brawlback's Dolphin's User/Launcher.
    pub launcher: String,
    /// The Brawl disc image the launcher DOL boots.
    pub disc: String,
    /// An empty NAND folder of this game's own: every player then starts from Dolphin's bundled save.
    pub nand: String,
    pub status: String,
    pub replays: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TicketVideo {
    /// "D3D" | "D3D12" | "Vulkan" | "OGL"
    pub backend: String,
    pub internal_resolution: f64,
    /// Brawlback's aspect choices 0-5; 5 is its default.
    pub aspect_ratio: f64,
    pub fullscreen: bool,
}

/// What of a ticket is the game's: Project+'s when not given.
#[derive(Debug, Clone, PartialEq)]
pub struct TicketGame {
    /// Dolphin's ID for the launcher DOL.
    pub game_id: String,
    /// The folder its in-game replays are saved under.
    pub replay_name: String,
    pub card_bytes: Option<f64>,
    pub card_sha256: Option<String>,
}

pub fn pplus_ticket_game() -> TicketGame {
    TicketGame {
        game_id: BRAWLBACK_PPLUS_GAME_ID.into(),
        replay_name: "Project+".into(),
        card_bytes: Some(BRAWLBACK_PPLUS_CARD.bytes as f64),
        card_sha256: Some(BRAWLBACK_PPLUS_CARD.sha256.into()),
    }
}

/// The launch ticket Brawlback's Dolphin reads (`--brawlback-ticket`, Managed Launch V1, netplay): the
/// object the original builds, in its key order (`input_delay_override` and `rollback_window_override` only
/// when there).
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchTicket(pub JsObject);

impl LaunchTicket {
    pub fn to_js(&self) -> JsValue {
        JsValue::Object(self.0.clone())
    }
    pub fn to_json(&self) -> Value {
        self.to_js().to_plain()
    }
    pub fn get(&self, key: &str) -> Option<&JsValue> {
        self.0.get(key)
    }
    pub fn session_fingerprint(&self) -> String {
        text_of(&self.0, "session_fingerprint")
    }
}

/// `launchTicket(opts)`.
pub struct LaunchTicketInput<'a> {
    pub match_found: &'a MatchFound,
    pub paths: &'a TicketPaths,
    pub video: &'a TicketVideo,
    /// The game's Gecko codes file (`paths.gecko_codes`), `None` without one.
    pub gecko_codes: Option<&'a [u8]>,
    /// The installed Brawlback release's way of hashing them (`codes_hashing`).
    pub codes_hashing: CodesHashing,
    pub save_replays: bool,
    /// The launcher's Music setting: `Some(false)` turns on their Dolphin's own music-off (only this player's).
    pub music: Option<bool>,
    /// Settings `brawlbackDelay`: this player's input delay; `None` = their Dolphin's own.
    pub delay: Option<f64>,
    pub game: Option<&'a TicketGame>,
}

/// A match's launch ticket (lib.rs prepare_managed_launch_ticket).
pub fn launch_ticket(opts: &LaunchTicketInput<'_>) -> LaunchTicket {
    let pplus = pplus_ticket_game();
    let game = opts.game.unwrap_or(&pplus);
    let m = opts.match_found;
    let (paths, video) = (opts.paths, opts.video);
    let players = m.players();
    let mut t = JsObject::new();
    let mut set = |k: &str, v: JsValue| t.set(k, v);
    set("schema_version", n(1.0));
    set("mode", s("netplay"));
    set("match_id", s(&m.match_id()));
    set("player_id", s(&m.player_id()));
    set("seat", n(m.seat() as f64));
    set("players", JsValue::Array(players.iter().map(RosterPlayer::to_js).collect()));
    set("rendezvous_addr", s(&m.rendezvous_addr()));
    set("rendezvous_token", s(&m.rendezvous_token()));
    set("expires_at", s(&m.expires_at()));
    set("test_solo", JsValue::Bool(m.test_solo()));
    set("game", s(&m.game()));
    set("input_delay_mode", m.input_delay_mode());
    if let Some(delay) = opts.delay {
        set("input_delay_override", n(delay));
    }
    if let Some(r) = m.rollback_window_override() {
        set("rollback_window_override", n(r as f64));
    }
    set("enable_deep_logging", JsValue::Bool(false));
    set("enable_netplay_replays", JsValue::Bool(opts.save_replays));
    set("enable_random_inputs", JsValue::Bool(false));
    set("remote_ram_match", JsValue::Bool(false));
    set("aspect_ratio", n(video.aspect_ratio));
    set("video_backend", s(&video.backend));
    set("internal_resolution", n(video.internal_resolution));
    set("frame_boundary", n(m.frame_boundary() as f64));
    set("gecko_codes_path", s(&paths.gecko_codes));
    set("wii_save_data_bin_path", s(""));
    set("disable_project_plus_music", JsValue::Bool(opts.music == Some(false)));
    set("brawl_iso_path", s(""));
    set("project_plus_sd_path", s(""));
    set("sd_card_path", s(&paths.card));
    set("game_path", s(&paths.launcher));
    set("game_id", s(&game.game_id));
    set("game_revision", n(0.0));
    set("game_platform", n(2.0));
    set("status_path", s(&paths.status));
    set("replay_output_path", s(&paths.replays));
    set("save_replays", JsValue::Bool(opts.save_replays));
    set("start_fullscreen", JsValue::Bool(video.fullscreen));
    set("gamecube_memory_card_path", s(""));
    set("wii_nand_path", s(&paths.nand));
    set("base_disc_path", s(&paths.disc));
    set("replay_game_name", s(&game.replay_name));
    set("session_fingerprint", s(""));
    let input_delay_mode = m.input_delay_mode();
    let fingerprint = session_fingerprint(&FingerprintInput {
        game: &m.game(),
        game_id: &game.game_id,
        game_revision: 0.0,
        game_platform: 2.0,
        players: &players,
        input_delay_mode: &input_delay_mode,
        rollback_window_override: m.rollback_window_override().map(|r| r as f64),
        frame_boundary: m.frame_boundary() as f64,
        gecko_codes: opts.gecko_codes,
        codes_hashing: opts.codes_hashing,
        card_bytes: game.card_bytes,
        card_sha256: game.card_sha256.as_deref(),
    });
    t.set("session_fingerprint", s(&fingerprint));
    LaunchTicket(t)
}

/// What Brawlback's Dolphin writes to the ticket's `status_path` as it goes (Managed Status V1).
#[derive(Debug, Clone, PartialEq)]
pub struct DolphinStatus {
    pub match_id: String,
    pub sequence: f64,
    /// As the file has it (the check is `String(value.state)`): "preparing", "connecting", "synchronizing",
    /// "started", "failed" or "stopped" (or an array of one of them).
    pub state: JsValue,
    pub reason: String,
    pub error_code: Option<String>,
    pub process_id: Option<f64>,
}

impl DolphinStatus {
    /// `status.state === name`.
    pub fn state_is(&self, name: &str) -> bool {
        self.state.strict_equals(&s(name))
    }
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("schemaVersion".into(), 1.into());
        m.insert("matchId".into(), self.match_id.clone().into());
        m.insert("sequence".into(), num(self.sequence));
        m.insert("state".into(), self.state.to_plain());
        m.insert("reason".into(), self.reason.clone().into());
        if let Some(e) = &self.error_code {
            m.insert("errorCode".into(), e.clone().into());
        }
        if let Some(p) = self.process_id {
            m.insert("processId".into(), num(p));
        }
        Value::Object(m)
    }
}

pub fn parse_dolphin_status(text: &str, match_id: &str) -> Option<DolphinStatus> {
    let value = js_json::parse(text).ok()?;
    if !is_record(&value)
        || !get(&value, "schemaVersion").strict_equals(&n(1.0))
        || !get(&value, "matchId").strict_equals(&s(match_id))
        || is_int(get(&value, "sequence"), 1.0, 9007199254740991.0).is_none()
        || !["preparing", "connecting", "synchronizing", "started", "failed", "stopped"]
            .contains(&js_string(get(&value, "state")).as_str())
    {
        return None;
    }
    Some(DolphinStatus {
        match_id: match_id.into(),
        sequence: is_int(get(&value, "sequence"), 1.0, 9007199254740991.0).unwrap(),
        state: get(&value, "state").clone(),
        reason: as_string(get(&value, "reason")).unwrap_or("").into(),
        error_code: is_text(get(&value, "errorCode")).map(String::from),
        process_id: is_int(get(&value, "processId"), 1.0, 4294967295.0),
    })
}

/// Brawlback's Project+ game config, as far as the launcher uses it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PPlusGameConfig {
    pub frame_boundary: i64,
    pub known_good_discs: Vec<String>,
    pub gecko_codes: String,
}

fn boundary_index(value: &JsValue) -> i64 {
    match value {
        JsValue::String(v) => FRAME_BOUNDARIES.iter().position(|b| b == v).map(|i| i as i64).unwrap_or(-1),
        _ => -1,
    }
}

fn md5_list(value: &JsValue) -> Vec<String> {
    match value {
        JsValue::Array(items) => items
            .iter()
            .filter_map(as_string)
            .filter(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

/// Reads `GameConfigs/project-plus/game.json`.
pub fn parse_pplus_game_config(text: &str) -> Result<PPlusGameConfig, String> {
    let value = js_json::parse(text)?;
    if !is_record(&value)
        || !get(&value, "key").strict_equals(&s(BRAWLBACK_PPLUS_GAME))
        || !get(&value, "game_id").strict_equals(&s(BRAWLBACK_PPLUS_GAME_ID))
    {
        return Err("Brawlback's Project+ game config is not the one this launcher knows".into());
    }
    let fb = get(&value, "frame_boundary");
    let boundary = boundary_index(fb);
    if !fb.is_undefined() && boundary < 0 {
        return Err(format!("Brawlback's Project+ game config has an unknown frame boundary: {}", js_string(fb)));
    }
    Ok(PPlusGameConfig {
        // No frame_boundary in a config means vi_pre_si_poll (Brawlback's game-configs README).
        frame_boundary: if fb.is_undefined() { 5 } else { boundary },
        known_good_discs: md5_list(get(&value, "known_good_hashes")),
        gecko_codes: as_string(get(&value, "gecko_codes")).unwrap_or("").into(),
    })
}

/// A game's SD card: Project+'s (the player's own copy, one exact image), or a file of the config's folder.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum GameCard {
    Pplus,
    File { file: String },
}

/// One of Brawlback's game configs the launcher can start: a "Brawl mod" that boots a launcher DOL
/// shipped with its Dolphin (Project+, vanilla Brawl). Its rooms can be joined.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameConfig {
    /// The matchmaking key rooms and the queue name the game by.
    pub key: String,
    pub name: String,
    pub game_id: String,
    pub frame_boundary: i64,
    /// The launcher DOL's file name in Dolphin's User/Launcher.
    pub launcher: String,
    /// Disc IDs the launcher boots (the Brawl disc).
    pub base_discs: Vec<String>,
    pub card: Option<GameCard>,
    /// Its Gecko codes file in the config's folder, "" without one.
    pub gecko_codes: String,
    /// A Wii NAND folder of the config's own, or `None`: an empty one of the game's.
    pub nand: Option<String>,
    pub known_good_discs: Vec<String>,
    pub replay_folder: String,
    /// Its players' name tags and controls travel with a match (Brawl and its mods).
    pub controller_tags: bool,
}

/// A file of a config's own folder: a plain relative path, never out of it.
fn inside_config(value: &JsValue) -> Option<&str> {
    let v = as_string(value)?;
    if v.is_empty() {
        return None;
    }
    let b = v.as_bytes();
    if (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || b[0] == b'\\' || b[0] == b'/' {
        return None;
    }
    if v.split(['\\', '/']).any(|part| part == ".." || part.is_empty()) {
        return None;
    }
    Some(v)
}

/// `launcher.replace(/\.[^.]+$/, "")`.
fn without_extension(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at + 1 < name.len() => &name[..at],
        _ => name,
    }
}

/// Reads a `GameConfigs/<folder>/game.json`. An error for what the launcher does not start: a plain
/// disc's config, a launcher of the player's own, a save other than a NAND folder.
pub fn parse_game_config(text: &str) -> Result<GameConfig, String> {
    let value = js_json::parse(text)?;
    let (Some(key), Some(game_id)) = (is_text(get(&value, "key")), is_text(get(&value, "game_id"))) else {
        return Err("not a launcher game config".into());
    };
    if !is_record(&value) || !get(&value, "type").strict_equals(&s("brawl_mod")) {
        return Err("not a launcher game config".into());
    }
    let launcher_value = if is_record(get(&value, "launcher")) {
        get(get(&value, "launcher"), "bundled")
    } else {
        &jsv::UNDEFINED
    };
    let launcher = match inside_config(launcher_value) {
        Some(l) if !l.contains('/') && !l.contains('\\') => l,
        _ => return Err("its launcher is not one Brawlback ships".into()),
    };
    if game_id != format!("ID-{}", without_extension(launcher)) {
        return Err("its game ID is not its launcher's".into());
    }
    let fb = get(&value, "frame_boundary");
    let boundary = boundary_index(fb);
    if !fb.is_undefined() && boundary < 0 {
        return Err(format!("unknown frame boundary: {}", js_string(fb)));
    }
    let sd = get(&value, "sd_card");
    let card = if is_record(sd) && get(sd, "user_file").strict_equals(&s("project_plus_sd")) {
        Some(GameCard::Pplus)
    } else if let Some(file) = inside_config(sd) {
        Some(GameCard::File { file: file.into() })
    } else if !sd.is_undefined() {
        return Err("its SD card is not a file of the config".into());
    } else {
        None
    };
    let save = get(&value, "save");
    let nand = if is_record(save) {
        match (get(save, "type").strict_equals(&s("wii_nand")), inside_config(get(save, "path"))) {
            (true, Some(path)) => Some(path.to_string()),
            _ => return Err("its save is not a NAND folder of the config".into()),
        }
    } else if !save.is_undefined() {
        return Err("its save is not a NAND folder of the config".into());
    } else {
        None
    };
    let gecko = get(&value, "gecko_codes");
    if !gecko.is_undefined() && inside_config(gecko).is_none() {
        return Err("its Gecko codes are not a file of the config".into());
    }
    let bases: Vec<String> = match get(&value, "base_disc") {
        JsValue::Array(items) => items
            .iter()
            .filter_map(as_string)
            .filter(|id| id.len() == 6 && id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    };
    let name = is_text(get(&value, "name")).unwrap_or(key).to_string();
    Ok(GameConfig {
        key: key.into(),
        name: name.clone(),
        game_id: game_id.into(),
        // No frame_boundary in a config means vi_pre_si_poll (Brawlback's game-configs README).
        frame_boundary: if fb.is_undefined() { 5 } else { boundary },
        launcher: launcher.into(),
        base_discs: bases,
        card,
        gecko_codes: as_string(gecko).unwrap_or("").into(),
        nand,
        known_good_discs: md5_list(get(&value, "known_good_hashes")),
        replay_folder: is_text(get(&value, "replay_folder")).map(String::from).unwrap_or(name),
        controller_tags: get(&value, "controller_tags").strict_equals(&JsValue::Bool(true)),
    })
}

pub fn parse_lobby(value: &JsValue) -> Option<LobbySummary> {
    if !is_record(value) {
        return None;
    }
    let id = is_text(get(value, "id"))?;
    let game = is_text(get(value, "game"))?;
    Some(LobbySummary {
        id: id.into(),
        name: as_string(get(value, "name")).map(|t| ppo_common::js::slice(t, 0, Some(64))).unwrap_or_default(),
        game: game.into(),
        game_name: as_string(get(value, "game_name")).map(|t| ppo_common::js::slice(t, 0, Some(120))).unwrap_or_default(),
        players: is_int(get(value, "players"), 0.0, 4.0).unwrap_or(0.0),
        max_players: is_int(get(value, "max_players"), 2.0, 4.0).unwrap_or(2.0),
        locked: get(value, "password_protected").strict_equals(&JsValue::Bool(true)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Node's `JSON.stringify` of the same object, with NaN, -0, 0.000005 and 3 for its numbers.
    #[test]
    fn a_message_is_written_as_json_stringify_writes_it() {
        let mut m = Map::new();
        m.insert("action".into(), "match_probe_result".into());
        m.insert("candidate_id".into(), "c".into());
        m.insert("accepted".into(), true.into());
        m.insert("ping_ms".into(), num(f64::NAN));
        m.insert("jitter_ms".into(), num(-0.0));
        m.insert("loss_percent".into(), num(0.000005));
        m.insert("frame_boundary".into(), num(3.0));
        let message = Value::Object(m);
        assert_eq!(
            wire_text(&message),
            r#"{"action":"match_probe_result","candidate_id":"c","accepted":true,"ping_ms":null,"jitter_ms":0,"loss_percent":0.000005,"frame_boundary":3}"#
        );
        // What serde_json's text of the same value was.
        assert_eq!(
            message.to_string(),
            r#"{"action":"match_probe_result","candidate_id":"c","accepted":true,"ping_ms":{"$ppo":"number","v":"NaN"},"jitter_ms":{"$ppo":"number","v":"-0"},"loss_percent":5e-6,"frame_boundary":3}"#
        );
    }
}
