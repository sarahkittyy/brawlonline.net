//! The rules a room's codes keep (docs/design/room-codes.md), shared by the launcher's main process
//! and the Codes dialog: what Dolphin runs, and what fits a room. The port of `mods/code_rules.ts`.

use ppo_common::js::{is_white_space, json_string, length, trim};

use crate::types::{ModBuildCodes, ModCode, ModCodeKind, ModOnCode};

/// What the rules read of a code (`Pick<ModCode, "name" | "kind" | "lines">`): a `ModCode` or a
/// `ModOnCode`.
pub trait CodeParts {
    fn name(&self) -> &str;
    fn kind(&self) -> ModCodeKind;
    fn lines(&self) -> &[String];
}

impl CodeParts for ModCode {
    fn name(&self) -> &str {
        &self.name
    }
    fn kind(&self) -> ModCodeKind {
        self.kind
    }
    fn lines(&self) -> &[String] {
        &self.lines
    }
}

impl CodeParts for ModOnCode {
    fn name(&self) -> &str {
        &self.name
    }
    fn kind(&self) -> ModCodeKind {
        self.kind
    }
    fn lines(&self) -> &[String] {
        &self.lines
    }
}

/// How many Gecko code lines Dolphin fits in the game's RAM: its code list goes between the code
/// handler (Sys/codehandler.bin, 2880 bytes from 0x80001800) and 0x80003000, 8 bytes a line
/// (GeckoCode.cpp, InstallCodeHandlerLocked); a code past that is left out.
pub const GECKO_LINES_MAX: usize = 407;

/// As many codes and lines as Dolphin's session takes (MachineSession.cpp ParseCodes).
pub const MAX_ROOM_CODES: usize = 256;
pub const MAX_ROOM_CODE_LINES: usize = 2048;

/// The codes go on Dolphin's command line (`--mods-room`), whose whole length Windows caps at
/// 32767 characters: they keep well under.
pub const MAX_ROOM_CODES_JSON: usize = 20000;

/// `/^[0-9A-F]{8} [0-9A-F]{8}$/`.
fn hex_line(l: &str) -> bool {
    let b = l.as_bytes();
    let hex = |s: &[u8]| s.iter().all(|c| c.is_ascii_digit() || (b'A'..=b'F').contains(c));
    b.len() == 17 && b[8] == b' ' && hex(&b[..8]) && hex(&b[9..])
}

/// `/^[0-9A-Z]{4}-[0-9A-Z]{4}-[0-9A-Z]{5}$/`.
fn ar_encrypted(l: &str) -> bool {
    let b = l.as_bytes();
    let alnum = |s: &[u8]| s.iter().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
    b.len() == 15 && b[4] == b'-' && b[9] == b'-' && alnum(&b[..4]) && alnum(&b[5..9]) && alnum(&b[10..])
}

/// `text.replace(/\s+/g, " ")`.
pub(crate) fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for c in text.chars() {
        if is_white_space(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `text.split(/\r?\n/)`.
pub(crate) fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

/// A code line as Dolphin takes it: "XXXXXXXX YYYYYYYY" (upper case, one space), or an encrypted
/// Action Replay line; `None` for anything else (a code with options to fill in, a comment).
pub fn normalize_line(line: &str, kind: ModCodeKind) -> Option<String> {
    let l = collapse_spaces(&trim(line).to_uppercase());
    if hex_line(&l) {
        return Some(l);
    }
    if kind == ModCodeKind::Ar && ar_encrypted(&l) {
        Some(l)
    } else {
        None
    }
}

/// Every line of the code is one Dolphin runs (`Pick<ModCode, "kind" | "lines">`).
pub fn is_runnable(kind: ModCodeKind, lines: &[String]) -> bool {
    !lines.is_empty() && lines.iter().all(|l| normalize_line(l, kind).is_some())
}

/// What [`parse_pasted_code`] gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedCode {
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
}

/// Text pasted as a code: its lines, and whether they are Action Replay's (encrypted ones are; hex
/// pairs are either: `kind` then). `None` when a line is not a code line.
pub fn parse_pasted_code(text: &str, kind: ModCodeKind) -> Option<PastedCode> {
    let raw: Vec<&str> = split_lines(text).into_iter().map(trim).filter(|l| !l.is_empty()).collect();
    if raw.is_empty() {
        return None;
    }
    let encrypted = raw.iter().any(|l| ar_encrypted(&l.to_uppercase()));
    let k = if encrypted { ModCodeKind::Ar } else { kind };
    let lines: Option<Vec<String>> = raw.iter().map(|l| normalize_line(l, k)).collect();
    lines.map(|lines| PastedCode { kind: k, lines })
}

/// Whether pasted text looks like an Action Replay code (an encrypted line).
pub fn looks_like_action_replay(text: &str) -> bool {
    split_lines(text).into_iter().any(|l| ar_encrypted(&trim(l).to_uppercase()))
}

/// Gecko code lines among these codes.
pub fn gecko_lines<C: CodeParts>(codes: &[C]) -> usize {
    codes.iter().map(|c| if c.kind() == ModCodeKind::Gecko { c.lines().len() } else { 0 }).sum()
}

/// `JSON.stringify(codes.map(({ name, kind, lines }) => ({ name, kind, lines })))`.
pub(crate) fn codes_json<'a>(codes: impl Iterator<Item = (&'a str, ModCodeKind, &'a [String])>) -> String {
    let items: Vec<String> = codes
        .map(|(name, kind, lines)| {
            let lines: Vec<String> = lines.iter().map(|l| json_string(l)).collect();
            format!("{{\"name\":{},\"kind\":\"{}\",\"lines\":[{}]}}", json_string(name), kind.as_str(), lines.join(","))
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// Whether these codes fit a room: Dolphin's room limits, and the Gecko code lines the game's RAM
/// holds.
pub fn fits_room<C: CodeParts>(codes: &[C]) -> bool {
    codes.len() <= MAX_ROOM_CODES
        && codes.iter().map(|c| c.lines().len()).sum::<usize>() <= MAX_ROOM_CODE_LINES
        && gecko_lines(codes) <= GECKO_LINES_MAX
        && length(&codes_json(codes.iter().map(|c| (c.name(), c.kind(), c.lines())))) <= MAX_ROOM_CODES_JSON
}

/// A code a room's Dolphin runs (`{ name, kind, lines }`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RoomCode {
    pub name: String,
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
}

/// What a room's Dolphin runs (`--mods-room`'s "codes", MachineSession.cpp ParseCodes).
pub fn room_codes(codes: Option<&ModBuildCodes>) -> Vec<RoomCode> {
    codes.map(|c| c.on.iter().map(|o| RoomCode { name: o.name.clone(), kind: o.kind, lines: o.lines.clone() }).collect()).unwrap_or_default()
}
