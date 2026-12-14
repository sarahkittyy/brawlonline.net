//! What the tests share: the values of the TypeScript's test files, and a folder of their own.

#![allow(dead_code)]

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub const ME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
pub const BOB: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
pub const STREAM: &str = "3fa9c0d1e2b4";
pub const UID: &str = "00112233445566778899aabbccddeeff";

static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

/// `mkdtemp(path.join(os.tmpdir(), prefix))`
pub fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let name = format!("{prefix}{}-{}-{nanos}", std::process::id(), NEXT_DIR.fetch_add(1, Ordering::SeqCst));
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A chunk as the replay writer stores it (ReplayFile EncodeChunk).
pub fn chunk(kind: &str, raw: &[u8], deflate: bool) -> Vec<u8> {
    let stored = if deflate {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(raw).unwrap();
        encoder.finish().unwrap()
    } else {
        raw.to_vec()
    };
    let mut out = Vec::with_capacity(20 + stored.len());
    out.extend_from_slice(kind.as_bytes());
    out.extend_from_slice(&u32::from(deflate).to_le_bytes());
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32fast::hash(&stored).to_le_bytes());
    out.extend_from_slice(&stored);
    out
}

/// An FRMS chunk's raw bytes: first frame and count (the rest doesn't matter here).
pub fn frms(first: u32, count: u16) -> Vec<u8> {
    let mut raw = [0u8; 16];
    raw[..4].copy_from_slice(&first.to_le_bytes());
    raw[4..6].copy_from_slice(&count.to_le_bytes());
    chunk("FRMS", &raw, true)
}

pub fn entry(id: &str, started_at: &str) -> Value {
    json!({
        "id": id,
        "mode": "direct",
        "room": null,
        "isTeams": false,
        "startedAt": started_at,
        "spectators": 0,
        "game": { "number": 1, "place": 1, "startedAt": started_at, "stageId": 3, "state": "playing" },
        "players": [
            { "uid": "p1", "displayName": "ann", "connectCode": "ANN#1", "characterId": 2, "costume": 0, "teamId": null, "wins": 0 },
            { "uid": "p2", "displayName": "bob", "connectCode": "BOB#2", "characterId": 9, "costume": 0, "teamId": null, "wins": 0 },
        ],
    })
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap()).collect()
}

pub fn golden(name: &str) -> Value {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}
