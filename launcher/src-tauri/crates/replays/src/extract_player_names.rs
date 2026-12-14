//! (launcher/src/replays/extract_player_names.ts)

use crate::replay_format::GameStartType;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlayerNames {
    pub name: String,
    pub code: String,
    pub tag: String,
}

/// lodash's `get(metadata, ["players", index, "names", key])` when it is a string with something in it.
fn metadata_name<'a>(metadata: Option<&'a Value>, index: i64, key: &str) -> Option<&'a str> {
    let players = metadata?.get("players")?;
    // (An array's item or an object's key, as a property read of `players[index]` finds either.)
    let player = match players {
        Value::Array(items) => usize::try_from(index).ok().and_then(|i| items.get(i)),
        Value::Object(map) => map.get(&index.to_string()),
        _ => None,
    }?;
    player.get("names")?.get(key)?.as_str().filter(|s| !s.is_empty())
}

/// A player's names: the settings' (a `.brep` has them there), else the metadata's (Slippi's
/// `metadata.players[index].names`, which a `.brep`'s metadata does not have).
pub fn extract_player_names(index: i64, settings: &GameStartType, metadata: Option<&Value>) -> PlayerNames {
    let player = settings.players.iter().find(|player| player.player_index == index);
    let own = |value: Option<&String>| value.filter(|s| !s.is_empty()).cloned();
    PlayerNames {
        name: own(player.map(|p| &p.display_name))
            .or_else(|| metadata_name(metadata, index, "netplay").map(str::to_string))
            .unwrap_or_default(),
        code: own(player.map(|p| &p.connect_code))
            .or_else(|| metadata_name(metadata, index, "code").map(str::to_string))
            .unwrap_or_default(),
        tag: player.map(|p| p.nametag.clone()).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay_format::{GameStartPlayer, MatchInfo};
    use serde_json::json;

    fn settings(players: Vec<(i64, &str, &str, &str)>) -> GameStartType {
        GameStartType {
            slp_version: "brep-1".into(),
            is_teams: false,
            is_pal: false,
            stage_id: None,
            game_mode: 8,
            timer_type: None,
            starting_timer_seconds: None,
            players: players
                .into_iter()
                .map(|(index, name, code, tag)| GameStartPlayer {
                    player_index: index,
                    port: index + 1,
                    character_id: 0,
                    character_color: 0,
                    start_stocks: None,
                    kind: 0,
                    team_id: None,
                    controller_fix: None,
                    nametag: tag.into(),
                    display_name: name.into(),
                    connect_code: code.into(),
                    user_id: String::new(),
                })
                .collect(),
            match_info: MatchInfo { match_id: None, session_id: None, game_number: 1, tiebreaker_number: 0 },
        }
    }

    // (The TypeScript has no test of its own for this file: these are the cases of its three lines.)
    #[test]
    fn takes_the_settings_names_then_the_metadata_names() {
        let s = settings(vec![(0, "Alice", "ALIC#1", "AL"), (1, "", "", "")]);
        let metadata = json!({ "players": { "1": { "names": { "netplay": "Bob", "code": "BOB#2" } } } });
        assert_eq!(
            extract_player_names(0, &s, Some(&metadata)),
            PlayerNames { name: "Alice".into(), code: "ALIC#1".into(), tag: "AL".into() }
        );
        assert_eq!(
            extract_player_names(1, &s, Some(&metadata)),
            PlayerNames { name: "Bob".into(), code: "BOB#2".into(), tag: "".into() }
        );
        assert_eq!(extract_player_names(1, &s, None), PlayerNames { name: "".into(), code: "".into(), tag: "".into() });
        assert_eq!(extract_player_names(3, &s, Some(&json!({ "players": [null, null, null, { "names": { "netplay": "D" } }] }))).name, "D");
    }
}
