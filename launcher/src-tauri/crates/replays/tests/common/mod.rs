//! What the ported tests share: a replay's chunks as Dolphin writes them, a folder of their own,
//! and the golden files (answers the TypeScript gave: src-tauri/PORTING.md "Golden files").
#![allow(dead_code)]

use flate2::write::ZlibEncoder;
use flate2::Compression;
use ppo_replays::replay_format::crc32;
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

pub const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];

/// zlib's `deflateSync`.
pub fn deflate(raw: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(raw).unwrap();
    encoder.finish().unwrap()
}

/// A chunk: `{type, flags, stored length, raw length, CRC-32}` and the stored bytes.
pub fn chunk(kind: &str, raw: &[u8], deflated: bool) -> Vec<u8> {
    let stored = if deflated { deflate(raw) } else { raw.to_vec() };
    let mut out = Vec::with_capacity(20 + stored.len());
    out.extend_from_slice(kind.as_bytes());
    out.extend_from_slice(&(if deflated { 1u32 } else { 0 }).to_le_bytes());
    out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out.extend_from_slice(&crc32(&stored).to_le_bytes());
    out.extend_from_slice(&stored);
    out
}

/// A file header: the magic, format 1.0, a 32-byte header, the game's uid.
pub fn header(uid_byte: u8) -> Vec<u8> {
    let mut header = vec![0u8; 32];
    header[..8].copy_from_slice(&MAGIC);
    header[8..10].copy_from_slice(&1u16.to_le_bytes());
    header[12..16].copy_from_slice(&32u32.to_le_bytes());
    header[16..32].fill(uid_byte);
    header
}

/// The trailer: "BRPT", the ENDG chunk's offset, the last frame, the CRC-32 of these 12 bytes.
pub fn trailer(endg_offset: u32, last_frame: u32) -> Vec<u8> {
    let mut t = Vec::with_capacity(16);
    t.extend_from_slice(b"BRPT");
    t.extend_from_slice(&endg_offset.to_le_bytes());
    t.extend_from_slice(&last_frame.to_le_bytes());
    let crc = crc32(&t);
    t.extend_from_slice(&crc.to_le_bytes());
    t
}

/// A new empty folder under the system's temporary folder, removed when dropped (`mkdtemp`).
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!("{prefix}{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    pub fn root(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A golden file of this crate (tests/golden/<name>.json).
pub fn golden(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn base64(text: &str) -> Vec<u8> {
    ppo_ipc::js::base64_decode(text).expect("base64")
}

/// Compares what Rust computed with what the TypeScript computed, both written as the page's bridge
/// writes values (`ipc_stringify`: numbers JavaScript's way, `undefined` and NaN tagged), so a
/// difference in a digit, a key or the order of keys fails. Collects the failures of a file's cases.
#[derive(Default)]
pub struct Diffs {
    pub cases: usize,
    pub failed: Vec<String>,
}

impl Diffs {
    pub fn check(&mut self, case: &str, ours: &Value, theirs: &Value) {
        self.cases += 1;
        let ours = ppo_replays::js::ipc_stringify(ours);
        let theirs = ppo_replays::js::ipc_stringify(theirs);
        if ours != theirs {
            let at = ours.bytes().zip(theirs.bytes()).position(|(a, b)| a != b).unwrap_or(ours.len().min(theirs.len()));
            let cut = |s: &str| -> String {
                let from = at.saturating_sub(120);
                let chars: String = s.chars().skip(s[..floor_char(s, from)].chars().count()).take(300).collect();
                chars
            };
            self.failed.push(format!("{case}\n   rust: ...{}\n     ts: ...{}", cut(&ours), cut(&theirs)));
        }
    }

    pub fn finish(self, what: &str) {
        if !self.failed.is_empty() {
            let shown: Vec<&String> = self.failed.iter().take(12).collect();
            panic!("{what}: {} of {} cases differ from the TypeScript:\n{}", self.failed.len(), self.cases, shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
        }
        assert!(self.cases > 0, "{what}: no cases");
    }
}

fn floor_char(s: &str, mut at: usize) -> usize {
    at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}
