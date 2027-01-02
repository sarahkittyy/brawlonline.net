//! "Waiting Room" (Settings > Game): who the player fights while Unranked or Ranked searches
//! (docs/game-code.md, The waiting room). The Sandbag by default, or a CPU.
//!
//! Dolphin.ini `[Online] WaitingRoomCpuLevel` and `WaitingRoomCpuCharacter`, and waiting-room.json for a
//! running game.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A random character, drawn anew for each room.
pub const WAITING_ROOM_RANDOM: i32 = -1;
/// The character the player searches with.
pub const WAITING_ROOM_SAME: i32 = -2;
/// The first of a mod's own fighters: below it a gmCharacterKind is the same fighter in every game.
const FIRST_EX_KIND: i32 = 0x40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitingRoomSettings {
    /// A CPU, else the Sandbag.
    pub cpu: bool,
    /// 0 stands still; 1-9 are Brawl's CPU levels.
    pub level: i32,
    /// A gmCharacterKind, or WAITING_ROOM_RANDOM or WAITING_ROOM_SAME. One the game played has not is a random one.
    pub character: i32,
}

pub const DEFAULT_WAITING_ROOM: WaitingRoomSettings = WaitingRoomSettings { cpu: false, level: 5, character: WAITING_ROOM_RANDOM };

impl WaitingRoomSettings {
    /// `[Online] WaitingRoomCpuLevel`: -1 the Sandbag.
    pub fn ini_level(&self) -> i32 {
        if self.cpu { self.level } else { -1 }
    }
}

/// A stored value, whatever it is: a level or a character no game can use is the default's.
pub fn normalize_waiting_room(s: &Value) -> WaitingRoomSettings {
    let number = |key: &str| s.get(key).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok());
    WaitingRoomSettings {
        cpu: s.get("cpu").and_then(Value::as_bool).unwrap_or(DEFAULT_WAITING_ROOM.cpu),
        level: number("level").filter(|n| (0..=9).contains(n)).unwrap_or(DEFAULT_WAITING_ROOM.level),
        character: number("character")
            .filter(|n| (WAITING_ROOM_SAME..FIRST_EX_KIND).contains(n))
            .unwrap_or(DEFAULT_WAITING_ROOM.character),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_stored_value_of_any_kind_is_a_setting() {
        let at = |cpu, level, character| WaitingRoomSettings { cpu, level, character };
        assert_eq!(normalize_waiting_room(&json!({ "cpu": true, "level": 0, "character": 7 })), at(true, 0, 7));
        assert_eq!(normalize_waiting_room(&json!({ "cpu": true, "level": 9, "character": -2 })), at(true, 9, -2));
        for (level, character) in [(json!(10), json!(-3)), (json!(-1), json!(64)), (json!("9"), json!(null))] {
            assert_eq!(normalize_waiting_room(&json!({ "cpu": true, "level": level, "character": character })), at(true, 5, -1));
        }
        for s in [json!(null), json!("x"), json!({}), json!([])] {
            assert_eq!(normalize_waiting_room(&s), DEFAULT_WAITING_ROOM);
        }
    }

    #[test]
    fn the_sandbag_is_level_minus_one() {
        assert_eq!(DEFAULT_WAITING_ROOM.ini_level(), -1);
        assert_eq!(WaitingRoomSettings { cpu: true, level: 0, character: -1 }.ini_level(), 0);
    }
}
