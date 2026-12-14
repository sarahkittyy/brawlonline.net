//! common/clip_hotkey.ts.
//!
//! Settings > Clips > Manual Clip Hotkey: the buttons that clip the last 20 seconds when pressed
//! together in game (replays/highlights/lrz_clips.ts finds the presses in the replay's pads, after
//! the game). L+R+Z until the player sets another.
//!
//! The setting keeps every hotkey the player has set, with when it was set: a replay is searched
//! with the hotkey of the time it was played. A new hotkey makes clips in the games played after
//! it, and the clips of earlier games (made with the old one) stay; nothing in an old game turns
//! into a clip because it holds the new buttons (no one wants their old clips to go away).
//!
//! In Rust the history is the stored setting as it is (`&[Value]`, an absent setting is `&[]`):
//! entries that are not hotkeys are skipped, as in the TypeScript.

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A GameCube button: its bit in Dolphin's GCPadStatus (PAD_BUTTON_* / PAD_TRIGGER_*), which is
/// also its bit in Brawl's gfPadStatus buttons, a replay's pads. The D-pad's checked against
/// taunts in 200 replays (2026-11-03): 0x8 started up taunts, 0x4 down taunts, 0x2 side taunts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct GcButton {
    pub bit: u32,
    pub name: &'static str,
}

/// In the order a hotkey is written: shoulders, face buttons, Start, D-pad.
pub const GC_BUTTONS: [GcButton; 12] = [
    GcButton { bit: 0x0040, name: "L" },
    GcButton { bit: 0x0020, name: "R" },
    GcButton { bit: 0x0010, name: "Z" },
    GcButton { bit: 0x0100, name: "A" },
    GcButton { bit: 0x0200, name: "B" },
    GcButton { bit: 0x0400, name: "X" },
    GcButton { bit: 0x0800, name: "Y" },
    GcButton { bit: 0x1000, name: "Start" },
    GcButton { bit: 0x0008, name: "D-Pad Up" },
    GcButton { bit: 0x0004, name: "D-Pad Down" },
    GcButton { bit: 0x0001, name: "D-Pad Left" },
    GcButton { bit: 0x0002, name: "D-Pad Right" },
];

/// Every button's bit (`GC_BUTTONS.reduce((mask, b) => mask | b.bit, 0)`).
pub const GC_BUTTON_MASK: u32 = 0x1F7F;

/// L+R+Z: the hotkey until the player sets one.
pub const DEFAULT_CLIP_BUTTONS: u32 = 0x0070;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClipHotkey {
    /// GC_BUTTONS bits, all held together.
    pub buttons: u32,
    /// When it was set (ms since 1970): it is the hotkey of the games played from then on.
    pub since: f64,
}

/// The buttons in a mask, in GC_BUTTONS' order.
pub fn hotkey_buttons(buttons: u32) -> Vec<GcButton> {
    GC_BUTTONS.iter().copied().filter(|b| buttons & b.bit != 0).collect()
}

/// "L + R + Z".
pub fn hotkey_label(buttons: u32) -> String {
    hotkey_buttons(buttons).iter().map(|b| b.name).collect::<Vec<_>>().join(" + ")
}

/// A stored entry that is a hotkey: its buttons (masked) and since.
fn valid(h: &Value) -> Option<(u32, f64)> {
    let object = h.as_object()?;
    let buttons = object.get("buttons")?.as_f64().filter(|n| js::is_integer(*n))?;
    let masked = js::to_int32(buttons) as u32 & GC_BUTTON_MASK;
    // A JSON number is finite.
    let since = object.get("since")?.as_f64()?;
    (masked != 0).then_some((masked, since))
}

/// The hotkey now.
pub fn current_clip_buttons(history: &[Value]) -> u32 {
    clip_buttons_at(history, f64::INFINITY)
}

/// The hotkey of a game played at `time` (ms since 1970).
pub fn clip_buttons_at(history: &[Value], time: f64) -> u32 {
    let mut buttons = DEFAULT_CLIP_BUTTONS;
    let mut since = f64::NEG_INFINITY;
    for h in history {
        if let Some((h_buttons, h_since)) = valid(h) {
            if h_since <= time && h_since >= since {
                buttons = h_buttons;
                since = h_since;
            }
        }
    }
    buttons
}

/// The history with `buttons` as the hotkey from `now` on (unchanged when it already is).
/// The entries kept are the stored ones as they are.
pub fn with_clip_hotkey(history: &[Value], buttons: u32, now: f64) -> Vec<Value> {
    let mut kept: Vec<Value> = history.iter().filter(|h| valid(h).is_some()).cloned().collect();
    if buttons & GC_BUTTON_MASK == 0 || current_clip_buttons(&kept) == buttons & GC_BUTTON_MASK {
        return kept;
    }
    let mut entry = serde_json::Map::new();
    entry.insert("buttons".into(), Value::from(buttons & GC_BUTTON_MASK));
    entry.insert("since".into(), js_number(now));
    kept.push(Value::Object(entry));
    kept
}

/// A number as JSON.stringify writes it: a whole number without ".0".
fn js_number(n: f64) -> Value {
    if js::is_integer(n) && n.abs() < 9_007_199_254_740_992.0 {
        Value::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map(Value::Number).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const L_R_A: u32 = 0x0160;
    const START_DOWN: u32 = 0x1004;

    #[test]
    fn is_l_r_z_until_one_is_set() {
        assert_eq!(current_clip_buttons(&[]), DEFAULT_CLIP_BUTTONS);
        assert_eq!(hotkey_label(DEFAULT_CLIP_BUTTONS), "L + R + Z");
        assert_eq!(GC_BUTTONS.iter().fold(0, |mask, b| mask | b.bit), GC_BUTTON_MASK);
    }

    #[test]
    fn writes_the_buttons_in_the_controllers_order() {
        assert_eq!(hotkey_label(0x1000 | 0x0100 | 0x0040 | 0x0001), "L + A + Start + D-Pad Left");
        assert_eq!(hotkey_buttons(START_DOWN).iter().map(|b| b.name).collect::<Vec<_>>(), ["Start", "D-Pad Down"]);
    }

    #[test]
    fn searches_a_game_with_the_hotkey_of_its_time() {
        let mut history = with_clip_hotkey(&[], L_R_A, 1000.0);
        history = with_clip_hotkey(&history, START_DOWN, 2000.0);
        assert_eq!(clip_buttons_at(&history, 500.0), DEFAULT_CLIP_BUTTONS);
        assert_eq!(clip_buttons_at(&history, 1000.0), L_R_A);
        assert_eq!(clip_buttons_at(&history, 1999.0), L_R_A);
        assert_eq!(clip_buttons_at(&history, 2500.0), START_DOWN);
        assert_eq!(current_clip_buttons(&history), START_DOWN);
        // Back to L+R+Z: earlier games keep theirs.
        history = with_clip_hotkey(&history, DEFAULT_CLIP_BUTTONS, 3000.0);
        assert_eq!(clip_buttons_at(&history, 2500.0), START_DOWN);
        assert_eq!(current_clip_buttons(&history), DEFAULT_CLIP_BUTTONS);
    }

    #[test]
    fn adds_nothing_for_the_hotkey_it_already_is_or_for_no_buttons() {
        crate::assert_json_eq!(with_clip_hotkey(&[], DEFAULT_CLIP_BUTTONS, 1000.0), Vec::<Value>::new());
        let history = with_clip_hotkey(&[], L_R_A, 1000.0);
        crate::assert_json_eq!(with_clip_hotkey(&history, L_R_A, 2000.0), history);
        crate::assert_json_eq!(with_clip_hotkey(&history, 0, 2000.0), history);
        // Bits that are no GameCube button are dropped.
        crate::assert_json_eq!(with_clip_hotkey(&[], 0x2000 | L_R_A, 1000.0), vec![json!({ "buttons": L_R_A, "since": 1000 })]);
    }

    #[test]
    fn ignores_entries_that_are_not_hotkeys() {
        // (A NaN `since` has no JSON form: it is stored as null.)
        let history = [json!({ "buttons": 0, "since": 10 }), json!({ "buttons": L_R_A, "since": null }), Value::Null];
        assert_eq!(current_clip_buttons(&history), DEFAULT_CLIP_BUTTONS);
    }

    /// tests/golden/clip_hotkey.json: histories with good and bad entries, searched at many times
    /// and given new hotkeys.
    #[test]
    fn golden_clip_hotkey() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/clip_hotkey.json")).unwrap();
        let labels = golden["hotkeyLabel"].as_array().unwrap();
        for case in labels {
            let buttons = case["buttons"].as_u64().unwrap() as u32;
            assert_eq!(hotkey_label(buttons), case["label"].as_str().unwrap(), "{case}");
            crate::assert_json_eq!(serde_json::to_value(hotkey_buttons(buttons)).unwrap(), case["hotkeyButtons"], "{case}");
        }
        let histories = golden["histories"].as_array().unwrap();
        for case in histories {
            let history = case["history"].as_array().unwrap();
            crate::assert_json_eq!(json!(current_clip_buttons(history)), case["current"], "{case}");
            for at in case["at"].as_array().unwrap() {
                crate::assert_json_eq!(json!(clip_buttons_at(history, at["time"].as_f64().unwrap())), at["buttons"], "{case} at {at}");
            }
            for with in case["with"].as_array().unwrap() {
                let got = with_clip_hotkey(history, with["buttons"].as_u64().unwrap() as u32, with["now"].as_f64().unwrap());
                assert_eq!(Value::Array(got).to_string(), with["out"].to_string(), "{case} with {with}");
            }
        }
        crate::assert_json_eq!(json!(GC_BUTTON_MASK), golden["constants"][0]["GC_BUTTON_MASK"]);
        crate::assert_json_eq!(json!(DEFAULT_CLIP_BUTTONS), golden["constants"][0]["DEFAULT_CLIP_BUTTONS"]);
        crate::assert_json_eq!(serde_json::to_value(GC_BUTTONS).unwrap(), golden["constants"][0]["GC_BUTTONS"]);
        assert!(labels.len() >= 300 && histories.len() >= 200, "{} {}", labels.len(), histories.len());
    }
}
