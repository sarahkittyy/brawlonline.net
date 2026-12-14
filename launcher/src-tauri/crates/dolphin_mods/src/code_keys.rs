//! A lobby's codes (docs/design/room-lobby.md): the host's room lists each code's key beside its
//! name, and a member boots the lobby's game only on codes its own launcher has, found by those
//! keys. Nothing of the host's code runs on a member's machine then.
//!
//! The port of `mods/code_keys.ts`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::hash::sha256_hex;
use crate::types::{ModCode, ModCodeKind};

/// A room code's lines as Dolphin runs them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomCode {
    pub name: String,
    pub kind: ModCodeKind,
    pub lines: Vec<String>,
}

/// A code's key: SHA-256 (64 hex digits) of its kind and lines, one per line; the name is not part of it.
pub fn code_key(kind: ModCodeKind, lines: &[String]) -> String {
    let mut text = kind.as_str().to_owned();
    for line in lines {
        text.push('\n');
        text.push_str(line);
    }
    sha256_hex(text.as_bytes())
}

/// [`code_key`] of a code.
pub fn code_key_of(code: &ModCode) -> String {
    code_key(code.kind, &code.lines)
}

/// The room's codes from the player's own lists: for each of the room's names and keys (in the
/// room's order), the code in `lists` with that key, under the room's name (every player's machine
/// must hold the same names: they are in the session's codes). Null when a key is missing from the
/// lists, or the room did not send a key per name. `lists` are `(kind, lines)`.
pub fn room_codes_from_lists(names: Option<&[String]>, keys: Option<&[String]>, lists: &[(ModCodeKind, &[String])]) -> Option<Vec<RoomCode>> {
    let n = names.unwrap_or(&[]);
    let k = keys.unwrap_or(&[]);
    if n.len() != k.len() {
        return None;
    }
    let mut by_key: HashMap<String, (ModCodeKind, &[String])> = HashMap::new();
    for (kind, lines) in lists {
        by_key.entry(code_key(*kind, lines)).or_insert((*kind, lines));
    }
    let mut out = Vec::new();
    for (name, key) in n.iter().zip(k) {
        let (kind, lines) = by_key.get(key)?;
        out.push(RoomCode { name: name.clone(), kind: *kind, lines: lines.to_vec() });
    }
    Some(out)
}

/// [`room_codes_from_lists`] of codes.
pub fn room_codes_from_codes(names: Option<&[String]>, keys: Option<&[String]>, lists: &[ModCode]) -> Option<Vec<RoomCode>> {
    let lists: Vec<(ModCodeKind, &[String])> = lists.iter().map(|c| (c.kind, c.lines.as_slice())).collect();
    room_codes_from_lists(names, keys, &lists)
}
