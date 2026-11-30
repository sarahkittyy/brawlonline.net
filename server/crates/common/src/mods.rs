//! Brawl Mods rooms (`docs/design/brawl-mods.md` §5): rooms for whole-machine rollback sessions
//! of any Brawl build. A mod room has no rules, sets or start: its host's session runs from the
//! moment the room is made and members plug in (their Dolphins join the session P2P). mm only
//! keeps the members, the build they all have, and each member's public P2P endpoint, which it
//! learns from a probe the member's session sends from its own UDP socket (`mods-endpoint`).
//!
//! Requests come on the online connection after `hello`; every member gets `mods-state` after
//! every change.

use serde::{Deserialize, Serialize};

pub const MODS_CREATE: &str = "mods-create";
pub const MODS_JOIN: &str = "mods-join";
pub const MODS_LEAVE: &str = "mods-leave";
pub const MODS_SLOT: &str = "mods-slot";
pub const MODS_KICK: &str = "mods-kick";
pub const MODS_PUBLIC: &str = "mods-public";
pub const MODS_CONTROLLER: &str = "mods-controller";
pub const MODS_MOVE: &str = "mods-move";
pub const MODS_STATE: &str = "mods-state";
pub const MODS_LEFT: &str = "mods-left";
pub const MODS_ERROR: &str = "mods-error";
/// Sent on a connection of its own from the member's P2P socket (no `hello`).
pub const MODS_ENDPOINT: &str = "mods-endpoint";
pub const MODS_ENDPOINT_RESP: &str = "mods-endpoint-resp";

pub const MAX_PLAYERS: usize = 4;
/// A build hash: SHA-256, 64 lowercase hex digits.
pub const BUILD_HASH_LEN: usize = 64;
pub const MAX_BUILD_NAME: usize = 64;
pub const MAX_DISC_LABEL: usize = 32;
/// The host's Gecko / Action Replay codes a room lists by name (`docs/design/room-codes.md`): at
/// most this many, each at most [`MAX_CODE_NAME`] characters. The codes themselves go P2P.
pub const MAX_CODES: usize = 64;
pub const MAX_CODE_NAME: usize = 48;

/// The build a room plays (`docs/design/brawl-mods.md` §4), and the parts rooms compare
/// (§6.5): the disc, which a room cannot send (its contents' SHA-1, and what it is: "RSBE01 Rev 1"),
/// and the SD card, which a joiner gets before it plays (its root: BLAKE2b-256 of its manifest;
/// "" for a game without one). An older launcher sends only the hash: then the hashes are compared.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Build {
    pub hash: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc_label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sd: Option<String>,
    /// The names of the codes the host's game runs (an older launcher sends none).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codes: Vec<String>,
}

/// A joiner's build as a join compares it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BuildKey {
    pub hash: String,
    pub disc: Option<String>,
    pub sd: Option<String>,
}

/// Why a joiner's build cannot play in a room with this build, or None when it can: the same disc
/// and both with or without an SD card (a different card is synced before the join). Without the
/// parts on either side, the same build hash.
pub fn join_mismatch(room: &Build, joiner: &BuildKey) -> Option<String> {
    let (Some(room_disc), Some(disc)) = (room.disc.as_deref(), joiner.disc.as_deref()) else {
        return (room.hash != joiner.hash).then(|| wrong_build(room));
    };
    if room_disc != disc {
        let label = room.disc_label.as_deref().filter(|l| !l.is_empty());
        return Some(match label {
            Some(l) => format!("Your disc image is not the room's ({l}). Make sure you both have the same version of the game."),
            None => "Your disc image is not the room's. Make sure you both have the same version of the game.".to_string(),
        });
    }
    let room_card = !room.sd.as_deref().unwrap_or("").is_empty();
    let card = !joiner.sd.as_deref().unwrap_or("").is_empty();
    match (room_card, card) {
        (true, false) => Some("The room's game has an SD card, and yours has none.".to_string()),
        (false, true) => Some("The room's game has no SD card, and yours has one.".to_string()),
        _ => None,
    }
}

/// "You need <name> (<short hash>) to join."
pub fn wrong_build(build: &Build) -> String {
    let short = &build.hash[..8.min(build.hash.len())];
    if build.name.is_empty() {
        format!("You need the room's build ({short}) to join.")
    } else {
        format!("You need {} ({short}) to join.", build.name)
    }
}

/// What a member plays with: their GameCube port or their Wii Remote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Controller {
    #[default]
    Gc,
    Wiimote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModsRequest {
    /// A new room, the sender its host in slot 1.
    Create { build: Build, public: bool, controller: Controller },
    /// The lowest open, empty slot of the room with this code, if the build is the same; `slot`
    /// first if it is open and empty (a member back after its connection to mm dropped, whose
    /// session still plays in that slot).
    Join { code: String, build: BuildKey, controller: Controller, slot: Option<u8> },
    Leave,
    /// Host: opens or closes a slot (closing an occupied one removes its player).
    Slot { slot: u8, open: bool },
    /// Host: removes the player in a slot (they cannot come back for a while).
    Kick { slot: u8 },
    /// Host: public (listed) or private (joinable by code).
    Public { public: bool },
    /// Any member: what it plays with now (switched mid-game: the room shows it).
    Controller { controller: Controller },
    /// Host: two slots swap players (either may be empty, but not closed and empty). Sent once the
    /// players' sessions made the swap (at an epoch, the same frame on every machine).
    Move { from: u8, to: u8 },
}

fn valid_hash(h: &str) -> bool {
    hex_of_len(h, BUILD_HASH_LEN)
}

fn hex_of_len(h: &str, len: usize) -> bool {
    h.len() == len && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A build's disc, disc label and SD card root, as a request gave them.
type Parts = (Option<String>, Option<String>, Option<String>);

/// A build's parts (`disc`, `discLabel`, `sd`), checked: both of disc and sd or neither.
fn parse_parts(kind: &str, b: &serde_json::Value) -> Result<Parts, String> {
    let disc = b.get("disc").and_then(|d| d.as_str());
    let Some(disc) = disc else { return Ok((None, None, None)) };
    if !hex_of_len(disc, 40) {
        return Err(format!("{kind}: `build.disc` must be 40 lowercase hex digits"));
    }
    let sd = b.get("sd").and_then(|s| s.as_str()).unwrap_or("");
    if !sd.is_empty() && !hex_of_len(sd, BUILD_HASH_LEN) {
        return Err(format!("{kind}: `build.sd` must be empty or 64 lowercase hex digits"));
    }
    let label: String = b
        .get("discLabel")
        .and_then(|l| l.as_str())
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_DISC_LABEL)
        .collect();
    Ok((Some(disc.to_string()), Some(label.trim().to_string()), Some(sd.to_string())))
}

/// The code names of a create's `build.codes`: printable, at most [`MAX_CODES`] of at most
/// [`MAX_CODE_NAME`] characters, empty names left out.
fn parse_codes(kind: &str, b: &serde_json::Value) -> Result<Vec<String>, String> {
    let list = match b.get("codes") {
        None | Some(serde_json::Value::Null) => return Ok(Vec::new()),
        Some(serde_json::Value::Array(list)) => list,
        Some(_) => return Err(format!("{kind}: `build.codes` must be a list of names")),
    };
    let mut names = Vec::new();
    for v in list.iter().take(MAX_CODES) {
        let name = v.as_str().ok_or_else(|| format!("{kind}: `build.codes` must be a list of names"))?;
        let name: String = name.chars().filter(|c| !c.is_control()).take(MAX_CODE_NAME).collect();
        if !name.trim().is_empty() {
            names.push(name.trim().to_string());
        }
    }
    Ok(names)
}

/// A build's display name: printable, at most [`MAX_BUILD_NAME`] characters.
fn clean_name(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(MAX_BUILD_NAME).collect::<String>().trim().to_string()
}

impl ModsRequest {
    pub fn parse(kind: &str, v: &serde_json::Value) -> Result<ModsRequest, String> {
        let flag = |key: &str, default: Option<bool>| -> Result<bool, String> {
            match v.get(key) {
                None | Some(serde_json::Value::Null) => {
                    default.ok_or_else(|| format!("{kind}: `{key}` must be true or false"))
                }
                Some(b) => b.as_bool().ok_or_else(|| format!("{kind}: `{key}` must be true or false")),
            }
        };
        let slot = || -> Result<u8, String> {
            match v.get("slot").and_then(|s| s.as_u64()) {
                Some(n @ 1..=4) => Ok(n as u8),
                _ => Err(format!("{kind}: `slot` must be 1 to 4")),
            }
        };
        let controller = || -> Result<Controller, String> {
            match v.get("controller") {
                None | Some(serde_json::Value::Null) => Ok(Controller::Gc),
                Some(c) => serde_json::from_value(c.clone())
                    .map_err(|_| format!("{kind}: `controller` must be \"gc\" or \"wiimote\"")),
            }
        };
        Ok(match kind {
            MODS_CREATE => {
                let b = v.get("build").ok_or_else(|| format!("{kind}: `build` must be {{hash, name}}"))?;
                let hash = b.get("hash").and_then(|h| h.as_str()).unwrap_or("");
                if !valid_hash(hash) {
                    return Err(format!("{kind}: `build.hash` must be 64 lowercase hex digits"));
                }
                let name = b.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let (disc, disc_label, sd) = parse_parts(kind, b)?;
                let codes = parse_codes(kind, b)?;
                ModsRequest::Create {
                    build: Build { hash: hash.to_string(), name: clean_name(name), disc, disc_label, sd, codes },
                    public: flag("public", Some(true))?,
                    controller: controller()?,
                }
            }
            MODS_JOIN => {
                let code = v.get("code").and_then(|c| c.as_str()).ok_or_else(|| format!("{kind}: `code` is missing"))?;
                let b = v.get("build").ok_or_else(|| format!("{kind}: `build.hash` must be 64 lowercase hex digits"))?;
                let build_hash = b
                    .get("hash")
                    .and_then(|h| h.as_str())
                    .filter(|h| valid_hash(h))
                    .ok_or_else(|| format!("{kind}: `build.hash` must be 64 lowercase hex digits"))?;
                let (disc, _, sd) = parse_parts(kind, b)?;
                ModsRequest::Join {
                    code: code.chars().take(16).collect(),
                    build: BuildKey { hash: build_hash.to_string(), disc, sd },
                    controller: controller()?,
                    slot: match v.get("slot") {
                        None | Some(serde_json::Value::Null) => None,
                        Some(_) => Some(slot()?),
                    },
                }
            }
            MODS_LEAVE => ModsRequest::Leave,
            MODS_SLOT => ModsRequest::Slot { slot: slot()?, open: flag("open", None)? },
            MODS_KICK => ModsRequest::Kick { slot: slot()? },
            MODS_PUBLIC => ModsRequest::Public { public: flag("public", None)? },
            MODS_CONTROLLER => ModsRequest::Controller { controller: controller()? },
            MODS_MOVE => {
                let n = |key: &str| -> Result<u8, String> {
                    match v.get(key).and_then(|s| s.as_u64()) {
                        Some(n @ 1..=4) => Ok(n as u8),
                        _ => Err(format!("{kind}: `{key}` must be 1 to 4")),
                    }
                };
                let (from, to) = (n("from")?, n("to")?);
                if from == to {
                    return Err(format!("{kind}: `from` and `to` must differ"));
                }
                ModsRequest::Move { from, to }
            }
            _ => return Err(format!("unknown request `{kind}`")),
        })
    }
}

/// A member's public P2P endpoint, as mm saw the probe come from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsSlot {
    pub slot: u8,
    pub open: bool,
    /// The member in it, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<ModsPlayer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsPlayer {
    pub display_name: String,
    pub connect_code: String,
    pub controller: Controller,
    /// Null until the member's session probed mm from its P2P socket.
    pub endpoint: Option<Endpoint>,
    /// The member's LAN address and P2P port, as its session reported it: a member with the same
    /// public address (the same network) connects to this one instead (as Slippi's matchmaking).
    pub lan: Option<Endpoint>,
    /// Where its session's IPv6 probe came from (`common::probe6`, with its endpoint token), if
    /// it sent one: peers with IPv6 try it beside `endpoint`, IPv4 first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint6: Option<Endpoint>,
}

/// `mods-state`, to every member after every change (personalised by `you` and `token`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModsState {
    #[serde(rename = "type")]
    pub kind: String,
    pub code: String,
    pub public: bool,
    pub build: Build,
    /// The host's slot (1-4).
    pub host: u8,
    /// The receiver's slot (1-4).
    pub you: u8,
    /// The receiver's endpoint token: its session sends it in `mods-endpoint` from its P2P socket.
    pub token: String,
    pub slots: Vec<ModsSlot>,
    /// The room's spectator stream: the match its session's machine stream is offered under
    /// (`spectate-offer`'s `matchId`; `docs/design/machine-spectating.md`). Left out by older mm.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stream: String,
}

/// `mods-endpoint`, from the member's P2P socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointProbe {
    #[serde(rename = "type")]
    pub kind: String,
    pub token: String,
    /// The session's LAN address and port (`host` an IPv4 or IPv6 address, not a name).
    #[serde(default)]
    pub lan: Option<Endpoint>,
}

impl EndpointProbe {
    /// The LAN endpoint if it is an address and a port (anything else is dropped).
    pub fn lan_addr(&self) -> Option<std::net::SocketAddr> {
        let lan = self.lan.as_ref()?;
        let ip: std::net::IpAddr = lan.host.parse().ok()?;
        (lan.port != 0 && !ip.is_unspecified() && !ip.is_multicast()).then(|| std::net::SocketAddr::new(ip, lan.port))
    }
}

/// A public mod room for the launcher's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicModRoom {
    pub code: String,
    pub build: Build,
    pub host_name: String,
    /// The host's account; absent from an older mm.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host_uid: String,
    /// The host's flag code when they show it beside their name. Only accounts fills it in
    /// (`GET /v1/rooms`); mm never sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_country: Option<String>,
    /// The host's badges for the room list ([`crate::badges::Place::Rooms`]). Only accounts fills
    /// it in, as `host_country`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_badges: Vec<crate::badges::NameBadge>,
    pub players: u8,
    pub open: u8,
    /// The host's name for it (`users.mods_room_name`); `None`: the launcher shows "alice's room".
    /// Absent from an older mm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HASH: &str = "3f9a1c07aa00000000000000000000000000000000000000000000000000beef";
    const DISC: &str = "d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1d1";
    const CARD: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";

    fn key(hash: &str) -> BuildKey {
        BuildKey { hash: hash.into(), disc: None, sd: None }
    }

    #[test]
    fn parts_are_parsed_and_checked() {
        let r = ModsRequest::parse(
            MODS_CREATE,
            &json!({"build": {"hash": HASH, "name": "REX", "disc": DISC, "discLabel": "RSBE01 Rev 1\u{7}", "sd": CARD}}),
        )
        .unwrap();
        let ModsRequest::Create { build, .. } = r else { panic!() };
        assert_eq!(build.disc.as_deref(), Some(DISC));
        assert_eq!(build.disc_label.as_deref(), Some("RSBE01 Rev 1"));
        assert_eq!(build.sd.as_deref(), Some(CARD));
        // Without a card: "".
        let r = ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB", "build": {"hash": HASH, "disc": DISC, "sd": ""}})).unwrap();
        let ModsRequest::Join { build, .. } = r else { panic!() };
        assert_eq!(build, BuildKey { hash: HASH.into(), disc: Some(DISC.into()), sd: Some(String::new()) });
        // An older launcher: no parts.
        let r = ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB", "build": {"hash": HASH}})).unwrap();
        let ModsRequest::Join { build, .. } = r else { panic!() };
        assert_eq!(build, key(HASH));
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "disc": "nothex", "sd": ""}})).is_err());
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "disc": DISC, "sd": "abc"}})).is_err());
    }

    #[test]
    fn code_names_are_parsed_and_bounded() {
        let long = "x".repeat(MAX_CODE_NAME + 10);
        let mut names = vec![json!("QOL - Faster Boot Time\u{7}"), json!("  "), json!(long)];
        names.extend((0..MAX_CODES).map(|i| json!(format!("code {i}"))));
        let r = ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "codes": names}})).unwrap();
        let ModsRequest::Create { build, .. } = r else { panic!() };
        // The first MAX_CODES entries; the blank one left out, the rest printable and cut short.
        assert_eq!(build.codes.len(), MAX_CODES - 1);
        assert_eq!(build.codes[0], "QOL - Faster Boot Time");
        assert_eq!(build.codes[1].chars().count(), MAX_CODE_NAME);
        // None: an older launcher, or a game without codes; it is not sent back then.
        let r = ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH}})).unwrap();
        let ModsRequest::Create { build, .. } = r else { panic!() };
        assert!(build.codes.is_empty());
        assert!(serde_json::to_value(&build).unwrap().get("codes").is_none());
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "codes": "a"}})).is_err());
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "codes": [1]}})).is_err());
    }

    #[test]
    fn a_join_compares_the_disc_and_whether_there_is_a_card() {
        let room = Build { hash: HASH.into(), name: "REX".into(), disc: Some(DISC.into()), disc_label: Some("RSBE01 Rev 1".into()), sd: Some(CARD.into()), codes: Vec::new() };
        let other_card = "1".repeat(64);
        // Another card (synced before the join), even another build hash: joins.
        let ok = BuildKey { hash: "0".repeat(64), disc: Some(DISC.into()), sd: Some(other_card) };
        assert_eq!(join_mismatch(&room, &ok), None);
        // Another disc: the room's is named.
        let disc = BuildKey { hash: HASH.into(), disc: Some("e".repeat(40)), sd: Some(CARD.into()) };
        let why = join_mismatch(&room, &disc).unwrap();
        assert!(why.contains("RSBE01 Rev 1") && why.contains("same version of the game"), "{why}");
        // No card.
        let none = BuildKey { hash: HASH.into(), disc: Some(DISC.into()), sd: Some(String::new()) };
        assert!(join_mismatch(&room, &none).unwrap().contains("SD card"));
        // An older launcher on either side: the build hash.
        assert_eq!(join_mismatch(&room, &key(HASH)), None);
        assert!(join_mismatch(&room, &key(&"0".repeat(64))).unwrap().contains("REX"));
    }

    #[test]
    fn parses_requests() {
        let r = ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "name": "Brawl Minus 5.1"}})).unwrap();
        assert_eq!(
            r,
            ModsRequest::Create {
                build: Build { hash: HASH.into(), name: "Brawl Minus 5.1".into(), ..Default::default() },
                public: true,
                controller: Controller::Gc
            }
        );
        let r = ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB", "build": {"hash": HASH}, "controller": "wiimote"}))
            .unwrap();
        assert_eq!(r, ModsRequest::Join { code: "KFQB".into(), build: key(HASH), controller: Controller::Wiimote, slot: None });
        let r = ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB", "build": {"hash": HASH}, "slot": 3})).unwrap();
        assert!(matches!(r, ModsRequest::Join { slot: Some(3), .. }));
        assert!(ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB", "build": {"hash": HASH}, "slot": 0})).is_err());
        assert_eq!(ModsRequest::parse(MODS_KICK, &json!({"slot": 3})).unwrap(), ModsRequest::Kick { slot: 3 });
    }

    #[test]
    fn refuses_bad_requests() {
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": "nothex"}})).is_err());
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH.to_uppercase()}})).is_err());
        assert!(ModsRequest::parse(MODS_JOIN, &json!({"code": "KFQB"})).is_err());
        assert!(ModsRequest::parse(MODS_SLOT, &json!({"slot": 5, "open": true})).is_err());
        assert!(ModsRequest::parse(MODS_SLOT, &json!({"slot": 2})).is_err());
        assert!(ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH}, "controller": "keyboard"})).is_err());
        assert!(ModsRequest::parse("mods-start", &json!({})).is_err());
    }

    #[test]
    fn probe_lan_addresses() {
        let p = |lan: serde_json::Value| -> EndpointProbe {
            serde_json::from_value(json!({"type": MODS_ENDPOINT, "token": "t", "lan": lan})).unwrap()
        };
        assert_eq!(p(json!({"host": "192.168.0.5", "port": 5000})).lan_addr(), Some("192.168.0.5:5000".parse().unwrap()));
        assert_eq!(p(json!({"host": "example.com", "port": 5000})).lan_addr(), None);
        assert_eq!(p(json!({"host": "0.0.0.0", "port": 5000})).lan_addr(), None);
        assert_eq!(p(json!({"host": "192.168.0.5", "port": 0})).lan_addr(), None);
        assert_eq!(p(serde_json::Value::Null).lan_addr(), None);
    }

    #[test]
    fn build_names_are_cleaned() {
        let r = ModsRequest::parse(MODS_CREATE, &json!({"build": {"hash": HASH, "name": " a\u{0007}b \n".to_string() + &"x".repeat(100)}}))
            .unwrap();
        let ModsRequest::Create { build, .. } = r else { panic!() };
        assert!(build.name.starts_with("ab"));
        assert!(build.name.chars().count() <= MAX_BUILD_NAME);
    }
}
