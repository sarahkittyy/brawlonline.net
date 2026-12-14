//! common/chat_key.ts.
//!
//! The key that opens the in-game chat box: Dolphin's "Activate NetPlay Chat" hotkey (T by
//! default). The launcher writes it to Dolphin.ini `[Online] ChatKey` as an input expression for
//! the hotkeys' keyboard, which Dolphin puts on the hotkey when it loads Hotkeys.ini
//! (HotkeyManagerEmu::LoadConfig). Dolphin names keys by input backend: DirectInput (Windows) and
//! Quartz (macOS) by the key's position on a US keyboard, XInput2 (Linux) by the key's symbol in
//! the current layout, unshifted.

use crate::js;
use serde::{Deserialize, Serialize};

/// Dolphin's own default binding.
pub const DEFAULT_CHAT_KEY: &str = "`T`";

struct KeyNames {
    code: &'static str,
    label: &'static str,
    win: &'static str,
    mac: &'static str,
    linux: &'static str,
}

const fn key(code: &'static str, label: &'static str, win: &'static str, mac: &'static str, linux: &'static str) -> KeyNames {
    KeyNames { code, label, win, mac, linux }
}

/// Keys other than letters and digits, by `KeyboardEvent.code`.
const OTHER_KEYS: [KeyNames; 26] = [
    key("Enter", "Enter", "RETURN", "Return", "Return"),
    key("Tab", "Tab", "TAB", "Tab", "Tab"),
    key("Space", "Space", "SPACE", "Space", "space"),
    key("Backquote", "`", "GRAVE", "Tilde", "grave"),
    key("Minus", "-", "MINUS", "-", "minus"),
    key("Equal", "=", "EQUALS", "=", "equal"),
    key("BracketLeft", "[", "LBRACKET", "[", "bracketleft"),
    key("BracketRight", "]", "RBRACKET", "]", "bracketright"),
    key("Backslash", "\\", "BACKSLASH", "\\", "backslash"),
    key("Semicolon", ";", "SEMICOLON", ";", "semicolon"),
    key("Quote", "'", "APOSTROPHE", "'", "apostrophe"),
    key("Comma", ",", "COMMA", ",", "comma"),
    key("Period", ".", "PERIOD", ".", "period"),
    key("Slash", "/", "SLASH", "/", "slash"),
    key("F1", "F1", "F1", "F1", "F1"),
    key("F2", "F2", "F2", "F2", "F2"),
    key("F3", "F3", "F3", "F3", "F3"),
    key("F4", "F4", "F4", "F4", "F4"),
    key("F5", "F5", "F5", "F5", "F5"),
    key("F6", "F6", "F6", "F6", "F6"),
    key("F7", "F7", "F7", "F7", "F7"),
    key("F8", "F8", "F8", "F8", "F8"),
    key("F9", "F9", "F9", "F9", "F9"),
    key("F10", "F10", "F10", "F10", "F10"),
    key("F11", "F11", "F11", "F11", "F11"),
    key("F12", "F12", "F12", "F12", "F12"),
];

/// XKeysymToString's names for printable ASCII other than letters and digits.
const X_KEYSYMS: [(char, &str); 33] = [
    (' ', "space"),
    ('!', "exclam"),
    ('"', "quotedbl"),
    ('#', "numbersign"),
    ('$', "dollar"),
    ('%', "percent"),
    ('&', "ampersand"),
    ('\'', "apostrophe"),
    ('(', "parenleft"),
    (')', "parenright"),
    ('*', "asterisk"),
    ('+', "plus"),
    (',', "comma"),
    ('-', "minus"),
    ('.', "period"),
    ('/', "slash"),
    (':', "colon"),
    (';', "semicolon"),
    ('<', "less"),
    ('=', "equal"),
    ('>', "greater"),
    ('?', "question"),
    ('@', "at"),
    ('[', "bracketleft"),
    ('\\', "backslash"),
    (']', "bracketright"),
    ('^', "asciicircum"),
    ('_', "underscore"),
    ('`', "grave"),
    ('{', "braceleft"),
    ('|', "bar"),
    ('}', "braceright"),
    ('~', "asciitilde"),
];

/// The parts of a `KeyboardEvent` the chat key is made from.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatKeyPress {
    pub code: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctrl_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift_key: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta_key: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    Win,
    Mac,
    Linux,
}

fn backend_of(platform: &str) -> Backend {
    match platform {
        "win32" => Backend::Win,
        "darwin" => Backend::Mac,
        _ => Backend::Linux,
    }
}

/// `/^<prefix>(<one char of the class>)$/.exec(code)?.[1]`.
fn one_after(code: &str, prefix: &str, class: fn(&u8) -> bool) -> Option<char> {
    let rest = code.strip_prefix(prefix)?.as_bytes();
    (rest.len() == 1 && class(&rest[0])).then(|| rest[0] as char)
}

/// The `[Online] ChatKey` expression for a key press on `platform` (`process.platform`), or null
/// for a key that can't open chat (modifiers, Escape, arrows and the like, or a press with Ctrl,
/// Alt, Shift or Command held).
pub fn chat_key_expression(event: &ChatKeyPress, platform: &str) -> Option<String> {
    if event.ctrl_key == Some(true)
        || event.alt_key == Some(true)
        || event.shift_key == Some(true)
        || event.meta_key == Some(true)
    {
        return None;
    }
    let backend = backend_of(platform);
    let letter = one_after(&event.code, "Key", u8::is_ascii_uppercase);
    let digit = one_after(&event.code, "Digit", u8::is_ascii_digit);
    let other = OTHER_KEYS.iter().find(|keys| keys.code == event.code);
    if letter.is_none() && digit.is_none() && other.is_none() {
        return None;
    }
    let mut key_chars = event.key.chars();
    if let (Backend::Linux, Some(symbol), None) = (backend, key_chars.next(), key_chars.next()) {
        // `event.key.length === 1`: one UTF-16 unit, here between " " and "~".
        if (' '..='~').contains(&symbol) {
            // The layout's symbol for the key (Dolphin upper-cases letters).
            let name = if symbol.is_ascii_alphanumeric() {
                symbol.to_ascii_uppercase().to_string()
            } else {
                X_KEYSYMS.iter().find(|(c, _)| *c == symbol).map(|(_, name)| *name).unwrap_or("undefined").to_owned()
            };
            return Some(format!("`{name}`"));
        }
    }
    let name = match (letter, digit, other) {
        (Some(letter), _, _) => letter.to_string(),
        (None, Some(digit), _) => digit.to_string(),
        (None, None, Some(keys)) => match backend {
            Backend::Win => keys.win,
            Backend::Mac => keys.mac,
            Backend::Linux => keys.linux,
        }
        .to_owned(),
        (None, None, None) => unreachable!("checked above"),
    };
    Some(format!("`{name}`"))
}

/// What to show for a chat key expression: the key's label for a single key of any backend
/// (`RETURN`, `Return` and `` `DInput/0/Keyboard Mouse:RETURN` `` are all "Enter"), the expression
/// itself for anything else (a combination set in Dolphin's Hotkey Settings), "None" for no key.
pub fn chat_key_label(expression: &str) -> String {
    let trimmed = js::trim(expression);
    if trimmed.is_empty() {
        return "None".into();
    }
    // /^`([^`]*)`$/
    let quoted = trimmed
        .strip_prefix('`')
        .and_then(|rest| rest.strip_suffix('`'))
        .filter(|inner| !inner.contains('`') && trimmed.len() >= 2);
    // /^[A-Za-z0-9_]+$/
    let bare = trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_').then_some(trimmed);
    let Some(qualified) = quoted.or(bare) else {
        return trimmed.to_owned();
    };
    let name = match qualified.rfind(':') {
        Some(colon) => &qualified[colon + 1..],
        None => qualified,
    };
    if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() {
        return name.to_uppercase();
    }
    for keys in &OTHER_KEYS {
        if name == keys.win || name == keys.mac || name == keys.linux {
            return keys.label.to_owned();
        }
    }
    match X_KEYSYMS.iter().find(|(_, keysym)| *keysym == name) {
        Some((' ', _)) => "Space".to_owned(),
        Some((symbol, _)) => symbol.to_string(),
        None => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn press(code: &str, key: &str) -> ChatKeyPress {
        ChatKeyPress { code: code.into(), key: key.into(), ..Default::default() }
    }

    fn expression(code: &str, key: &str, platform: &str) -> Option<String> {
        chat_key_expression(&press(code, key), platform)
    }

    #[test]
    fn names_a_key_the_way_each_platforms_dolphin_input_backend_does() {
        assert_eq!(expression("KeyY", "y", "win32").as_deref(), Some("`Y`"));
        assert_eq!(expression("KeyY", "y", "darwin").as_deref(), Some("`Y`"));
        assert_eq!(expression("KeyY", "y", "linux").as_deref(), Some("`Y`"));

        assert_eq!(expression("Slash", "/", "win32").as_deref(), Some("`SLASH`"));
        assert_eq!(expression("Slash", "/", "darwin").as_deref(), Some("`/`"));
        assert_eq!(expression("Slash", "/", "linux").as_deref(), Some("`slash`"));

        assert_eq!(expression("Enter", "Enter", "win32").as_deref(), Some("`RETURN`"));
        assert_eq!(expression("Enter", "Enter", "darwin").as_deref(), Some("`Return`"));
        assert_eq!(expression("Enter", "Enter", "linux").as_deref(), Some("`Return`"));

        assert_eq!(expression("Digit1", "1", "win32").as_deref(), Some("`1`"));
        assert_eq!(expression("F5", "F5", "linux").as_deref(), Some("`F5`"));
        assert_eq!(expression("Backquote", "`", "darwin").as_deref(), Some("`Tilde`"));
    }

    #[test]
    fn goes_by_position_on_windows_and_macos_by_the_layouts_symbol_on_linux() {
        // Z on a German keyboard sits where US keyboards have Y.
        assert_eq!(expression("KeyY", "z", "win32").as_deref(), Some("`Y`"));
        assert_eq!(expression("KeyY", "z", "darwin").as_deref(), Some("`Y`"));
        assert_eq!(expression("KeyY", "z", "linux").as_deref(), Some("`Z`"));
        // The 1 key of a French keyboard is & unshifted.
        assert_eq!(expression("Digit1", "&", "linux").as_deref(), Some("`ampersand`"));
        // A symbol XInput2 doesn't name by ASCII: the US layout's name.
        assert_eq!(expression("Semicolon", "ö", "linux").as_deref(), Some("`semicolon`"));
    }

    #[test]
    fn refuses_modifiers_escape_arrows_and_keys_pressed_with_a_modifier() {
        assert_eq!(expression("Escape", "Escape", "win32"), None);
        assert_eq!(expression("ShiftLeft", "Shift", "win32"), None);
        assert_eq!(expression("ArrowUp", "ArrowUp", "win32"), None);
        assert_eq!(chat_key_expression(&ChatKeyPress { ctrl_key: Some(true), ..press("KeyT", "t") }, "win32"), None);
        assert_eq!(chat_key_expression(&ChatKeyPress { shift_key: Some(true), ..press("KeyT", "T") }, "linux"), None);
    }

    #[test]
    fn shows_one_label_for_every_backends_name_of_a_key() {
        assert_eq!(chat_key_label(DEFAULT_CHAT_KEY), "T");
        assert_eq!(chat_key_label("T"), "T");
        for name in ["`RETURN`", "`Return`", "RETURN", "`DInput/0/Keyboard Mouse:RETURN`"] {
            assert_eq!(chat_key_label(name), "Enter");
        }
        for name in ["`SLASH`", "`/`", "`slash`"] {
            assert_eq!(chat_key_label(name), "/");
        }
        assert_eq!(chat_key_label("`Tilde`"), "`");
        assert_eq!(chat_key_label("`ampersand`"), "&");
        assert_eq!(chat_key_label("`space`"), "Space");
    }

    #[test]
    fn shows_anything_else_as_it_is_and_no_key_as_none() {
        assert_eq!(chat_key_label("@(`Ctrl`+`T`)"), "@(`Ctrl`+`T`)");
        assert_eq!(chat_key_label(""), "None");
    }

    /// tests/golden/chat_key.json: every key code with several layouts' symbols on each platform,
    /// and the labels of the expressions and of other texts.
    #[test]
    fn golden_chat_key() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/chat_key.json")).unwrap();
        let expressions = golden["chatKeyExpression"].as_array().unwrap();
        for case in expressions {
            let event: ChatKeyPress = serde_json::from_value(case["event"].clone()).unwrap();
            let got = chat_key_expression(&event, case["platform"].as_str().unwrap());
            assert_eq!(got.as_deref(), case["out"].as_str(), "{case}");
        }
        let labels = golden["chatKeyLabel"].as_array().unwrap();
        for case in labels {
            assert_eq!(chat_key_label(case["expression"].as_str().unwrap()), case["out"].as_str().unwrap(), "{case}");
        }
        assert!(expressions.len() >= 2000, "{} expressions", expressions.len());
        assert!(labels.len() >= 150, "{} labels", labels.len());
    }
}
