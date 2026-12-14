//! Where a Dolphin's window is, as Dolphin keeps it: `geometry` of a section of its User folder's
//! Config/Qt.ini (Qt's saveGeometry, written by QSettings). Our game plays in our Dolphin's render
//! window (`[renderwidget]`, kept as it was before any fullscreen), or in its main window
//! (`[mainwindow]`) only with Graphics > Render to Main Window on; the main window is otherwise the
//! game list, wherever the player last left it (bug report #442: a second screen). Brawlback's
//! Dolphin plays in a render window of its own (`[renderwidget]`) and puts it in the middle of some
//! screen when it has no geometry kept. So ours is handed to it before a match: its window opens
//! where our game's was, at its size, and fullscreen goes to that screen; the hand-over window sits
//! there too.
//!
//! The port of `qt_geometry.ts`.

use ppo_common::js;
use serde::Serialize;

use crate::ini_text::read_ini_value;
use crate::text::{is_section_header, lower, section_header, split_lines};

/// The raw `geometry=` value of `[section]` as the file has it (with its quotes, if any), or `None`.
pub fn read_qt_geometry(qt_ini: &str, section: &str) -> Option<String> {
    let mut in_section = false;
    let section = lower(section);
    for line in split_lines(qt_ini) {
        if let Some(header) = section_header(line) {
            in_section = lower(header) == section;
        } else if in_section && line.starts_with("geometry=") {
            return Some(line["geometry=".len()..].to_string());
        }
    }
    None
}

/// `[section]`'s `geometry=` set to `raw`, the rest of the file kept.
pub fn write_qt_geometry(qt_ini: &str, section: &str, raw: &str) -> String {
    let newline = if qt_ini.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> =
        if qt_ini.is_empty() { Vec::new() } else { split_lines(qt_ini).into_iter().map(String::from).collect() };
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let wanted = format!("[{}]", lower(section));
    let Some(header) = lines.iter().position(|line| lower(js::trim(line)) == wanted) else {
        lines.push(format!("[{section}]"));
        lines.push(format!("geometry={raw}"));
        return lines.join(newline) + newline;
    };
    let end = lines.iter().enumerate().position(|(index, line)| index > header && is_section_header(line));
    let end = end.unwrap_or(lines.len());
    let at = lines
        .iter()
        .enumerate()
        .position(|(index, line)| index > header && index < end && line.starts_with("geometry="));
    match at {
        Some(at) => lines[at] = format!("geometry={raw}"),
        None => lines.insert(header + 1, format!("geometry={raw}")),
    }
    lines.join(newline) + newline
}

fn is_hex(unit: Option<&u16>) -> bool {
    matches!(unit, Some(&c) if c < 128 && (c as u8).is_ascii_hexdigit())
}

fn is_octal(unit: Option<&u16>) -> bool {
    matches!(unit, Some(&c) if (b'0' as u16..=b'7' as u16).contains(&c))
}

/// `parseInt(digits, radix) & 0xff` for a run of hex or octal digits: the exact value while it has at most 64
/// bits (V8 rounds a power-of-two radix's value to the nearest double), else a double whose low 8 bits are 0
/// (or Infinity, which `& 0xff` makes 0 too).
fn parse_int_low_byte(digits: &[u16], radix: u32) -> u8 {
    let mut value: u128 = 0;
    for &d in digits {
        let digit = char::from_u32(d as u32).and_then(|c| c.to_digit(radix)).unwrap_or(0) as u128;
        value = value * radix as u128 + digit;
        if value >= 1u128 << 100 {
            return 0;
        }
    }
    if value >= 1u128 << 64 {
        return 0;
    }
    (js::to_int32(value as u64 as f64) & 0xff) as u8
}

/// The bytes of a QSettings `@ByteArray(...)` value (its `\xHH`, octal and letter escapes undone).
fn byte_array(raw: &str) -> Option<Vec<u8>> {
    let text: Vec<u16> = js::trim(raw).encode_utf16().collect();
    let quote = '"' as u16;
    let text: &[u16] = if text.first() == Some(&quote) && text.last() == Some(&quote) {
        if text.len() >= 2 {
            &text[1..text.len() - 1]
        } else {
            &[]
        }
    } else {
        &text
    };
    let prefix: Vec<u16> = "@ByteArray(".encode_utf16().collect();
    if text.len() < prefix.len() + 1 || !text.starts_with(&prefix) || *text.last().unwrap() != ')' as u16 {
        return None;
    }
    let inner = &text[prefix.len()..text.len() - 1];
    let mut bytes = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        let c = inner[i];
        if c != '\\' as u16 {
            bytes.push((c & 0xff) as u8);
            i += 1;
            continue;
        }
        i += 1;
        let next = inner.get(i).copied();
        if next == Some('x' as u16) {
            // As many hex digits as follow: QSettings escapes a hex letter that comes after one.
            let start = i + 1;
            while is_hex(inner.get(i + 1)) {
                i += 1;
            }
            let hex = &inner[start..i + 1];
            bytes.push(if hex.is_empty() { 0 } else { parse_int_low_byte(hex, 16) });
        } else if is_octal(next.as_ref()) {
            let start = i;
            while is_octal(inner.get(i + 1)) {
                i += 1;
            }
            bytes.push(parse_int_low_byte(&inner[start..i + 1], 8));
        } else {
            let letter = match next {
                Some(c) if c == 'a' as u16 => Some(7),
                Some(c) if c == 'b' as u16 => Some(8),
                Some(c) if c == 'f' as u16 => Some(12),
                Some(c) if c == 'n' as u16 => Some(10),
                Some(c) if c == 'r' as u16 => Some(13),
                Some(c) if c == 't' as u16 => Some(9),
                Some(c) if c == 'v' as u16 => Some(11),
                _ => None,
            };
            // `"".charCodeAt(0)` is NaN, and `NaN & 0xff` 0.
            bytes.push(letter.unwrap_or_else(|| next.map(|c| (c & 0xff) as u8).unwrap_or(0)));
        }
        i += 1;
    }
    Some(bytes)
}

/// A window's normal rectangle, in Qt's screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QtRect {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

/// The window's place out of a saved geometry: its normal (not maximized) rectangle, in Qt's screen
/// coordinates. `None` for anything that is not a saveGeometry of a window with a size.
pub fn qt_geometry_rect(raw: &str) -> Option<QtRect> {
    let bytes = byte_array(raw)?;
    // Magic, version (2 + 2 bytes), the frame's rectangle, then the normal one: four int32 each.
    if bytes.len() < 8 + 32 {
        return None;
    }
    if u32::from_be_bytes(bytes[0..4].try_into().unwrap()) != 0x01d9d0cb {
        return None;
    }
    let int = |at: usize| i32::from_be_bytes(bytes[8 + 16 + at..8 + 16 + at + 4].try_into().unwrap()) as i64;
    let (left, top, right, bottom) = (int(0), int(4), int(8), int(12));
    let width = right - left + 1;
    let height = bottom - top + 1;
    if width > 0 && height > 0 {
        Some(QtRect { x: left, y: top, width, height })
    } else {
        None
    }
}

/// The geometry of the window our Dolphin played its game in (see the top of this file), from its
/// Qt.ini and Dolphin.ini; `None` when it has kept none with a size (Brawlback's Dolphin then keeps
/// its own).
pub fn our_game_geometry(qt_ini: &str, dolphin_ini: &str) -> Option<String> {
    let render_to_main =
        lower(&read_ini_value(dolphin_ini, "Display", "RenderToMain").unwrap_or_default()) == "true";
    let raw = read_qt_geometry(qt_ini, if render_to_main { "mainwindow" } else { "renderwidget" })?;
    qt_geometry_rect(&raw).map(|_| raw)
}
