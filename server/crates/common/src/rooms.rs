//! Rooms: the wire types of the room protocol (`docs/rooms-protocol.md`) and the room code rules.
//!
//! A room lives on the mm server, in memory. Its members keep one ENet connection to mm open (the
//! "online connection": `hello`, then `room-*` messages), which is also what the online count
//! counts. When a room starts, each member sends an ordinary `create-ticket` (mode 3, the room
//! code as `search.connectCode`) from its P2P port, and mm answers every member with one
//! `get-ticket-resp` that lists all of them, as Slippi's Teams mode does.
//!
//! Room codes are 4 letters without vowels (`BCDFGHJKLMNPQRSTVWXZ`, Y left out too): 160,000
//! codes, unique among live rooms, freed when a room empties (`docs/design/rooms.md` §1 #5).

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

/// The letters a room code is made of.
pub const ROOM_CODE_ALPHABET: &[u8; 20] = b"BCDFGHJKLMNPQRSTVWXZ";
/// Letters in a room code.
pub const ROOM_CODE_LEN: usize = 4;
/// Panels (slots) in a room; a slot is the in-game port.
pub const ROOM_SLOTS: usize = 4;
/// Team colours a player can pick with Teams on (Brawl's red, blue, green).
pub const TEAM_COUNT: u8 = 3;

pub const HELLO: &str = "hello";
pub const HELLO_RESP: &str = "hello-resp";
pub const EMISSARY_UPDATE: &str = "emissary-update";
pub const ROOM_CREATE: &str = "room-create";
pub const ROOM_JOIN: &str = "room-join";
pub const ROOM_LEAVE: &str = "room-leave";
pub const ROOM_SLOT: &str = "room-slot";
pub const ROOM_TEAMS: &str = "room-teams";
pub const ROOM_PUBLIC: &str = "room-public";
pub const ROOM_READY: &str = "room-ready";
pub const ROOM_TEAM: &str = "room-team";
pub const ROOM_BACK: &str = "room-back";
pub const ROOM_SIT_OUT: &str = "room-sit-out";
pub const ROOM_WATCH: &str = "room-watch";
pub const ROOM_RESULTS: &str = "room-results";
pub const ROOM_RULES: &str = "room-rules";
pub const ROOM_RESULT: &str = "room-result";
pub const ROOM_SET: &str = "room-set";
pub const ROOM_STEP: &str = "room-step";
pub const ROOM_BEST_OF: &str = "room-best-of";
pub const ROOM_STAGES: &str = "room-stages";
/// The rules menu's MATCH SETUP page (docs/design/special-rules.md §4): the ruleset's stage choice,
/// strike pattern, bans, DSR and alternate stages.
pub const ROOM_FORMAT: &str = "room-format";
/// Client → server and server → every member: players of the room's game that could not connect
/// to each other.
pub const ROOM_UNREACHABLE: &str = "room-unreachable";
/// A side's stage actions in one `room-step` at most (a strike pattern of 8 steps of up to 8).
pub const STEP_ACTIONS_MAX: usize = 64;
pub const ROOM_RULESET: &str = "room-ruleset";
pub const ROOM_RULESETS: &str = "room-rulesets";
pub const RULESET_LIST: &str = "ruleset-list";
/// `room-result.winnerSide` of a draw.
pub const SIDE_DRAW: u8 = 0xFE;
/// `room-result.winnerSide` of a game that was quit (the pause screen's quit, L+R+A+START): it did
/// not happen. Once every player of the set reported it, the set plays that game again from its
/// first step (`docs/design/room-rules.md` §1.1, quits in a set).
pub const SIDE_VOID: u8 = 0xFD;
pub const ROOM_STATE: &str = "room-state";
pub const ROOM_ERROR: &str = "room-error";
pub const ROOM_LEFT: &str = "room-left";
pub const ROOM_START: &str = "room-start";
/// A 2v2 party's kind (`room-create.kind`, `room-state.kind`).
pub const TWOS: &str = "twos";
/// `room-state`'s `kind` for a room mm keeps for a tournament's set ([`TournamentRoomSpec`]).
pub const TOURNAMENT: &str = "tournament";
/// What such a room's ruleset is called while it is the tournament's, and once its host changed
/// it.
pub const TOURNAMENT_RULESET: &str = "Tournament Ruleset";
pub const ALTERED_RULESET: &str = "Altered Ruleset";
/// `twos-off`, server → the players of a 2v2 match on their online connections: another player's
/// connect to them failed and that player searches again, so the match is off (`matchId`).
pub const TWOS_OFF: &str = "twos-off";
pub const ERROR: &str = "error";

/// Normalizes a room code typed anywhere (any case, full width, surrounding spaces) and checks
/// it: `kfqb`, `ＫＦＱＢ` and ` KFQB ` all give `KFQB`. `None` if it is not 4 letters of
/// [`ROOM_CODE_ALPHABET`].
pub fn parse_room_code(input: &str) -> Option<String> {
    let normalized: String = input.nfkc().collect::<String>().trim().to_ascii_uppercase();
    (normalized.len() == ROOM_CODE_LEN && normalized.bytes().all(|b| ROOM_CODE_ALPHABET.contains(&b)))
        .then_some(normalized)
}

/// [`parse_room_code`] of a code a player typed to join: an O or a 0 is the Q it was read as (bug
/// report #643: SKQN typed as SKON was "Room not found" on every try), as codes have no vowels or
/// digits. Not for input that may also be a player's name (pp-admin's targets): BOBS is no code.
pub fn parse_typed_room_code(input: &str) -> Option<String> {
    let fixed: String =
        input.chars().map(|c| if matches!(c, 'O' | 'o' | '0' | 'Ｏ' | 'ｏ' | '０') { 'Q' } else { c }).collect();
    parse_room_code(&fixed)
}

/// Decodes the room code a room game ticket carries in `search.connectCode`: the game's
/// Shift-JIS keypad buffer (usually full width) or plain ASCII, trailing NULs stripped.
pub fn decode_room_search_code(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let bytes = &bytes[..end];
    if bytes.is_empty() || bytes.len() > crate::codes::MAX_SEARCH_CODE_BYTES {
        return None;
    }
    let (decoded, _, had_errors) = encoding_rs::SHIFT_JIS.decode(bytes);
    if had_errors {
        return None;
    }
    parse_typed_room_code(&decoded)
}

/// A random room code (the caller retries while it is taken).
pub fn random_room_code(rng: &mut impl rand::Rng) -> String {
    (0..ROOM_CODE_LEN).map(|_| ROOM_CODE_ALPHABET[rng.gen_range(0..ROOM_CODE_ALPHABET.len())] as char).collect()
}

/// The `user` block of `hello` (the same fields a ticket's `user` has; only `uid` and `playKey`
/// are read).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloUser {
    pub uid: String,
    pub play_key: String,
}

/// `hello`, client → server: opens the online connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    #[serde(rename = "type")]
    pub kind: String,
    pub user: HelloUser,
    #[serde(default)]
    pub app_version: String,
    /// As a ticket's `platform`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub platform: String,
    /// As a ticket's `engine` and `engineVersion`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub engine_version: String,
    /// As a ticket's `netcode`: which builds it can play ([`crate::client_engine::NETCODE`]);
    /// None from builds older than the field ([`crate::client_engine::NETCODE_BEFORE_FIELD`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub netcode: Option<u32>,
    /// The install's chat identity key (64 hex digits, Ed25519; `docs/chat-protocol.md` §1). Empty
    /// from builds older than chat: such a connection can't chat. Anything but a string reads as
    /// empty (a malformed key is ignored, never a reason to refuse the `hello`).
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "string_or_empty")]
    pub chat_key: String,
    /// The game sends `game-alive` ([`crate::proto::GAME_ALIVE`]) while its emulation runs (bug
    /// report #105, 2026-10-22): mm takes a connection that sends none for a while as a frozen
    /// game. Builds before it leave it out and are never taken so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_alive: bool,
    /// The game plays a 2v2 party's pair room (2026-11-03, `docs/design/2v2.md`, "The pair room"):
    /// while both players of a party search, their games connect to each other on a party ticket
    /// and play in the waiting room together. Builds before it leave it out: a party with one never
    /// gets [`RoomState::pair_room`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pair_room: bool,
    /// The build of the game this connection's Dolphin runs (as a ticket's `game`): its rooms
    /// take only players of that build. Empty from builds older than the field: P+.
    #[serde(default, skip_serializing_if = "String::is_empty", deserialize_with = "string_or_empty")]
    pub game: String,
}

/// A string field that reads anything else as empty (a malformed value is ignored, never a reason
/// to refuse the message): `hello`'s `chatKey` and `game`, a ticket's `game`.
pub(crate) fn string_or_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::String(s) => s,
        _ => String::new(),
    })
}

/// A `room-*` request, client → server, on an online connection.
#[derive(Debug, Clone, PartialEq)]
pub enum RoomRequest {
    /// `room-create {public?, friends?, invite?, ruleset?, remembered?}`: public unless `public:
    /// false`, then friends only or invite only as in `room-public` (2026-12-30, the launcher's
    /// Create room menu; missing: false, a private room). `ruleset`: a
    /// published ruleset's code to play (the launcher's box); without one, `remembered: true` (the
    /// game's own Create Room) plays the account's remembered ruleset (`docs/design/room-rules.md`
    /// decision 11), else P+'s default.
    Create { public: bool, friends: bool, invite: bool, ruleset: Option<String>, remembered: bool },
    /// `room-create {kind: "twos"}` (2026-11-02, `docs/design/2v2.md`): a 2v2 party, the player's
    /// own: two slots, private, never listed, no host settings. Its players search the 2v2 queue
    /// together (mode 5 tickets naming its code).
    CreateTwos,
    /// `room-join {code}`.
    Join { code: String },
    /// `room-leave {}`.
    Leave,
    /// `room-slot {slot, open}` (host only): slot 1-4.
    Slot { slot: u8, open: bool },
    /// `room-teams {on, colors?, random?}` (host only). `colors` (2026-10-21; missing: false): with
    /// `on`, P+'s plain team battle, every player in their team's costume; else its rainbow team
    /// battle (any costume, a team glow on each fighter). `random` (2026-11-30; missing: false): with
    /// `on`, RANDOM, teams mm deals, in the kind `colors` says (2026-12-01; until then `colors`
    /// was ignored with it: the rainbow team battle only).
    Teams { on: bool, colors: bool, random: bool },
    /// `room-public {public, friends?}` (host only). `friends` (2026-11-14; missing: false) with
    /// `public: false`: a friends-only room, listed only to the friends of its players
    /// (`docs/design/friends.md`); a game from before it asks for public or private only.
    /// `invite` (2026-12-17; missing: false) with `public: false`: invite only, never listed and
    /// not joinable by its code, only by a launcher invite to it (`docs/design/rooms.md` §1.5);
    /// it wins over `friends`.
    Public { public: bool, friends: bool, invite: bool },
    /// `room-ready {ready, character?, costume?, stocks?}`: START on the CSS (lock-in) or taking it
    /// back. `stocks`: with the rules' stock control, the count the player picked on their panel
    /// (1-99; missing: none picked, the rules' stocks). With `ready: false` the character and
    /// costume are the coin placed on the CSS (missing: the coin is in the hand), shown to the
    /// others before the player readies. `hp`: in a stamina match (the rules' special stamina),
    /// the HP the player picked on their panel (1-[`crate::rules::MAX_PICKED_HP`]; missing: P+'s
    /// default), shown as `stocks` is (docs/design/special-rules.md).
    Ready { ready: bool, character: Option<u8>, costume: Option<u8>, skin: Option<String>, stocks: Option<u8>, hp: Option<u16> },
    /// `room-sit-out {slot, sitOut}`: the player in slot 1-4 sits out the room's next games (the
    /// others start without them) or plays again. A player for themselves, the host for anyone.
    SitOut { slot: u8, sit_out: bool },
    /// `room-watch {want?, watching?}` (2026-10-19, `docs/design/rooms.md` §1.3): `want`: send this
    /// member the room's games they are not in (the watch channel, [`crate::spectate::WATCH_CHANNEL`]),
    /// from now on; false stops the one being sent (the player left it early) until it is sent
    /// again. `watching`: this member's game shows one of them now: the room's next game does not
    /// wait for them. Absent: unchanged.
    Watch { want: Option<bool>, watching: Option<bool> },
    /// `room-results {on}`: this member's game shows the last game's results screen (their own
    /// setting, off by default), or no longer does. The others see it; the next game waits for them.
    Results { on: bool },
    /// `room-team {team}`: 0 red, 1 blue, 2 green.
    Team { team: u8 },
    /// `room-back {pickers?}`: this player is back on the room's CSS after a game. `pickers`: the
    /// ports (bits 0-3) that pick the next game's stage as this player's game saw the game end (the
    /// last game's loser), which the server carries to the next game's players. `wins`: the games
    /// each slot (index 0-3) won in this player's session of the room's game (several with a set or
    /// a runback), which the server adds to the members' room wins (bug report #196).
    Back { pickers: Option<u8>, wins: Option<[u8; ROOM_SLOTS]> },
    /// `room-rules {rules}` (host only, between games): the room's match rules
    /// (`docs/design/room-rules.md`), checked by `MatchRules::validate`.
    Rules { rules: crate::rules::MatchRules },
    /// `room-result {game, winnerSide, stage}`: a game of the room's set as this member's game saw
    /// it end (`winnerSide` 0 / 1, [`SIDE_DRAW`], [`SIDE_VOID`] a quit game; `stage` the srStageKind
    /// played). The server counts it once every player of the set reported the same.
    Result { game: u32, winner_side: u8, stage: u16 },
    /// `room-set {action}` (host, between games): `resume` replays the game whose results differed,
    /// `restart` ends any set that is on with no result (RULES > SET > End set; the next start
    /// begins a new one).
    Set { resume: bool },
    /// `room-step {game, actions, matchStarted}`: the set's game being set up as this member's game
    /// sees it: each side's struck / banned / picked stages in order, and whether its match has
    /// started. The server keeps them, so a session that starts again after a player left goes on
    /// from the same step; leaving once the match started loses the game (room-rules.md A).
    Step { game: u32, actions: [Vec<u8>; 2], match_started: bool },
    /// `room-best-of {bestOf}` (host, between games, no set on): the room plays sets of 3, 5 or 7
    /// games, or none (0). Like a rules edit it makes the room's ruleset custom.
    BestOf { best_of: u8 },
    /// `room-stages {stages, stageChoice?}` (host, between games, no set on): the room's stage
    /// lists as the host left the game's STAGE SWITCH, and whether the loser picks from them
    /// (`loser-picks` / `loser-picks-list`; absent: as it is). Like a rules edit it makes the
    /// room's ruleset custom.
    Stages { stages: crate::rules::StageLists, stage_choice: Option<crate::rules::StageChoice> },
    /// `room-format {stageChoice, strikes, bans, dsr, alternateStages}` (host, between games, no set
    /// on; docs/design/special-rules.md §4): the rules menu's MATCH SETUP page. What the room's
    /// set length leaves unused is normalized away; a format that does not fit its stages is
    /// refused. Like a rules edit it makes the room's ruleset custom.
    Format(RoomFormat),
    /// `room-ruleset {code}` (host, between games, no set on): play a published ruleset (a code),
    /// or P+'s default (`code` null). The code also becomes the host's remembered ruleset.
    Ruleset { code: Option<String> },
    /// `room-rulesets {}`: the rulesets to offer this player in the game's Ruleset line (their
    /// recent ones, then their own published ones, only those the room's build plays), answered
    /// with `ruleset-list`.
    RulesetList,
    /// `room-unreachable {matchId, slots}`: this member's connect to these members (slots 1-4)
    /// for the room's game `matchId` timed out. The server tells the whole room each pair once
    /// ([`RoomUnreachable`]). No answer.
    Unreachable { match_id: String, slots: Vec<u8> },
}

impl RoomRequest {
    /// The message type, for logs and `room-error.op`.
    pub fn op(&self) -> &'static str {
        match self {
            RoomRequest::Create { .. } | RoomRequest::CreateTwos => ROOM_CREATE,
            RoomRequest::Join { .. } => ROOM_JOIN,
            RoomRequest::Leave => ROOM_LEAVE,
            RoomRequest::Slot { .. } => ROOM_SLOT,
            RoomRequest::Teams { .. } => ROOM_TEAMS,
            RoomRequest::Public { .. } => ROOM_PUBLIC,
            RoomRequest::Ready { .. } => ROOM_READY,
            RoomRequest::Team { .. } => ROOM_TEAM,
            RoomRequest::SitOut { .. } => ROOM_SIT_OUT,
            RoomRequest::Watch { .. } => ROOM_WATCH,
            RoomRequest::Results { .. } => ROOM_RESULTS,
            RoomRequest::Back { .. } => ROOM_BACK,
            RoomRequest::Rules { .. } => ROOM_RULES,
            RoomRequest::Result { .. } => ROOM_RESULT,
            RoomRequest::Set { .. } => ROOM_SET,
            RoomRequest::Step { .. } => ROOM_STEP,
            RoomRequest::BestOf { .. } => ROOM_BEST_OF,
            RoomRequest::Stages { .. } => ROOM_STAGES,
            RoomRequest::Format(_) => ROOM_FORMAT,
            RoomRequest::Ruleset { .. } => ROOM_RULESET,
            RoomRequest::RulesetList => ROOM_RULESETS,
            RoomRequest::Unreachable { .. } => ROOM_UNREACHABLE,
        }
    }

    /// The wire form (for clients).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let mut v = match self {
            RoomRequest::Create { public, friends, invite, ruleset, remembered } => {
                let mut v = json!({ "public": public });
                if *friends {
                    v["friends"] = json!(true);
                }
                if *invite {
                    v["invite"] = json!(true);
                }
                if let Some(code) = ruleset {
                    v["ruleset"] = json!(code);
                }
                if *remembered {
                    v["remembered"] = json!(true);
                }
                v
            }
            RoomRequest::CreateTwos => json!({ "kind": "twos" }),
            RoomRequest::Join { code } => json!({ "code": code }),
            RoomRequest::Leave | RoomRequest::RulesetList => json!({}),
            RoomRequest::Back { pickers, wins } => {
                let mut v = json!({});
                if let Some(p) = pickers {
                    v["pickers"] = json!(p);
                }
                if let Some(w) = wins {
                    v["wins"] = json!(w);
                }
                v
            }
            RoomRequest::SitOut { slot, sit_out } => json!({ "slot": slot, "sitOut": sit_out }),
            RoomRequest::Results { on } => json!({ "on": on }),
            RoomRequest::Watch { want, watching } => {
                let mut v = json!({});
                if let Some(w) = want {
                    v["want"] = json!(w);
                }
                if let Some(w) = watching {
                    v["watching"] = json!(w);
                }
                v
            }
            RoomRequest::Slot { slot, open } => json!({ "slot": slot, "open": open }),
            RoomRequest::Teams { on, colors, random } => {
                let mut v = json!({ "on": on, "colors": colors });
                if *random {
                    v["random"] = json!(true);
                }
                v
            }
            RoomRequest::Public { public, friends, invite } => {
                let mut v = json!({ "public": public });
                if *friends {
                    v["friends"] = json!(true);
                }
                if *invite {
                    v["invite"] = json!(true);
                }
                v
            }
            RoomRequest::Ready { ready, character, costume, skin, stocks, hp } => {
                let mut v = json!({ "ready": ready });
                if let Some(n) = hp {
                    v["hp"] = json!(n);
                }
                if let Some(c) = character {
                    v["character"] = json!(c);
                }
                if let Some(c) = costume {
                    v["costume"] = json!(c);
                }
                if let Some(s) = skin {
                    v["skin"] = json!(s);
                }
                if let Some(n) = stocks {
                    v["stocks"] = json!(n);
                }
                v
            }
            RoomRequest::Team { team } => json!({ "team": team }),
            RoomRequest::Rules { rules } => json!({ "rules": rules }),
            RoomRequest::Result { game, winner_side, stage } => {
                json!({ "game": game, "winnerSide": winner_side, "stage": stage })
            }
            RoomRequest::Set { resume } => json!({ "action": if *resume { "resume" } else { "restart" } }),
            RoomRequest::Step { game, actions, match_started } => {
                json!({ "game": game, "actions": actions, "matchStarted": match_started })
            }
            RoomRequest::BestOf { best_of } => json!({ "bestOf": best_of }),
            RoomRequest::Stages { stages, stage_choice } => match stage_choice {
                Some(c) => json!({ "stages": stages, "stageChoice": c }),
                None => json!({ "stages": stages }),
            },
            RoomRequest::Format(f) => serde_json::to_value(f).expect("a format serializes"),
            RoomRequest::Ruleset { code } => json!({ "code": code }),
            RoomRequest::Unreachable { match_id, slots } => json!({ "matchId": match_id, "slots": slots }),
        };
        v["type"] = json!(self.op());
        v
    }

    /// Parses a `room-*` message. `Err` names what is wrong (the server answers `room-error`).
    pub fn parse(kind: &str, v: &serde_json::Value) -> Result<RoomRequest, String> {
        let flag = |key: &str| -> Result<bool, String> {
            v.get(key).and_then(|b| b.as_bool()).ok_or_else(|| format!("{kind}: `{key}` must be true or false"))
        };
        // `friends` and `invite` of a room that is not public (missing: false), as (friends, invite). Public wins: a
        // public room is listed to everyone anyway. Invite only wins over friends only.
        let unlisted = |public: bool| -> Result<(bool, bool), String> {
            let optional = |key: &str| match v.get(key) {
                None | Some(serde_json::Value::Null) => Ok(false),
                Some(_) => flag(key),
            };
            let (friends, invite) = (optional("friends")?, optional("invite")?);
            Ok((friends && !public && !invite, invite && !public))
        };
        let small = |key: &str, max: u64| -> Result<Option<u8>, String> {
            match v.get(key) {
                None | Some(serde_json::Value::Null) => Ok(None),
                Some(x) => match x.as_u64() {
                    Some(n) if n <= max => Ok(Some(n as u8)),
                    _ => Err(format!("{kind}: `{key}` must be a number from 0 to {max}")),
                },
            }
        };
        Ok(match kind {
            ROOM_CREATE if v.get("kind").is_some_and(|k| !k.is_null()) => {
                match v.get("kind").and_then(|k| k.as_str()) {
                    Some(TWOS) => RoomRequest::CreateTwos,
                    _ => return Err(format!("{kind}: unknown `kind`")),
                }
            }
            ROOM_CREATE => {
                let public = match v.get("public") {
                    None | Some(serde_json::Value::Null) => true,
                    Some(_) => flag("public")?,
                };
                let (friends, invite) = unlisted(public)?;
                RoomRequest::Create {
                    public,
                    friends,
                    invite,
                    ruleset: match v.get("ruleset") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(c) => Some(
                            c.as_str()
                                .and_then(crate::rules::parse_ruleset_code)
                                .ok_or_else(|| format!("{kind}: `ruleset` is not a ruleset code"))?,
                        ),
                    },
                    remembered: match v.get("remembered") {
                        None | Some(serde_json::Value::Null) => false,
                        Some(_) => flag("remembered")?,
                    },
                }
            }
            ROOM_JOIN => RoomRequest::Join {
                code: v
                    .get("code")
                    .and_then(|c| c.as_str())
                    .filter(|c| c.len() <= 32)
                    .ok_or_else(|| format!("{kind}: `code` must be a string"))?
                    .to_string(),
            },
            ROOM_LEAVE => RoomRequest::Leave,
            ROOM_SLOT => {
                let slot = small("slot", ROOM_SLOTS as u64)?
                    .filter(|s| *s >= 1)
                    .ok_or_else(|| format!("{kind}: `slot` must be 1 to {ROOM_SLOTS}"))?;
                RoomRequest::Slot { slot, open: flag("open")? }
            }
            ROOM_TEAMS => RoomRequest::Teams {
                on: flag("on")?,
                colors: match v.get("colors") {
                    None | Some(serde_json::Value::Null) => false,
                    Some(_) => flag("colors")?,
                },
                random: match v.get("random") {
                    None | Some(serde_json::Value::Null) => false,
                    Some(_) => flag("random")?,
                },
            },
            ROOM_PUBLIC => {
                let public = flag("public")?;
                let (friends, invite) = unlisted(public)?;
                RoomRequest::Public { public, friends, invite }
            }
            ROOM_READY => RoomRequest::Ready {
                ready: flag("ready")?,
                character: small("character", 255)?,
                costume: small("costume", 255)?,
                // Only for drawing: anything else is as no skin.
                skin: v.get("skin").and_then(|s| s.as_str()).filter(|s| valid_skin(s)).map(str::to_owned),
                stocks: match small("stocks", crate::rules::MAX_PICKED_STOCKS as u64)? {
                    Some(0) => return Err(format!("{kind}: `stocks` must be 1 to {}", crate::rules::MAX_PICKED_STOCKS)),
                    n => n,
                },
                hp: match v.get("hp") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(h) => Some(
                        h.as_u64()
                            .filter(|h| (1..=crate::rules::MAX_PICKED_HP as u64).contains(h))
                            .ok_or_else(|| format!("{kind}: `hp` must be 1 to {}", crate::rules::MAX_PICKED_HP))?
                            as u16,
                    ),
                },
            },
            ROOM_TEAM => RoomRequest::Team {
                team: small("team", (TEAM_COUNT - 1) as u64)?.ok_or_else(|| format!("{kind}: `team` is missing"))?,
            },
            ROOM_BACK => RoomRequest::Back {
                pickers: small("pickers", 0x0F)?,
                wins: match v.get("wins") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(w) => {
                        let bad = || format!("{kind}: `wins` must be {ROOM_SLOTS} numbers from 0 to 255");
                        let a = w.as_array().filter(|a| a.len() == ROOM_SLOTS).ok_or_else(bad)?;
                        let mut out = [0u8; ROOM_SLOTS];
                        for (o, n) in out.iter_mut().zip(a) {
                            *o = n.as_u64().filter(|n| *n <= 255).ok_or_else(bad)? as u8;
                        }
                        Some(out)
                    }
                },
            },
            ROOM_SIT_OUT => {
                let slot = small("slot", ROOM_SLOTS as u64)?
                    .filter(|s| *s >= 1)
                    .ok_or_else(|| format!("{kind}: `slot` must be 1 to {ROOM_SLOTS}"))?;
                RoomRequest::SitOut { slot, sit_out: flag("sitOut")? }
            }
            ROOM_RESULTS => RoomRequest::Results { on: flag("on")? },
            ROOM_WATCH => {
                let opt = |key: &str| match v.get(key) {
                    None | Some(serde_json::Value::Null) => Ok(None),
                    Some(_) => flag(key).map(Some),
                };
                RoomRequest::Watch { want: opt("want")?, watching: opt("watching")? }
            }
            ROOM_RULES => {
                let raw = v.get("rules").ok_or_else(|| format!("{kind}: `rules` is missing"))?;
                let mut rules: crate::rules::MatchRules =
                    serde_json::from_value(raw.clone()).map_err(|e| format!("{kind}: {e}"))?;
                rules.normalize();
                rules.validate().map_err(|e| format!("{kind}: {e}"))?;
                RoomRequest::Rules { rules }
            }
            ROOM_FORMAT => {
                let mut f: RoomFormat = serde_json::from_value(v.clone()).map_err(|e| format!("{kind}: {e}"))?;
                f.kind = None;
                if f.strikes.len() > crate::rules::MAX_STRIKE_TURNS || f.strikes.contains(&0) {
                    return Err(format!("{kind}: bad `strikes`"));
                }
                if f.bans > crate::rules::MAX_BANS {
                    return Err(format!("{kind}: `bans` must be 0 to {}", crate::rules::MAX_BANS));
                }
                RoomRequest::Format(f)
            }
            ROOM_BEST_OF => RoomRequest::BestOf {
                best_of: small("bestOf", 7)?
                    .filter(|b| [0, 3, 5, 7].contains(b))
                    .ok_or_else(|| format!("{kind}: `bestOf` must be 0, 3, 5 or 7"))?,
            },
            ROOM_STEP => {
                let game = v
                    .get("game")
                    .and_then(|g| g.as_u64())
                    .filter(|g| (1..=99).contains(g))
                    .ok_or_else(|| format!("{kind}: `game` must be 1 to 99"))? as u32;
                let bad = || format!("{kind}: `actions` must be two lists of stage ids");
                let lists = v.get("actions").and_then(|a| a.as_array()).filter(|a| a.len() == 2).ok_or_else(bad)?;
                let mut actions: [Vec<u8>; 2] = Default::default();
                for (side, list) in lists.iter().enumerate() {
                    let list = list.as_array().filter(|l| l.len() <= STEP_ACTIONS_MAX).ok_or_else(bad)?;
                    for k in list {
                        let k = k.as_u64().filter(|k| (1..=0xFF).contains(k)).ok_or_else(bad)?;
                        actions[side].push(k as u8);
                    }
                }
                let match_started = match v.get("matchStarted") {
                    None => false,
                    Some(b) => b.as_bool().ok_or_else(|| format!("{kind}: `matchStarted` must be true or false"))?,
                };
                RoomRequest::Step { game, actions, match_started }
            }
            ROOM_RESULT => {
                let game = v
                    .get("game")
                    .and_then(|g| g.as_u64())
                    .filter(|g| (1..=99).contains(g))
                    .ok_or_else(|| format!("{kind}: `game` must be 1 to 99"))? as u32;
                let winner_side = small("winnerSide", SIDE_DRAW as u64)?
                    .filter(|s| *s <= 1 || *s == SIDE_DRAW || *s == SIDE_VOID)
                    .ok_or_else(|| format!("{kind}: `winnerSide` must be 0, 1, {SIDE_DRAW} or {SIDE_VOID}"))?;
                let stage = v
                    .get("stage")
                    .and_then(|s| s.as_u64())
                    .filter(|s| *s <= 0xFF)
                    .ok_or_else(|| format!("{kind}: `stage` must be a stage id"))? as u16;
                RoomRequest::Result { game, winner_side, stage }
            }
            ROOM_RULESETS => RoomRequest::RulesetList,
            ROOM_STAGES => {
                let raw = v.get("stages").ok_or_else(|| format!("{kind}: `stages` is missing"))?;
                let stages: crate::rules::StageLists =
                    serde_json::from_value(raw.clone()).map_err(|e| format!("{kind}: {e}"))?;
                let mut seen = std::collections::HashSet::new();
                for s in stages.all() {
                    if s == 0 || s > crate::rules::MAX_STAGE_ID || !seen.insert(s) {
                        return Err(format!("{kind}: `stages` must list stage ids 1-255 once each"));
                    }
                }
                let stage_choice = match v.get("stageChoice") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(c) => Some(serde_json::from_value(c.clone()).map_err(|e| format!("{kind}: {e}"))?),
                };
                RoomRequest::Stages { stages, stage_choice }
            }
            ROOM_RULESET => RoomRequest::Ruleset {
                code: match v.get("code") {
                    None | Some(serde_json::Value::Null) => None,
                    Some(c) => Some(
                        c.as_str()
                            .and_then(crate::rules::parse_ruleset_code)
                            .ok_or_else(|| format!("{kind}: `code` is not a ruleset code"))?,
                    ),
                },
            },
            ROOM_SET => RoomRequest::Set {
                resume: match v.get("action").and_then(|a| a.as_str()) {
                    Some("resume") => true,
                    Some("restart") => false,
                    _ => return Err(format!("{kind}: `action` must be resume or restart")),
                },
            },
            ROOM_UNREACHABLE => {
                let match_id = v
                    .get("matchId")
                    .and_then(|m| m.as_str())
                    .filter(|m| !m.is_empty() && m.len() <= 128)
                    .ok_or_else(|| format!("{kind}: `matchId` must be a match id"))?
                    .to_string();
                let bad = || format!("{kind}: `slots` must list 1 to {} slots", ROOM_SLOTS - 1);
                let list = v
                    .get("slots")
                    .and_then(|l| l.as_array())
                    .filter(|l| (1..ROOM_SLOTS).contains(&l.len()))
                    .ok_or_else(bad)?;
                let mut slots = Vec::new();
                for x in list {
                    let n = x.as_u64().filter(|n| (1..=ROOM_SLOTS as u64).contains(n)).ok_or_else(bad)?;
                    slots.push(n as u8);
                }
                RoomRequest::Unreachable { match_id, slots }
            }
            other => return Err(format!("unknown room message {other:?}")),
        })
    }
}

/// How a room plays, from the number of players and the Teams switch: two are 1v1 whatever the
/// switch says (`docs/design/rooms.md` #12). The server counts the players who play (not sitting
/// out), or the open slots while fewer than two do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomMode {
    #[serde(rename = "1v1")]
    OneVsOne,
    Ffa,
    Teams,
}

impl RoomMode {
    pub fn of(players: usize, teams: bool) -> RoomMode {
        if players <= 2 {
            RoomMode::OneVsOne
        } else if teams {
            RoomMode::Teams
        } else {
            RoomMode::Ffa
        }
    }
}

/// Where a room is between its games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RoomStatus {
    /// Between games: on the room's CSS.
    Waiting,
    /// Everyone was ready; the members' game tickets are coming in.
    Starting,
    /// A game is being played (by at least one member who has not come back yet).
    InGame,
    /// A 2v2 party: everyone is ready, its players search the 2v2 queue together.
    Searching,
}

fn no_wins(n: &u16) -> bool {
    *n == 0
}

/// The ids of a skin (docs/design/skins-library.md §8.1): 1 to 4 parts of 12 lower-case hex digits.
pub fn valid_skin(s: &str) -> bool {
    !s.is_empty() && s.len() <= 48 && s.len() % 12 == 0 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A player on a panel, as every member sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomPlayer {
    pub display_name: String,
    pub connect_code: String,
    pub ready: bool,
    /// 0 red, 1 blue, 2 green. Meaningful with Teams on.
    pub team: u8,
    /// The lock-in, once ready (opaque to the server: the game's character and costume ids).
    pub character: Option<u8>,
    pub costume: Option<u8>,
    /// What the skin they picked is known by ([`valid_skin`]): a member whose launcher has the same one on shows
    /// it on this player's panel. `costume` is the game's own that it stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<String>,
    /// With the rules' stock control: the stock count the player picked on their panel, shown as
    /// the lock-in is (missing: none picked, or not shown yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stocks: Option<u8>,
    /// In a stamina match: the HP the player picked on their panel, shown as `stocks` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hp: Option<u16>,
    /// Still in the last game (not back on the room's CSS).
    pub in_game: bool,
    /// The games this member won in the room since they joined it, set games included (bug
    /// report #196): their panel's win stars. Written only when not 0.
    #[serde(default, skip_serializing_if = "no_wins")]
    pub wins: u16,
    /// Sits out the room's games (the panel's SIT OUT), by choice or outside a set that is on.
    #[serde(default)]
    pub sitting_out: bool,
    /// Watching the room's game in their own game (`room-watch` `watching`, 2026-10-19): the next
    /// game does not wait for them. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watching: bool,
    /// Still on the last game's results screen (`room-results`): the next game waits for them.
    /// Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub results: bool,
    /// A 2v2 party's player whose game plays the pair room ([`Hello::pair_room`]): the partner's
    /// game waits for the pair room on its CSS instead of going to the waiting room alone.
    /// Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pair_room: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSlot {
    /// 1-4, the in-game port.
    pub slot: u8,
    pub open: bool,
    pub host: bool,
    pub player: Option<RoomPlayer>,
    /// An empty slot of a doubles tournament set's room: the team of the side it is kept for
    /// (0 the first side's, slots 1-2; 1 the second's, slots 3-4), so the game shows the set's two
    /// teams before all four are in. Written only then; older games ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u8>,
}

/// `room-state`, server → every member after every change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    #[serde(rename = "type")]
    pub kind: String,
    pub code: String,
    pub public: bool,
    /// With `public: false`: friends only (listed to its players' friends). Absent from servers
    /// before 2026-11-14: false.
    #[serde(default)]
    pub friends: bool,
    /// With `public: false`: invite only (`docs/design/rooms.md` §1.5): joinable only by those
    /// who were in it and players whose launcher invite to it was accepted. Absent from servers
    /// before 2026-12-17 (and when false).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub invite: bool,
    pub teams: bool,
    /// With `teams`: every player in their team's costume (P+'s plain team battle); else P+'s
    /// rainbow team battle. Absent from servers before 2026-10-21.
    #[serde(default)]
    pub team_colors: bool,
    /// With `teams`: RANDOM, teams mm deals (when the host picks it and after each game), in the
    /// teams' costumes with `team_colors` (2026-12-01; never with it before), else in the rainbow
    /// team battle. Absent from servers before 2026-11-30.
    #[serde(default)]
    pub random_teams: bool,
    pub mode: RoomMode,
    pub status: RoomStatus,
    /// The receiving member's slot.
    pub you: u8,
    /// The host's slot.
    pub host: u8,
    pub slots: Vec<RoomSlot>,
    /// The status line for the receiving member (`docs/design/rooms.md` §3).
    pub status_text: String,
    /// The room's match rules (`docs/design/room-rules.md`): the host's, sent with every game.
    #[serde(default)]
    pub rules: crate::rules::MatchRules,
    /// The room's ruleset: a published one (its code) or custom.
    #[serde(default)]
    pub ruleset: RoomRuleset,
    /// The room's set, while its ruleset plays one (`docs/design/room-rules.md` §5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<RoomSet>,
    /// The ports (bits 0-3) that pick the next game's stage (the loser picks): the last game's
    /// loser when they play it, else one of its players drawn once a game. Absent: the players'
    /// games decide (an older mm, no report yet, or a ruleset that leaves no stage to the loser).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pickers: Option<u8>,
    /// `kind`: `twos` for a 2v2 party (2026-11-02). Absent: a room.
    #[serde(rename = "kind", default, skip_serializing_if = "Option::is_none")]
    pub room_kind: Option<String>,
    /// A 2v2 party whose two players both search now and whose games both play the pair room
    /// ([`Hello::pair_room`]): each game sends its party ticket (mode 3 naming the party's code), and
    /// the two are matched with each other only. Written only when true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pair_room: bool,
}

/// `room-format`'s fields (docs/design/special-rules.md §4).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoomFormat {
    /// The message's `type` (read and dropped).
    #[serde(rename = "type", default, skip_serializing)]
    pub kind: Option<String>,
    pub stage_choice: crate::rules::StageChoice,
    #[serde(default)]
    pub strikes: Vec<u8>,
    #[serde(default)]
    pub bans: u8,
    #[serde(default)]
    pub dsr: bool,
    #[serde(default)]
    pub alternate_stages: bool,
}

/// What a room plays, as its members see it (`room-state.ruleset`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRuleset {
    /// The published ruleset's code; `None` for P+'s default or custom rules.
    pub code: Option<String>,
    pub name: String,
    pub version: u32,
    pub by: String,
    /// Custom rules made from a published ruleset: "NorCal Weekly v3".
    pub based_on: Option<String>,
    pub best_of: u8,
    pub stage_choice: crate::rules::StageChoice,
    /// The ruleset's stages (an older mm sent none: P+'s default lists).
    #[serde(default)]
    pub stages: crate::rules::StageLists,
    /// The picks play P+'s alternate stages (`Ruleset::alternate_stages`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub alternate_stages: bool,
    /// The strike pattern, the winner's bans and DSR (2026-10-27, for the rules menu's MATCH
    /// SETUP page; absent from an older mm: none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strikes: Vec<u8>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bans: u8,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dsr: bool,
    /// Custom rules' match rules, in the room list only ([`PublicRoom::ruleset`]): with the fields
    /// above they are the whole ruleset, which the launcher shows on a click on "Custom" (a
    /// published one is looked up by its code; `room-state` has them as `rules`). Absent from an
    /// older mm, for P+ default and for a published ruleset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<crate::rules::MatchRules>,
}

fn is_zero(n: &u8) -> bool {
    *n == 0
}

/// A room's set (`room-state.set`): the score by side, side 0 being the lower slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSet {
    pub best_of: u8,
    /// The game being played or next (1-based).
    pub game: u32,
    pub score: [u8; 2],
    /// Each side's first (lowest) slot, 1-4.
    pub sides: [u8; 2],
    /// Each side's slots (1-4): one player in 1v1, a team in 2v2.
    #[serde(default)]
    pub members: [Vec<u8>; 2],
    /// A player of the set left (or the results differed): the set waits.
    pub paused: bool,
    /// The missing players' names while they are away (the set goes on when they are back).
    pub waiting_for: Option<String>,
    /// The host may restart the game (the players' results differed, everyone is here).
    pub can_resume: bool,
    /// Someone won it (the score stays until the next set starts).
    pub finished: bool,
    /// The side that won it, once finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winner: Option<u8>,
}

/// One ruleset in `ruleset-list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesetEntry {
    pub code: String,
    pub name: String,
    pub version: u32,
    pub by: String,
    pub best_of: u8,
}

/// `ruleset-list`, server → the player who asked (`room-rulesets`): their recent rulesets, newest
/// first, then their own published ones, at most [`RULESET_LIST_MAX`]; only those of the room's
/// build of the game (`Ruleset::game`) whose stages its stage select has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RulesetList {
    #[serde(rename = "type")]
    pub kind: String,
    pub rulesets: Vec<RulesetEntry>,
}

/// The game shows at most this many (the mailbox's payload).
pub const RULESET_LIST_MAX: usize = 15;

/// `room-error`, server → one member: a request was refused; nothing changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomError {
    #[serde(rename = "type")]
    pub kind: String,
    pub op: String,
    pub error: String,
}

/// `room-left`, server → a former member: it is no longer in the room (it left, or `reason`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomLeft {
    #[serde(rename = "type")]
    pub kind: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `room-start`, server → every member: send the room game ticket now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomStart {
    #[serde(rename = "type")]
    pub kind: String,
    pub code: String,
    pub match_id: String,
    /// Seconds mm waits for every member's ticket.
    pub timeout_secs: u64,
    /// The slots (1-4) that play this game; the others sit it out and send no ticket. Empty from
    /// an older mm: every member.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub players: Vec<u8>,
    /// The game's host (the session's decider): the room's host when it plays, else the
    /// earliest-joined player of the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<u8>,
    /// The ports (bits 0-3) that pick this game's stage: the last game's loser when they play,
    /// else one player of this game drawn at random. Absent: the players' own (an older mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pickers: Option<u8>,
}

/// `room-unreachable`, server → every member: the pairs of the room's game `match_id` (slots,
/// lower first) whose connect to each other timed out, as reported so far; sent when one is new.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomUnreachable {
    #[serde(rename = "type")]
    pub kind: String,
    pub code: String,
    pub match_id: String,
    pub pairs: Vec<[u8; 2]>,
}

/// `hello-resp`, server → client: the online connection is open (or `error`, then a disconnect).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelloResp {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    /// This mm takes `game-alive` ([`crate::proto::GAME_ALIVE`]): a game sends it only then (an
    /// older mm answers an unknown message with a `room-error`, which the game shows).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub game_alive: bool,
    /// Where the game code's own things go on the client's build's screens (mm's games table,
    /// `layout`): left out for a build with P+'s menu art, and Dolphin passes it on to the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    /// mm's id of the client's build (`cobalt-1.34`; mm's games table), left out for Project+:
    /// the game asks accounts for its player's rank in that game's Ranked (`/user/{uid}?game=`,
    /// docs/design/pplus-mods.md §8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    /// Characters the client's build does not play online (mm's games table, `bannedCharacters`:
    /// `gmCharacterKind`s), past those the game code refuses on every build; left out for none.
    /// Dolphin passes it on to the game (its BUILD's `bannedKinds`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub banned_characters: Vec<u8>,
}

/// A build's places on its screens, for a build whose menu art is not P+'s
/// (`docs/design/pplus-mods.md` section 3; the game code's `layout.h` says each number). Each
/// group is left out where the build's art is P+'s there.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layout {
    /// The stage select's turn line: its window's x1, y1, x2, y2 and its scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sss_line: Option<[f32; 5]>,
    /// A room's cards' name plates: P1's plate's middle, the step to the next card's, half its width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_plates: Option<[f32; 3]>,
    /// The character select's bar: the status line, the own code, the room's lines, the text size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css_bar: Option<[f32; 14]>,
    /// The room's buttons as words (RULES, PUBLIC, SIT OUT, FFA), on a character select without
    /// Brawl's online art: per button the window's x1, x2, y and the hand's left, right, top, bottom.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css_buttons: Option<[[f32; 7]; 4]>,
    /// Ranked's stage select cards, where the build's stage icons leave room for them: this
    /// player's (left) x, y, the other's (right) x, y, and their scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sss_cards: Option<[f32; 5]>,
    /// The room's own lines on the character select (the host's, the ruleset and the set): their
    /// colour (r, g, b, 0..255; white without it), 1 to have the ruleset line as a column of short
    /// lines at the bar's room play place (0: one line across), and that column's text size (0:
    /// the line's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css_text: Option<[f32; 5]>,
    /// What the build's stages can do with hazards ([`HAZARDS_PER_STAGE`] without it, P+'s), or
    /// [`HAZARDS_NONE`]: no switch, its stages always play theirs (REX, Raturdays and vBrawl, seen
    /// in matches 2026-12-08: their stages move with the hazard bit set). The rules played are
    /// held to it ([`hazards_for`]), and its game's and the launcher's switches show only what
    /// works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hazards: Option<[f32; 1]>,
    /// Where the stage select's "(X) STRIKE" (P+'s legend's pieces, drawn by the plugin while X
    /// strikes) goes: its middle x, y and the button's height, in the stage select's units. Without
    /// it, P+'s rule: over the icons on P+ v3.2's design without P+'s own legend (vBrawl), none on
    /// any other. For a stage select with no legend where that place is taken (REX Raturdays).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sss_hint: Option<[f32; 3]>,
    /// Whether the build plays auto L-cancel (1) or not (0) before a match has rules of its own:
    /// the waiting room, which plays before any ticket. Not games.json's: mm puts it in a
    /// `hello-resp` from the build's Unranked rules (on for Cobalt), so the game plays its
    /// matches' setting there too; without it the game code plays P+'s, off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_l_cancel: Option<[f32; 1]>,
    /// The hand's rects on a room's card, where the build's cards are not in P+'s row (Combo
    /// Mode's two beside each side of its grid; the game code finds where the cards are): the
    /// card (an A on another's opens, closes or kicks), its name plate (sits out) and its team
    /// flag, each x0, x1, y0, y1 from the card's place, in the card's own units. Without it,
    /// P+'s card's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_rects: Option<[[f32; 4]; 3]>,
    /// Whether the rules menu's DAMAGE GAUGE line is the MK stage clause (1; vBrawl's, the rules'
    /// `mkStageClause`) or Brawl's damage gauge (0, or without it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mk_clause: Option<[f32; 1]>,
    /// Whether the game code keeps a fighter without a Final Smash from going from a taunt to its
    /// Final Smash status (0x116) (1), or leaves the moveset be (0, or without it). Combo Mode's:
    /// its Marth's up taunt goes to 0x116 on B, Smash Ball or not. Off on every other game, whose
    /// movesets may use 0x116 as an action of their own (bug report #784: Cobalt's Sora lands
    /// through it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_smash_guard: Option<[f32; 1]>,
}

/// [`Layout::hazards`]: P+'s per-stage hazards (its stage select's Z on a stage).
pub const HAZARDS_PER_STAGE: u8 = 0;
/// [`Layout::hazards`]: no switch: every stage plays its hazards.
pub const HAZARDS_NONE: u8 = 1;

/// A layout's hazards ([`Layout::hazards`]; none: P+'s, per stage).
pub fn hazards_of(layout: Option<&Layout>) -> u8 {
    layout.and_then(|l| l.hazards).map_or(HAZARDS_PER_STAGE, |[k]| k as u8)
}

/// `rules` as a build whose hazards are `kind` plays them: with none, every stage's hazards on.
pub fn hazards_for(kind: u8, rules: &crate::rules::MatchRules) -> crate::rules::MatchRules {
    let mut r = rules.clone();
    if kind == HAZARDS_NONE {
        r.hazard_stages.clear();
        r.hazards = true;
    }
    r
}

impl Layout {
    /// Every number finite and within any screen's units.
    pub fn is_sane(&self) -> bool {
        let ok = |v: &[f32]| v.iter().all(|x| x.is_finite() && x.abs() <= 10000.0);
        self.sss_line.as_ref().map_or(true, |v| ok(v))
            && self.card_plates.as_ref().map_or(true, |v| ok(v))
            && self.css_bar.as_ref().map_or(true, |v| ok(v))
            && self.css_buttons.as_ref().map_or(true, |rows| rows.iter().all(|r| ok(r)))
            && self.sss_cards.as_ref().map_or(true, |v| ok(v))
            && self.css_text.as_ref().map_or(true, |v| ok(v) && v[..3].iter().all(|c| (0.0..=255.0).contains(c)))
            && self.hazards.map_or(true, |[k]| k == 0.0 || k == 1.0)
            && self.sss_hint.as_ref().map_or(true, |v| ok(v) && v[2] > 0.0)
            && self.auto_l_cancel.map_or(true, |[k]| k == 0.0 || k == 1.0)
            && self.card_rects.as_ref().map_or(true, |rows| rows.iter().all(|r| ok(r) && r[0] < r[1] && r[2] < r[3]))
            && self.mk_clause.map_or(true, |[k]| k == 0.0 || k == 1.0)
            && self.final_smash_guard.map_or(true, |[k]| k == 0.0 || k == 1.0)
    }
}

/// `emissary-update`, server → client: a running EmissaryRecomp is older than its latest release
/// (`version`, its tag: `v0.7.2`). Sent on the online connection after `hello-resp` and when a
/// release comes out while it runs; the game shows "Update Available" and tells the launcher
/// (game-status.json `emissaryUpdate`). Only to `engine: emissary` connections; games that don't
/// know it ignore it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmissaryUpdate {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: String,
}

/// One public room in the launcher's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicRoom {
    pub code: String,
    pub host: String,
    /// Players in the room.
    pub players: usize,
    /// Open slots (players + empty open slots): the most players the room takes.
    pub open_slots: usize,
    pub mode: RoomMode,
    /// `starting` is listed as `in-game`.
    pub status: RoomStatus,
    /// Every player's display name, by slot.
    pub names: Vec<String>,
    /// Every player's account, by slot (as `names`); absent from an older mm.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uids: Vec<String>,
    /// Every player's flag code, by slot (as `names`), when they show it beside their name; null
    /// for one who doesn't. Only accounts fills it in (`GET /v1/rooms`); mm never sends it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub countries: Vec<Option<String>>,
    /// Every player's primary main (character key), by slot (as `names`), when they show it beside
    /// their name; null for one who doesn't. Only accounts fills it in, as `countries`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mains: Vec<Option<String>>,
    /// Every player's custom main icon (`crate::badges`), by slot (as `names`); null for one
    /// without. Only accounts fills it in, as `countries`, and only when someone has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub main_icons: Vec<Option<String>>,
    /// Each main icon's hover text, by slot (as `main_icons`); absent when no main icon has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub main_icon_labels: Vec<Option<String>>,
    /// Every player's badges for the room list ([`crate::badges::Place::Rooms`]), by slot (as
    /// `names`). Only accounts fills it in, as `countries`, and only when someone has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<Vec<crate::badges::NameBadge>>,
    /// Who plays on a real Wii, by slot (as `names`); absent when nobody does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wii: Vec<bool>,
    /// An open slot is empty, so the room can be joined (also during a game).
    pub joinable: bool,
    /// What the room plays (its ruleset's code, name and set), for the room list.
    #[serde(default)]
    pub ruleset: RoomRuleset,
    /// The name its host gave it (`users.room_name`, `docs/design/rooms.md` §1.4); `None`: the
    /// launcher shows "alice's room". Absent from an older mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A friends-only room (`docs/design/friends.md`): listed only to the friends of its players
    /// ([`MmStatus::friend_rooms`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub friends: bool,
    /// The build of the game the room plays, when it is not P+ (`docs/design/pplus-mods.md` §3):
    /// its id in mm's games table (`cobalt-1.34`) and its name. Only players of that build can
    /// join. Absent for P+ and from an older mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_name: Option<String>,
}

/// What mm publishes for the launcher (`GET /status` on mm's local status listener, served to
/// launchers by accounts as `GET /v1/rooms`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MmStatus {
    /// Players whose game is running and logged in: distinct accounts with an online connection.
    pub online: usize,
    /// Public rooms: joinable first, then waiting before in game, then fuller first.
    pub rooms: Vec<PublicRoom>,
    /// Players searching Unranked and Ranked (the launcher's Play buttons). Absent from an older
    /// mm: zero.
    #[serde(default)]
    pub queues: QueueCounts,
    /// Players in an Unranked and a Ranked match (from the pairing until their game leaves the
    /// online CSS, as long as the opponent is still there), shown with the queues. Absent from an
    /// older mm: zero.
    #[serde(default)]
    pub playing: QueueCounts,
    /// RFC 3339 time of the snapshot.
    pub updated_at: String,
    /// Public Brawl Mods rooms (`docs/design/brawl-mods.md` §5), for the launcher's Brawl Mods
    /// tab: fuller first. Absent from an older mm: none.
    #[serde(default)]
    pub mod_rooms: Vec<crate::mods::PublicModRoom>,
    /// Every Brawl Mods room, private and full ones too. Internal: accounts looks a room up by its
    /// exact code (`GET /v1/mod-rooms/{code}`: which game a code needs) and never lists it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mod_room_index: Vec<crate::mods::PublicModRoom>,
    /// The rooms kept for tournaments' sets ([`TournamentRoomSpec`]). Internal: accounts brings
    /// each set in line with its room and never serves this to launchers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tournament_rooms: Vec<TournamentRoomStatus>,
    /// The Other Games rooms open for tournaments' sets ([`TournamentModRoomSpec`]). Internal too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tournament_mod_rooms: Vec<TournamentModRoomStatus>,
    /// Every room player's room, public and private rooms alike. Internal: accounts reads it to
    /// check and address launcher invites (`docs/social-protocol.md`) and never serves it to
    /// launchers (`GET /v1/rooms` sends only the fields above).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<RoomMember>,
    /// The live games spectators can watch (`docs/spectate-protocol.md` §2), newest first.
    /// accounts serves them as `GET /v1/live`, never with `/v1/rooms`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub live: Vec<crate::spectate::LiveEntry>,
    /// Every Brawl Mods room player's room. Internal, as [`MmStatus::members`]: accounts reads it
    /// for [`MmStatus::your_room`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mod_members: Vec<ModRoomMember>,
    /// The room the asking player is in (P+ or Brawl Mods, public or private), so their launcher
    /// pins it and lets its host name it. Only accounts fills it in, per launcher, from
    /// [`MmStatus::members`] and [`MmStatus::mod_members`]; mm never sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub your_room: Option<YourRoom>,
    /// Friends-only rooms (`docs/design/friends.md`), in [`MmStatus::rooms`]' order. Internal:
    /// accounts adds to a launcher's `rooms` the ones a friend of the caller plays in, and never
    /// serves this list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub friend_rooms: Vec<PublicRoom>,
    /// How long a search waits now ([`QueueEta`]). Only accounts fills it in (`GET /v1/rooms`),
    /// from `queue_searches`; mm never sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_eta: Option<QueueEta>,
    /// The queues and the players in matches per game, by the build's id in mm's games table
    /// (`pplus` for Project+): Home's game chips show a game's own counts (docs/design/every-game.md).
    /// A search of several games is in each one's, so these can add up to more than `queues`.
    /// Absent from an older mm.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub by_game: std::collections::BTreeMap<String, GameCounts>,
    /// The modes each game of mm's games table plays now (`ranked`, `unranked`, `direct`, `teams`,
    /// `twos`), by its id (`pplus` for Project+): the table's `modes` are each game's switch, and
    /// the launcher shows only these (docs/design/every-game.md). Absent from an older mm.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub game_modes: std::collections::BTreeMap<String, Vec<String>>,
    /// The players searching Unranked, Ranked or 2v2. Internal, as [`MmStatus::members`]: accounts
    /// tells each launcher its own player's search (`queue` on the social stream) and never
    /// serves the list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub searching: Vec<QueueSearcher>,
    /// The Direct, Unranked, Ranked and 2v2 matches under way (from the pairing until a player
    /// searches again or their game leaves the online CSS). Internal, as [`MmStatus::searching`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched: Vec<QueueMatch>,
    /// The accounts whose game online is on a real Wii (their `hello` says `platform: wii`). Internal, as
    /// [`MmStatus::members`]: accounts tells each launcher whether its own player is one (`wii` on the social stream).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_wii: Vec<String>,
    /// Ranked's rating band as mm runs it (`MM_RANKED_BAND*`). Internal: accounts pairs the launchers' searches of
    /// several games by it (`accounts/src/search.rs`) and never serves it. Absent from an older mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranked_band: Option<RankedBand>,
}

/// [`MmStatus::ranked_band`]: the largest rating gap of a Ranked pair at first, widened by `step` for every
/// `step_secs` the longer-waiting of the two has waited.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedBand {
    pub band: f64,
    pub step: f64,
    pub step_secs: f64,
}

impl Default for RankedBand {
    /// mm's defaults.
    fn default() -> Self {
        RankedBand { band: 150.0, step: 50.0, step_secs: 10.0 }
    }
}

/// [`MmStatus::queue_eta`]: per queue, the median wait in seconds of the current UTC hour of the
/// day over the last 14 days, of the searches from the player's part of the world (everyone's,
/// `pp-admin stats`' ETA, while that is not known); `None` ("10+ min") when most of them gave up,
/// the median is 10 minutes or more, or there are under 5.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueEta {
    pub unranked: Option<u32>,
    pub ranked: Option<u32>,
}

/// A player as [`QueueSearcher`] and [`QueueMatch`] name them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueuePlayer {
    /// The player's account (hyphenated lowercase UUID).
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// They play on a real Wii (`hello` and tickets say `platform: wii`): their opponent's launcher shows it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wii: bool,
}

/// One player searching, for [`MmStatus::searching`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSearcher {
    /// The player's account (hyphenated lowercase UUID).
    pub uid: String,
    /// `unranked`, `ranked` or `twos`.
    pub mode: String,
    /// RFC 3339: when the player's current ticket came.
    pub since: String,
    /// 2v2: the other player of the party searching with them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partner: Option<QueuePlayer>,
    /// The ticket's game: mm's id of its build, `pplus` for Project+ (accounts pairs a launcher search with a
    /// player waiting in one of its games; docs/design/every-game.md §6).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub game: String,
    /// The player is held for a launcher search's partner (a reserved pair): not paired with another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// One player of a [`QueueMatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueMatchPlayer {
    #[serde(flatten)]
    pub player: QueuePlayer,
    /// Games won in the set so far (from its stream; 0 before its first game's end).
    pub wins: u32,
    /// The player's team in the latest game streamed (2v2); `None` before one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<u32>,
    /// 2v2: the players who queued together share a number; 0 searched alone (and in the other
    /// modes).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pair: u8,
}

/// One match under way, for [`MmStatus::matched`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueMatch {
    /// `direct`, `unranked`, `ranked` or `twos`.
    pub mode: String,
    pub players: Vec<QueueMatchPlayer>,
    /// The game number the players see (the latest one streamed; 1 before one).
    pub game: u32,
    /// The match's stream in `GET /v1/live`, when it is listed there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live_id: Option<String>,
}

/// The longest room name, in characters (`users.room_name`'s check).
pub const MAX_ROOM_NAME_LEN: usize = 32;

/// A room name as typed, made what is stored: spaces at the ends dropped and runs of them made
/// one; empty is `None` (no name: "alice's room"). Control characters, and invisible ones that
/// reorder or hide text, are refused, as are names over [`MAX_ROOM_NAME_LEN`].
pub fn clean_room_name(typed: &str) -> Result<Option<String>, &'static str> {
    let name = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Ok(None);
    }
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
    };
    if name.chars().any(hidden) {
        return Err("Room names can't have that character.");
    }
    if name.chars().count() > MAX_ROOM_NAME_LEN {
        return Err("Room names are at most 32 characters.");
    }
    Ok(Some(name))
}

/// One Brawl Mods room player's room, for [`MmStatus::mod_members`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModRoomMember {
    /// The player's account (hyphenated lowercase UUID).
    pub uid: String,
    pub code: String,
    /// The player hosts the room.
    pub host: bool,
    pub name: Option<String>,
}

/// Which kind of room [`YourRoom`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoomKind {
    /// A P+ room (`rooms.rs`).
    Pplus,
    /// A Brawl Mods (Other Games) room (`mod_rooms.rs`).
    Mods,
    /// A 2v2 party (`rooms.rs`, kind `twos`): the launcher's envelope invites to it.
    Twos,
}

/// [`MmStatus::your_room`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YourRoom {
    pub kind: RoomKind,
    pub code: String,
    /// The player hosts it: only the host names it.
    pub host: bool,
    /// Its name; `None`: none given.
    pub name: Option<String>,
}

/// A count per queue, for [`MmStatus::queues`] and [`MmStatus::playing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueCounts {
    pub unranked: usize,
    pub ranked: usize,
    /// The 2v2 queue (2026-11-02). Absent from an older mm: zero.
    #[serde(default)]
    pub twos: usize,
}

/// One game's searches and players in matches ([`MmStatus::by_game`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GameCounts {
    pub queues: QueueCounts,
    pub playing: QueueCounts,
}

/// One room player's room, for [`MmStatus::members`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMember {
    /// The player's account (hyphenated lowercase UUID).
    pub uid: String,
    pub code: String,
    pub players: usize,
    pub open_slots: usize,
    pub mode: RoomMode,
    /// `starting` is listed as `in-game`, as in [`PublicRoom`].
    pub status: RoomStatus,
    /// An open slot is empty.
    pub joinable: bool,
    /// The player hosts the room. Absent from an older mm: false.
    #[serde(default)]
    pub host: bool,
    /// The room's name ([`PublicRoom::name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A 2v2 party, not a room (2026-11-02).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub twos: bool,
}

/// A room accounts asks mm to keep for a tournament's set that is called
/// (`docs/design/tournaments.md` §10.1; `PUT /tournament-rooms` on mm's status listener, the whole
/// list each time). mm keeps it while it is empty, gives it an ordinary room code and lets only
/// `sides`' accounts take its playing slots. A room no longer asked for is over: empty it closes,
/// with players in it nothing starts in it until they leave, and it is the room of the next set
/// asked for with the same players.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentRoomSpec {
    /// `<tournament code>/<event>/<set>`.
    pub key: String,
    /// Each side's accounts: one each, or two each (a doubles event).
    pub sides: [Vec<uuid::Uuid>; 2],
    /// The build of the game the event is played in, as rooms name it (`Room::game`, the games
    /// table's ids; empty: P+). Only players whose game is that build join it.
    #[serde(default)]
    pub game: String,
    /// What it plays when it is made: the event's ruleset (of `game`); none: that game's default
    /// with its match rules. Its host may change the rules as in any room.
    #[serde(default)]
    pub ruleset: Option<crate::rules::Ruleset>,
    /// The set's length, whatever the ruleset's or the host's: 1, 3, 5, 7 or 9.
    pub best_of: u8,
    /// Nothing starts in it (the stream, a dispute).
    #[serde(default)]
    pub held: bool,
    /// What holds it is its players' disagreement about a game, which staff decide.
    #[serde(default)]
    pub disputed: bool,
    /// The games each side has as the tournament counts them (a game the players reported, staff's
    /// word): the room's set goes on from there.
    #[serde(default)]
    pub score: [u8; 2],
    /// The side that won the last of those games, when the tournament knows: the next game's bans
    /// and pick are the winner's and the loser's. None with games in `score` (staff entered a
    /// score without its order): the next game is struck from the start, as game 1 is.
    #[serde(default)]
    pub last_winner: Option<u8>,
    /// The stage each side last won on, where the tournament knows ("no stage you won on").
    #[serde(default)]
    pub won_on: [Option<u16>; 2],
    /// How many of the room's [`TournamentRoomStatus::games`] `score` knows of: a room that has
    /// counted a game since keeps its own count until the tournament has seen it (so a score sent
    /// just before a game ended does not undo that game). None: `score` is taken as it is.
    #[serde(default)]
    pub counted: Option<u32>,
    /// The code the set's room had when accounts last looked: a room made again (mm crashed, and
    /// with it went its rooms) takes the same one, so the players' games find it by themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// An Other Games room a tournament's set may be played in (`docs/design/tournaments.md` §19;
/// `PUT /tournament-mod-rooms` on mm's status listener, the whole list each time). mm makes no
/// room for it: a room is its host's running game. It lets one of `players` open the set's room
/// (`mods-create {tournament: key}`), and only `players` and `staff` join it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentModRoomSpec {
    /// `<tournament code>/<event>/<set>`.
    pub key: String,
    /// The set's players, both sides.
    pub players: Vec<uuid::Uuid>,
    /// The tournament's staff: they may come into the room (to watch, as a third player).
    #[serde(default)]
    pub staff: Vec<uuid::Uuid>,
    /// The event's game: the room's host has to have its disc and its launcher file. The card is
    /// the host's.
    pub build: crate::mods::Build,
    /// The names of the event's codes: the room's host runs exactly these.
    #[serde(default)]
    pub codes: Vec<String>,
}

/// A tournament set's Other Games room as mm has it, for accounts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentModRoomStatus {
    pub key: String,
    pub code: String,
    /// The accounts in the room.
    pub here: Vec<uuid::Uuid>,
    /// What its host plays (its card's root is the host's own).
    pub build: crate::mods::Build,
}

/// A game a tournament set's room counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentGame {
    /// The side that won it.
    pub winner: u8,
    /// Its stage (none: lost by leaving it).
    #[serde(default)]
    pub stage: Option<u16>,
    /// Each side's characters, in its players' order; empty where one is not known.
    #[serde(default)]
    pub characters: [Vec<u8>; 2],
}

/// A tournament set's room as mm has it, for accounts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentRoomStatus {
    pub key: String,
    /// The room's code: what the launcher hands the game.
    pub code: String,
    /// The accounts in the room.
    pub here: Vec<uuid::Uuid>,
    /// The ones locked in.
    pub ready: Vec<uuid::Uuid>,
    /// Seconds since each one last did anything in the room.
    pub idle: Vec<(uuid::Uuid, u64)>,
    /// On its character select, between games.
    pub waiting: bool,
    /// A game is starting: its players' games are connecting.
    pub starting: bool,
    /// In a game that is not counted or quit yet.
    pub playing: bool,
    /// The games each side has in the room's set.
    pub wins: [u8; 2],
    /// The games the room itself counted since it was made, in order (its players' results, a
    /// player who left a match): only ever more, whatever [`TournamentRoomSpec::score`] said.
    pub games: Vec<TournamentGame>,
    /// The stage of the game last quit in it (everyone said so), while no game was counted since.
    pub quit_stage: Option<u16>,
    /// Its host changed the rules.
    pub altered: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A room's rules as a build's stages can play hazards (Layout::hazards, 2026-12-08).
    #[test]
    fn rules_are_held_to_what_the_builds_stages_do_with_hazards() {
        let r = crate::rules::MatchRules { hazards: false, hazard_stages: vec![7], ..Default::default() };
        assert_eq!(hazards_for(HAZARDS_PER_STAGE, &r), r);
        let none = hazards_for(HAZARDS_NONE, &r);
        assert!(none.hazards && none.hazard_stages.is_empty());
        let l = Layout { hazards: Some([1.0]), ..Default::default() };
        assert_eq!((hazards_of(Some(&l)), hazards_of(None)), (HAZARDS_NONE, HAZARDS_PER_STAGE));
    }

    #[test]
    fn room_names_are_cleaned() {
        assert_eq!(clean_room_name("  friday   doubles "), Ok(Some("friday doubles".into())));
        assert_eq!(clean_room_name("   "), Ok(None));
        assert_eq!(clean_room_name(""), Ok(None));
        assert_eq!(clean_room_name("Marth dittos only ⚔"), Ok(Some("Marth dittos only ⚔".into())));
        assert_eq!(clean_room_name(&"x".repeat(32)), Ok(Some("x".repeat(32))));
        assert!(clean_room_name(&"x".repeat(33)).is_err());
        assert!(clean_room_name("evil\u{202E}name").is_err());
        assert!(clean_room_name("bell\u{7}").is_err());
    }

    #[test]
    fn room_codes() {
        assert_eq!(parse_room_code("kfqb").as_deref(), Some("KFQB"));
        assert_eq!(parse_room_code(" KFQB ").as_deref(), Some("KFQB"));
        assert_eq!(parse_room_code("ＫＦＱＢ").as_deref(), Some("KFQB"));
        // Typed to join, an O or a 0 is a Q (bug report #643); a name like BOBS is still no code.
        assert_eq!(parse_room_code("SKON"), None);
        assert_eq!(parse_typed_room_code("SKON").as_deref(), Some("SKQN"));
        assert_eq!(parse_typed_room_code("sk0n").as_deref(), Some("SKQN"));
        assert_eq!(parse_typed_room_code("ＳＫＯＮ").as_deref(), Some("SKQN"));
        assert_eq!(parse_typed_room_code("SKAN"), None);
        assert_eq!(decode_room_search_code(b"SKON\0\0").as_deref(), Some("SKQN"));
        for bad in ["", "KFQ", "KFQBB", "KAQB", "KYQB", "KF#B", "KF B", "1234"] {
            assert_eq!(parse_room_code(bad), None, "{bad:?}");
        }
        let fullwidth = crate::codes::encode_search_code_fullwidth("KFQB");
        assert_eq!(decode_room_search_code(&fullwidth).as_deref(), Some("KFQB"));
        assert_eq!(decode_room_search_code(b"kfqb\0\0").as_deref(), Some("KFQB"));
        assert_eq!(decode_room_search_code(b""), None);
        assert_eq!(decode_room_search_code(&[0x82]), None);
        let mut rng = rand::thread_rng();
        for _ in 0..200 {
            assert!(parse_room_code(&random_room_code(&mut rng)).is_some());
        }
    }

    #[test]
    fn requests_parse_and_round_trip() {
        let cases = [
            RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false },
            RoomRequest::Create {
                public: false,
                friends: false,
                invite: false,
                ruleset: Some("BCDFGH".into()),
                remembered: false,
            },
            RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: true },
            RoomRequest::Create { public: false, friends: true, invite: false, ruleset: None, remembered: false },
            RoomRequest::Create {
                public: false,
                friends: false,
                invite: true,
                ruleset: Some("BCDFGH".into()),
                remembered: false,
            },
            RoomRequest::Ruleset { code: Some("BCDFGH".into()) },
            RoomRequest::Ruleset { code: None },
            RoomRequest::Set { resume: true },
            RoomRequest::Result { game: 2, winner_side: 1, stage: 0x21 },
            RoomRequest::Result { game: 1, winner_side: SIDE_VOID, stage: 0x2E },
            RoomRequest::Step { game: 1, actions: [vec![0x01], vec![0x02, 0x21]], match_started: false },
            RoomRequest::Step { game: 3, actions: [vec![], vec![]], match_started: true },
            RoomRequest::BestOf { best_of: 5 },
            RoomRequest::BestOf { best_of: 0 },
            RoomRequest::Stages {
                stages: crate::rules::StageLists { starters: vec![1, 2], counterpicks: vec![0x2A] },
                stage_choice: Some(crate::rules::StageChoice::LoserPicksList),
            },
            RoomRequest::Stages { stages: crate::rules::StageLists::default(), stage_choice: None },
            RoomRequest::Format(RoomFormat {
                kind: None,
                stage_choice: crate::rules::StageChoice::Strike,
                strikes: vec![1, 2, 1],
                bans: 2,
                dsr: true,
                alternate_stages: true,
            }),
            RoomRequest::Format(RoomFormat::default()),
            RoomRequest::RulesetList,
            RoomRequest::Unreachable { match_id: "mode.room-KFQB-1".into(), slots: vec![4] },
            RoomRequest::Unreachable { match_id: "mode.room-KFQB-1".into(), slots: vec![1, 2, 3] },
            RoomRequest::Join { code: "KFQB".into() },
            RoomRequest::Leave,
            RoomRequest::Slot { slot: 3, open: true },
            RoomRequest::Teams { on: true, colors: false, random: false },
            RoomRequest::Teams { on: true, colors: true, random: false },
            RoomRequest::Teams { on: true, colors: false, random: true },
            RoomRequest::Teams { on: true, colors: true, random: true },
            RoomRequest::Public { public: false, friends: false, invite: false },
            RoomRequest::Public { public: false, friends: true, invite: false },
            RoomRequest::Public { public: false, friends: false, invite: true },
            RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: None, hp: None },
            RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: Some(2), hp: None },
            RoomRequest::Ready { ready: true, character: Some(12), costume: Some(3), skin: None, stocks: None, hp: Some(250) },
            RoomRequest::Ready { ready: false, character: None, costume: None, skin: None, stocks: None, hp: None },
            RoomRequest::Team { team: 2 },
            RoomRequest::Back { pickers: None, wins: None },
            RoomRequest::Back { pickers: Some(2), wins: None },
            RoomRequest::Back { pickers: Some(1), wins: Some([0, 3, 0, 0]) },
            RoomRequest::Back { pickers: None, wins: Some([1, 1, 2, 0]) },
            RoomRequest::SitOut { slot: 3, sit_out: true },
            RoomRequest::SitOut { slot: 1, sit_out: false },
            RoomRequest::Watch { want: Some(true), watching: None },
            RoomRequest::Watch { want: Some(false), watching: Some(false) },
            RoomRequest::Watch { want: None, watching: Some(true) },
            RoomRequest::Results { on: true },
            RoomRequest::Results { on: false },
            RoomRequest::Ready { ready: false, character: Some(7), costume: Some(1), skin: None, stocks: None, hp: None },
            RoomRequest::Rules { rules: crate::rules::MatchRules::default() },
            RoomRequest::Rules {
                rules: crate::rules::MatchRules {
                    stocks: 3,
                    auto_l_cancel: true,
                    pause: crate::rules::Pause::Hold,
                    ..Default::default()
                },
            },
        ];
        for c in cases {
            let v = c.to_json();
            assert_eq!(RoomRequest::parse(v["type"].as_str().unwrap(), &v).unwrap(), c);
        }
        assert_eq!(
            RoomRequest::parse(ROOM_CREATE, &json!({})).unwrap(),
            RoomRequest::Create { public: true, friends: false, invite: false, ruleset: None, remembered: false }
        );
        // Public wins over both, invite only over friends only, as in `room-public`.
        for (sent, friends, invite) in [
            (json!({"public": true, "friends": true, "invite": true}), false, false),
            (json!({"friends": true}), false, false),
            (json!({"public": false, "friends": true, "invite": true}), false, true),
        ] {
            let RoomRequest::Create { friends: f, invite: i, .. } = RoomRequest::parse(ROOM_CREATE, &sent).unwrap() else {
                panic!()
            };
            assert_eq!((f, i), (friends, invite), "{sent}");
        }
        // A game from before 2026-10-21: the rainbow team battle.
        assert_eq!(
            RoomRequest::parse(ROOM_TEAMS, &json!({"on": true})).unwrap(),
            RoomRequest::Teams { on: true, colors: false, random: false }
        );
    }

    #[test]
    fn bad_requests_are_errors() {
        let bad = [
            (ROOM_CREATE, json!({"public": false, "friends": "yes"})),
            (ROOM_CREATE, json!({"public": false, "invite": 1})),
            (ROOM_SLOT, json!({"slot": 0, "open": true})),
            (ROOM_SLOT, json!({"slot": 5, "open": true})),
            (ROOM_SLOT, json!({"slot": 2})),
            (ROOM_SLOT, json!({"slot": "2", "open": true})),
            (ROOM_TEAMS, json!({"on": "yes"})),
            (ROOM_TEAMS, json!({"on": true, "colors": 1})),
            (ROOM_TEAMS, json!({"on": true, "random": "yes"})),
            (ROOM_SIT_OUT, json!({"slot": 0, "sitOut": true})),
            (ROOM_SIT_OUT, json!({"slot": 2})),
            (ROOM_BACK, json!({"pickers": 16})),
            (ROOM_BACK, json!({"wins": [1, 0, 0]})),
            (ROOM_BACK, json!({"wins": [1, 0, 0, 256]})),
            (ROOM_BACK, json!({"wins": [1, 0, -1, 0]})),
            (ROOM_BACK, json!({"wins": 2})),
            (ROOM_RULES, json!({})),
            (ROOM_RULES, json!({"rules": {"stocks": 0}})),
            (ROOM_RULES, json!({"rules": {"stonks": 4}})),
            (ROOM_RULES, json!({"rules": "stock"})),
            (ROOM_RULESET, json!({"code": "KFQB"})),
            (ROOM_RULESET, json!({"code": 7})),
            (ROOM_CREATE, json!({"ruleset": "AEIOUY"})),
            (ROOM_RESULT, json!({"game": 0, "winnerSide": 0, "stage": 1})),
            (ROOM_RESULT, json!({"game": 1, "winnerSide": 2, "stage": 1})),
            (ROOM_RESULT, json!({"game": 1, "winnerSide": 252, "stage": 1})),
            (ROOM_SET, json!({"action": "pause"})),
            (ROOM_STEP, json!({"game": 1, "actions": [[1]]})),
            (ROOM_BEST_OF, json!({"bestOf": 1})),
            (ROOM_BEST_OF, json!({"bestOf": 9})),
            (ROOM_BEST_OF, json!({})),
            (ROOM_STAGES, json!({})),
            (ROOM_STAGES, json!({"stages": {"starters": [0]}})),
            (ROOM_STAGES, json!({"stages": {"starters": [1], "counterpicks": [1]}})),
            (ROOM_STAGES, json!({"stages": {"starters": [1], "bans": []}})),
            (ROOM_STAGES, json!({"stages": {"starters": [1]}, "stageChoice": "pick"})),
            (ROOM_STEP, json!({"game": 1, "actions": [[0], []]})),
            (ROOM_STEP, json!({"game": 1, "actions": [[256], []]})),
            (ROOM_STEP, json!({"game": 0, "actions": [[], []]})),
            (ROOM_STEP, json!({"game": 1, "actions": [vec![1; 65], []]})),
            (ROOM_STEP, json!({"game": 1, "actions": [[], []], "matchStarted": 1})),
            (ROOM_PUBLIC, json!({})),
            (ROOM_READY, json!({"ready": true, "character": 256})),
            (ROOM_READY, json!({"ready": true, "costume": -1})),
            (ROOM_READY, json!({"ready": true, "stocks": 0})),
            (ROOM_READY, json!({"ready": true, "stocks": 100})),
            (ROOM_READY, json!({"ready": true, "hp": 0})),
            (ROOM_READY, json!({"ready": true, "hp": 1000})),
            (ROOM_TEAM, json!({"team": 3})),
            (ROOM_TEAM, json!({})),
            (ROOM_JOIN, json!({"code": 5})),
            (ROOM_JOIN, json!({"code": "x".repeat(33)})),
            (ROOM_CREATE, json!({"public": 1})),
            (ROOM_UNREACHABLE, json!({"slots": [4]})),
            (ROOM_UNREACHABLE, json!({"matchId": "", "slots": [4]})),
            (ROOM_UNREACHABLE, json!({"matchId": "m", "slots": []})),
            (ROOM_UNREACHABLE, json!({"matchId": "m", "slots": [1, 2, 3, 4]})),
            (ROOM_UNREACHABLE, json!({"matchId": "m", "slots": [0]})),
            (ROOM_UNREACHABLE, json!({"matchId": "m", "slots": [5]})),
            (ROOM_UNREACHABLE, json!({"matchId": "x".repeat(129), "slots": [4]})),
            ("room-bogus", json!({})),
        ];
        for (kind, v) in bad {
            assert!(RoomRequest::parse(kind, &v).is_err(), "{kind} {v}");
        }
    }

    #[test]
    fn hello_chat_key_is_optional_and_lenient() {
        let parse = |v: serde_json::Value| serde_json::from_value::<Hello>(v).unwrap().chat_key;
        let base = json!({"type": "hello", "user": {"uid": "u", "playKey": "k"}, "appVersion": "0.1.0"});
        assert_eq!(parse(base.clone()), "");
        for (key, want) in [(json!("ab"), "ab"), (json!(5), ""), (json!(null), ""), (json!({"x": 1}), "")] {
            let mut v = base.clone();
            v["chatKey"] = key;
            assert_eq!(parse(v), want);
        }
        let hello = Hello {
            kind: HELLO.into(),
            user: HelloUser { uid: "u".into(), play_key: "k".into() },
            app_version: "0.1.0".into(),
            platform: String::new(),
            engine: String::new(),
            engine_version: String::new(),
            netcode: None,
            chat_key: String::new(),
            game_alive: false,
            pair_room: false,
            game: String::new(),
        };
        assert!(serde_json::to_value(&hello).unwrap().get("game").is_none());
        assert!(serde_json::to_value(&hello).unwrap().get("chatKey").is_none());
        // The engine (absent from builds before the field: read as our Dolphin by mm).
        assert!(serde_json::to_value(&hello).unwrap().get("engine").is_none());
        let mut v = base.clone();
        v["engine"] = json!("emissary");
        v["engineVersion"] = json!("0.7.0");
        let h: Hello = serde_json::from_value(v).unwrap();
        assert_eq!((h.engine.as_str(), h.engine_version.as_str()), ("emissary", "0.7.0"));
        assert_eq!(serde_json::from_value::<Hello>(base.clone()).unwrap().engine, "");
        assert!(serde_json::to_value(&hello).unwrap().get("gameAlive").is_none());
        let mut v = base.clone();
        v["gameAlive"] = json!(true);
        assert!(serde_json::from_value::<Hello>(v).unwrap().game_alive);
        assert!(!serde_json::from_value::<Hello>(base.clone()).unwrap().game_alive);
    }

    #[test]
    fn modes() {
        assert_eq!(RoomMode::of(2, true), RoomMode::OneVsOne);
        assert_eq!(RoomMode::of(3, false), RoomMode::Ffa);
        assert_eq!(RoomMode::of(4, true), RoomMode::Teams);
        assert_eq!(serde_json::to_value(RoomMode::OneVsOne).unwrap(), "1v1");
        assert_eq!(serde_json::to_value(RoomStatus::InGame).unwrap(), "in-game");
    }
}
