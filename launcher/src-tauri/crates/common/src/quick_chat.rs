//! common/quick_chat.ts.
//!
//! Quick chat (docs/design/quick-chat.md; Settings > Social): 16 messages sent with a GameCube
//! controller's D-pad on the online CSS. The first press opens that direction's group of four, the
//! second sends the message in its direction. Everyone starts with DEFAULT_QUICK_CHAT (Slippi's 16,
//! with one changed); a player who clears them all gets the D-pad back for the CSS's hand.
//!
//! The game reads them from `quick-chat.json` in the netplay User folder's online folder (core
//! Online/QuickChat.h): `{"version": 1, "messages": [16 strings]}`, message `4 * group + direction`,
//! directions clockwise from up. It cleans each as chat text; the launcher keeps them within chat's
//! length (100 characters, 300 bytes of UTF-8) as they are typed.

use crate::js;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const QUICK_CHAT_FILE: &str = "quick-chat.json";

/// The D-pad's directions, in the file's order (core QuickChat::Direction).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuickChatDirection {
    Up,
    Right,
    Down,
    Left,
}

pub const QUICK_CHAT_DIRECTIONS: [QuickChatDirection; 4] =
    [QuickChatDirection::Up, QuickChatDirection::Right, QuickChatDirection::Down, QuickChatDirection::Left];

pub const QUICK_CHAT_SLOTS: usize = 16;
/// Chat's limits (core ChatText: MAX_MESSAGE_CODE_POINTS, MAX_MESSAGE_BYTES).
pub const QUICK_CHAT_MAX_CHARACTERS: usize = 100;
pub const QUICK_CHAT_MAX_BYTES: usize = 300;

pub const EMPTY_QUICK_CHAT: [&str; QUICK_CHAT_SLOTS] = [""; QUICK_CHAT_SLOTS];

/// The messages everyone starts with (2026-11-26): Slippi's defaults (slippi-launcher default_chat_messages.ts, on
/// the same directions: Slippi numbers them up, left, right, down) with Right, Down "nerf jigglypuff" for Slippi's
/// "wow". Group by group, clockwise from up: up, right, down, left.
pub const DEFAULT_QUICK_CHAT: [&str; QUICK_CHAT_SLOTS] = [
    // Up
    "ggs",
    "brb",
    "good luck",
    "one more",
    // Right
    "sorry",
    "lol",
    "nerf jigglypuff",
    "my b",
    // Down
    "gotta go",
    "let's play again later",
    "bad connection",
    "one sec",
    // Left
    "well played",
    "thanks",
    "too good",
    "that was fun",
];

pub fn quick_chat_index(group: QuickChatDirection, direction: QuickChatDirection) -> usize {
    4 * group as usize + direction as usize
}

// What chat's cleaner drops: C0/C1 controls, zero-width and direction marks, bidi embeddings and
// overrides, invisible operators and isolates, the BOM. The game cleans again; this only keeps the
// field honest about what will be sent.
const DROPPED_RANGES: [(u32, u32); 7] = [
    (0x00, 0x1f),
    (0x7f, 0x9f),
    (0x200b, 0x200f),
    (0x202a, 0x202e),
    (0x2060, 0x2064),
    (0x2066, 0x206f),
    (0xfeff, 0xfeff),
];

fn dropped(code_point: u32) -> bool {
    DROPPED_RANGES.iter().any(|(lo, hi)| code_point >= *lo && code_point <= *hi)
}

/// A message as it is typed: no control or invisible characters, line breaks and tabs as spaces, at
/// most chat's 100 characters and 300 bytes. Spaces are kept as typed (the game trims and collapses
/// them), so a space typed at the end isn't taken away under the cursor.
pub fn limit_quick_chat_message(text: &str) -> String {
    let mut out = String::new();
    let mut bytes = 0;
    let mut count = 0;
    for typed in text.chars() {
        // Line breaks and tabs (a paste) as spaces.
        let ch = if typed == '\r' || typed == '\n' || typed == '\t' { ' ' } else { typed };
        if dropped(ch as u32) {
            continue;
        }
        let size = ch.len_utf8();
        if count + 1 > QUICK_CHAT_MAX_CHARACTERS || bytes + size > QUICK_CHAT_MAX_BYTES {
            break;
        }
        out.push(ch);
        bytes += size;
        count += 1;
    }
    out
}

/// Characters as chat counts them (code points).
pub fn quick_chat_length(text: &str) -> usize {
    text.chars().count()
}

/// A stored setting as 16 messages, each within chat's length.
pub fn normalize_quick_chat(messages: &Value) -> Vec<String> {
    let mut out = vec![String::new(); QUICK_CHAT_SLOTS];
    let Some(messages) = messages.as_array() else {
        return out;
    };
    for (i, slot) in out.iter_mut().enumerate() {
        if let Some(Value::String(m)) = messages.get(i) {
            *slot = limit_quick_chat_message(m);
        }
    }
    out
}

/// [`normalize_quick_chat`] of messages that are already texts.
pub fn normalize_quick_chat_messages<S: AsRef<str>>(messages: &[S]) -> Vec<String> {
    let mut out = vec![String::new(); QUICK_CHAT_SLOTS];
    for (slot, m) in out.iter_mut().zip(messages) {
        *slot = limit_quick_chat_message(m.as_ref());
    }
    out
}

/// `m.replace(/\s+/g, " ").trim()`.
fn collapse_spaces(m: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for c in m.chars() {
        if js::is_white_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    js::trim(&out).to_owned()
}

#[derive(Serialize)]
struct QuickChatFile {
    version: u32,
    messages: Vec<String>,
}

/// The file's text for these messages (trimmed: what the game would make of them).
pub fn quick_chat_file_text<S: AsRef<str>>(messages: &[S]) -> String {
    let file = QuickChatFile {
        version: 1,
        messages: normalize_quick_chat_messages(messages).iter().map(|m| collapse_spaces(m)).collect(),
    };
    serde_json::to_string(&file).expect("texts are JSON")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use QuickChatDirection::{Down, Left, Right, Up};

    #[test]
    fn are_numbered_group_then_direction_clockwise_from_up() {
        assert_eq!(quick_chat_index(Up, Up), 0);
        assert_eq!(quick_chat_index(Up, Left), 3);
        assert_eq!(quick_chat_index(Right, Up), 4);
        assert_eq!(quick_chat_index(Left, Left), 15);
        assert_eq!(serde_json::to_string(&QUICK_CHAT_DIRECTIONS).unwrap(), r#"["up","right","down","left"]"#);
    }

    #[test]
    fn stay_within_chats_100_characters() {
        assert_eq!(limit_quick_chat_message(&"a".repeat(150)), "a".repeat(100));
        // 100 kana are 300 bytes: all fit; an emoji is one character of 4 bytes.
        assert_eq!(quick_chat_length(&limit_quick_chat_message(&"ね".repeat(120))), 100);
        assert_eq!(quick_chat_length(&limit_quick_chat_message(&"😀".repeat(120))), 75);
    }

    #[test]
    fn drop_what_chat_would_drop_and_keep_spaces_as_typed() {
        let rlo = char::from_u32(0x202e).unwrap();
        let zwsp = char::from_u32(0x200b).unwrap();
        let bell = char::from_u32(0x7).unwrap();
        assert_eq!(limit_quick_chat_message(&format!("gg{rlo} wp{zwsp}{bell}")), "gg wp");
        assert_eq!(limit_quick_chat_message("one\nmore "), "one more ");
    }

    #[test]
    fn are_always_16_in_the_setting_and_the_file() {
        assert_eq!(normalize_quick_chat(&Value::Null).len(), QUICK_CHAT_SLOTS);
        let mut expected = vec![String::new(); 16];
        expected[0] = "gg".into();
        assert_eq!(normalize_quick_chat(&json!(["gg", 3, null])), expected);
        let file: Value = serde_json::from_str(&quick_chat_file_text(&["  gg   wp  "])).unwrap();
        assert_eq!(file["version"], 1);
        assert_eq!(file["messages"].as_array().unwrap().len(), 16);
        assert_eq!(file["messages"][0], "gg wp");
    }

    #[test]
    fn is_slippis_on_the_same_directions_with_right_down_changed() {
        // slippi-launcher default_chat_messages.ts: group then message, each up, left, right, down.
        let slippi = [
            ["ggs", "one more", "brb", "good luck"],
            ["well played", "that was fun", "thanks", "too good"],
            ["sorry", "my b", "lol", "wow"],
            ["gotta go", "one sec", "let's play again later", "bad connection"],
        ];
        let order = [Up, Left, Right, Down];
        for (g, group) in order.iter().enumerate() {
            for (d, direction) in order.iter().enumerate() {
                let ours = DEFAULT_QUICK_CHAT[quick_chat_index(*group, *direction)];
                let expected = if *group == Right && *direction == Down { "nerf jigglypuff" } else { slippi[g][d] };
                assert_eq!(ours, expected);
            }
        }
        assert_eq!(normalize_quick_chat(&json!(DEFAULT_QUICK_CHAT)), DEFAULT_QUICK_CHAT);
        assert_eq!(normalize_quick_chat_messages(&DEFAULT_QUICK_CHAT), DEFAULT_QUICK_CHAT);
    }

    /// tests/golden/quick_chat.json: messages with every kind of character at chat's limits, stored
    /// settings of every shape, and the file's text for them.
    #[test]
    fn golden_quick_chat() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/quick_chat.json")).unwrap();
        let messages = golden["limitQuickChatMessage"].as_array().unwrap();
        for case in messages {
            let text = case["text"].as_str().unwrap();
            assert_eq!(limit_quick_chat_message(text), case["out"].as_str().unwrap(), "{case}");
            assert_eq!(quick_chat_length(text) as u64, case["length"].as_u64().unwrap(), "{case}");
        }
        let settings = golden["normalizeQuickChat"].as_array().unwrap();
        for case in settings {
            crate::assert_json_eq!(json!(normalize_quick_chat(&case["messages"])), case["out"], "{case}");
        }
        let files = golden["quickChatFileText"].as_array().unwrap();
        for case in files {
            let texts: Vec<&str> = case["messages"].as_array().unwrap().iter().map(|m| m.as_str().unwrap()).collect();
            assert_eq!(quick_chat_file_text(&texts), case["out"].as_str().unwrap(), "{case}");
        }
        crate::assert_json_eq!(json!(DEFAULT_QUICK_CHAT), golden["constants"][0]["DEFAULT_QUICK_CHAT"]);
        crate::assert_json_eq!(json!(EMPTY_QUICK_CHAT), golden["constants"][0]["EMPTY_QUICK_CHAT"]);
        crate::assert_json_eq!(json!(QUICK_CHAT_FILE), golden["constants"][0]["QUICK_CHAT_FILE"]);
        assert!(messages.len() >= 300 && settings.len() >= 40 && files.len() >= 60, "{} {} {}", messages.len(), settings.len(), files.len());
    }
}
