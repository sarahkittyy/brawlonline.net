//! Tournament sets' Other Games rooms (docs/design/tournaments.md §19.5): `host_set` opens a set's
//! room with the player's own game of the event's disc and the event's codes, `check_games` hashes
//! the games that could play an event's game, and `event_game` names one of the player's games as
//! an event takes it.

use serde_json::Value;

use super::builds::{id_of, room_build};
use super::*;
use crate::code_keys::RoomCode;
use crate::code_rules::{fits_room, normalize_line, room_codes};
use crate::room_match::{match_room, PartMatch};

/// Whether `key` is a set's key as mm takes it: `<tournament's code>/<event>/<set>` (six capitals,
/// then 1-2 and 1-5 digits).
pub fn is_set_key(key: &str) -> bool {
    let parts: Vec<&str> = key.split('/').collect();
    let digits = |s: &str, most: usize| (1..=most).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    parts.len() == 3 && parts[0].len() == 6 && parts[0].bytes().all(|b| b.is_ascii_uppercase()) && digits(parts[1], 2) && digits(parts[2], 5)
}

/// An event's codes for a set's room, as Dolphin takes a room's: they come from the tournament's
/// server (its TO wrote them), so each is checked as a code typed in is, and the whole list against
/// a room's limits.
pub fn event_codes(codes: &Value) -> ModsResult<Vec<RoomCode>> {
    let unreadable = || ModsError::new("The tournament's codes cannot be read.");
    let list = ppo_ipc::js::plain(codes.clone());
    let Some(list) = list.as_array() else {
        return Err(unreadable());
    };
    let mut clean = Vec::with_capacity(list.len());
    for code in list {
        let kind = match code.get("kind").and_then(Value::as_str) {
            Some("gecko") => ModCodeKind::Gecko,
            Some("ar") => ModCodeKind::Ar,
            _ => return Err(unreadable()),
        };
        let name = code.get("name").and_then(Value::as_str).ok_or_else(unreadable)?;
        let lines = code.get("lines").and_then(Value::as_array).ok_or_else(unreadable)?;
        let lines: Option<Vec<String>> = lines.iter().map(|l| l.as_str().and_then(|l| normalize_line(l, kind))).collect();
        let lines = lines.filter(|l| !l.is_empty()).ok_or_else(unreadable)?;
        clean.push(RoomCode { name: name.to_owned(), kind, lines });
    }
    if !fits_room(&clean) {
        return Err(ModsError::new("The tournament has too many codes for a room."));
    }
    Ok(clean)
}

impl ModsManager {
    /// Checks (hashes) the player's games that could play this game, so they can be matched with
    /// it: an event's game, before the launcher says where the player stands. Their parts come
    /// with the state.
    pub async fn check_games(&self, build: &ModRoomBuild) {
        let rehashing = self.state().rehashing.clone();
        rehashing.await;
        self.hash_games_of(build).await;
    }

    /// Opens a tournament set's room with the player's own game of the event's disc, checked
    /// first, and the event's codes; `NoGame` when they have none that plays it.
    pub async fn host_set(&self, uid: Option<String>, key: String, game: &Value) -> ModsResult<ModsHostSetResult> {
        let event: ModRoomBuild = game
            .get("build")
            .and_then(|b| serde_json::from_value(ppo_ipc::js::plain(b.clone())).ok())
            .ok_or_else(|| ModsError::new("That is not a game of Other Games."))?;
        let codes = game.get("codes").cloned().unwrap_or(Value::Array(Vec::new()));
        // The player's game on the event's disc, by its hash of today's launcher (as a room typed in by its code).
        self.check_games(&event).await;
        let builds = self.typed_builds();
        let room_games = self.room_games();
        let chosen = room_games.get(&event.hash).and_then(Value::as_str).map(str::to_owned);
        let alone = |disc: &str| Some(disc_alone_hash(disc));
        let found = match_room(&event, &builds, Some(&alone), chosen.as_deref());
        let Some(build) = found.build.filter(|_| found.joinable) else {
            let closest = match found.build {
                Some(b) if found.has_parts => Some(ModsClosestGame {
                    build_id: b.id.clone(),
                    part: if found.disc == PartMatch::Wrong { "disc".into() } else { "sd".into() },
                    room_has_card: event.sd.as_deref().is_some_and(|s| !s.is_empty()),
                }),
                _ => None,
            };
            LOG.warn(format!("set {key} ({}, {}): no game plays it", event.name, event.disc_label.as_deref().unwrap_or("-")));
            return Ok(ModsHostSetResult::NoGame { name: event.name, hash: event.hash, disc_label: event.disc_label, closest });
        };
        let options = ModsHostOptions {
            build_id: build.id.clone(),
            public: false,
            uid,
            search: None,
            tournament: Some(ModsHostSet { key, codes }),
            disc_only: found.disc_only.filter(|d| *d),
        };
        self.host(options).await?;
        Ok(ModsHostSetResult::Hosting)
    }

    /// One of the player's games as an Other Games event names it: checked (hashed) first, with the
    /// codes it has on. An error for a game whose parts are not known.
    pub async fn event_game(&self, build_id: &str) -> ModsResult<ModEventGame> {
        let build = self.hash_build(build_id).await?;
        let named = room_build(&build);
        if named.disc.as_deref().is_none_or(str::is_empty) {
            return Err(ModsError::new("That game is not checked yet."));
        }
        let codes = room_codes(Some(&super::codes_saves::typed_codes(&self.build_codes(&id_of(&build)).await?)));
        Ok(ModEventGame { build: named, codes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_set_key_is_a_tournament_code_an_event_and_a_set() {
        for key in ["ABCDEF/1/12", "ABCDEF/12/12345"] {
            assert!(is_set_key(key), "{key}");
        }
        for key in ["../etc", "ABCDE/1/1", "abcdef/1/1", "ABCDEF/123/1", "ABCDEF/1/123456", "ABCDEF/1", "ABCDEF/1/1/1", "ABCDEF//1"] {
            assert!(!is_set_key(key), "{key}");
        }
    }

    #[test]
    fn an_events_codes_are_lines_dolphin_takes() {
        let codes = event_codes(&json!([{ "name": "Unlock everything", "kind": "gecko", "lines": ["e0000000  80008000"] }])).unwrap();
        assert_eq!(codes, vec![RoomCode { name: "Unlock everything".into(), kind: ModCodeKind::Gecko, lines: vec!["E0000000 80008000".into()] }]);
        assert!(event_codes(&json!([])).unwrap().is_empty());
        for bad in [
            json!(null),
            json!({}),
            json!([{ "name": "Bad", "kind": "gecko", "lines": ["2834XXXX YYYYZZZZ"] }]),
            json!([{ "name": "No lines", "kind": "gecko", "lines": [] }]),
            json!([{ "name": "Kind", "kind": "other", "lines": ["04000000 00000000"] }]),
            json!([{ "kind": "gecko", "lines": ["04000000 00000000"] }]),
        ] {
            assert_eq!(event_codes(&bad).unwrap_err().message, "The tournament's codes cannot be read.", "{bad}");
        }
        let many: Vec<Value> = (0..1000).map(|i| json!({ "name": format!("c{i}"), "kind": "gecko", "lines": ["04000000 00000000"] })).collect();
        assert_eq!(event_codes(&Value::Array(many)).unwrap_err().message, "The tournament has too many codes for a room.");
    }
}
