//! What the tests share: a replay's chunks as Dolphin writes them, a folder of their own, and the
//! golden files (recorded reference answers).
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

/// "123ms" is "Nms", and "(123 files/sec" and "(avg 123 files/sec" have N: the times taken.
pub fn without_times(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_')) {
            let mut end = i;
            while end < chars.len() && chars[end].is_ascii_digit() {
                end += 1;
            }
            let after: String = chars[end..].iter().take(3).collect();
            let word_ends = |n: usize| chars.get(end + n).is_none_or(|c| !(c.is_alphanumeric() || *c == '_'));
            if after.starts_with("ms") && word_ends(2) {
                out.push('N');
                i = end;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    for prefix in ["(", "(avg "] {
        let mut from = 0;
        while let Some(at) = out[from..].find(" files/sec") {
            let at = from + at;
            let start = out[..at].rfind(prefix).map(|p| p + prefix.len());
            if let Some(start) = start {
                let number = &out[start..at];
                if number == "Infinity" || number == "NaN" || (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())) {
                    out.replace_range(start..at, "N");
                    from = start + 1 + " files/sec".len();
                    continue;
                }
            }
            from = at + 1;
        }
    }
    out
}

/// Fields the answers gained after the recordings were made (the TypeScript launcher had none of them): a game's
/// `sessionId` and `gameNumber` and a player's `userId` (Matches & Replays, docs/design/match-history-and-replays.md).
/// Left out of ours where the recorded object has no such key; record_mapper.rs's own test covers them.
const ADDED_SINCE_RECORDING: [&str; 3] = ["sessionId", "gameNumber", "userId"];

/// `ours` without the [`ADDED_SINCE_RECORDING`] keys that `theirs` has not, at every depth both share.
pub fn without_added_fields(ours: &Value, theirs: &Value) -> Value {
    match (ours, theirs) {
        (Value::Object(o), Value::Object(t)) => Value::Object(
            o.iter()
                .filter(|(k, _)| !(ADDED_SINCE_RECORDING.contains(&k.as_str()) && !t.contains_key(k.as_str())))
                .map(|(k, v)| (k.clone(), t.get(k).map_or_else(|| v.clone(), |tv| without_added_fields(v, tv))))
                .collect(),
        ),
        (Value::Array(o), Value::Array(t)) => {
            Value::Array(o.iter().enumerate().map(|(i, v)| t.get(i).map_or_else(|| v.clone(), |tv| without_added_fields(v, tv))).collect())
        }
        _ => ours.clone(),
    }
}

/// Compares what the crate computed with the recorded answer, both written as the page's bridge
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
        let ours = ppo_replays::js::ipc_stringify(&without_added_fields(ours, theirs));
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

    /// As `check`, for a case whose expected answer may be Windows' (the golden files were recorded
    /// on Windows): on macOS and Linux a difference in such a case is not a failure, and the case is
    /// printed.
    #[allow(dead_code)]
    pub fn check_unless_windows_answer(&mut self, case: &str, ours: &Value, theirs: &Value, windows_answer: bool) {
        if cfg!(not(windows)) && windows_answer {
            self.cases += 1;
            if ppo_replays::js::ipc_stringify(&without_added_fields(ours, theirs)) != ppo_replays::js::ipc_stringify(theirs) {
                eprintln!("not compared on this system (Windows' answer): {case}");
            }
            return;
        }
        self.check(case, ours, theirs);
    }

    pub fn finish(self, what: &str) {
        if !self.failed.is_empty() {
            let shown: Vec<&String> = self.failed.iter().take(12).collect();
            panic!("{what}: {} of {} cases differ from the recorded answers:\n{}", self.failed.len(), self.cases, shown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"));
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

// ---------------------------------------------------------------------------------------------
// A replay with fighter memory
// ---------------------------------------------------------------------------------------------

// A replay as Dolphin writes it (ReplayFile.cpp, ReplayRecorder.cpp): header, INFO, FTSP, then
// FRMS + FTRM chunks of 60 frames, each row XORed with the one before in its chunk.
const BLOCKS: &str = concat!(
    r#"{"name":"entry","offset":0,"size":128},{"name":"owner","offset":128,"size":256},"#,
    r#"{"name":"motion","offset":384,"size":368},{"name":"damage","offset":752,"size":172},"#,
    r#"{"name":"status","offset":924,"size":164},{"name":"posture","offset":1088,"size":120},"#,
    r#"{"name":"fighter","offset":1208,"size":384}"#
);
const BLOCK: usize = 1592;
// P+'s L-cancel counters, recorded since 2026-11-08.
const L_CANCEL_BLOCK: &str = r#"{"name":"lCancel","offset":1592,"size":8}"#;
// The rest of what a hit writes (replay_frames.rs HIT_FIELDS): the stop and collision hit modules.
const HIT_BLOCKS: &str = r#"{"name":"stop","offset":1592,"size":36},{"name":"collisionHit","offset":1628,"size":128}"#;
const HIT_BLOCKS_SIZE: usize = 36 + 128;
pub const L_R_Z: u32 = 0x70;
pub const ENTRY_IDS: [u32; 2] = [0x10001, 0x10002];

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FighterFrame {
    pub damage: f32,
    pub stocks: i32,
    pub status: i32,
    pub attacker: u32,
    pub anim: f32,
    pub motion: i32,
    pub x: f32,
    pub y: f32,
    pub kind: u32,
    pub landings: f32,
    pub l_cancels: f32,
    /// soStopModuleImpl's hitlag frames (with `hit_blocks`).
    pub hit_stop: i32,
    /// Not read on this frame (the recorder writes zeros: between lives, a disconnect's last frame).
    pub blank: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub fighters: [FighterFrame; 2],
    pub buttons: [u32; 2],
}

/// `l_cancel`: with the L-cancel counters' block (a file from before 2026-11-08 has none);
/// `hit_blocks`: with the stop and collision hit modules (not with `l_cancel`).
pub fn encode_with(frames: &[Frame], recorder_port: i64, l_cancel: bool, hit_blocks: bool) -> Vec<u8> {
    let info = format!(
        concat!(
            r#"{{"players":[{{"port":1,"displayName":"Alice","connectCode":"ALIC#1","characterId":2,"costume":0,"teamId":null}},"#,
            r#"{{"port":2,"displayName":"Bob","connectCode":"BOB#2","characterId":22,"costume":1,"teamId":null}}],"#,
            r#""recorder":{{"port":{}}},"isTeams":false,"stageId":2}}"#
        ),
        recorder_port
    );
    encode_info(frames, &info, l_cancel, hit_blocks)
}

/// A file with this INFO.
pub fn encode_info(frames: &[Frame], info: &str, l_cancel: bool, hit_blocks: bool) -> Vec<u8> {
    let blocks = if l_cancel {
        format!("{BLOCKS},{L_CANCEL_BLOCK}")
    } else if hit_blocks {
        format!("{BLOCKS},{HIT_BLOCKS}")
    } else {
        BLOCKS.to_string()
    };
    let block = if l_cancel {
        BLOCK + 8
    } else if hit_blocks {
        BLOCK + HIT_BLOCKS_SIZE
    } else {
        BLOCK
    };
    let mut out = vec![0u8; 32];
    out[..8].copy_from_slice(&MAGIC);
    out[8..10].copy_from_slice(&1u16.to_le_bytes());
    out[12..16].copy_from_slice(&32u32.to_le_bytes());
    out.extend(chunk("INFO", info.as_bytes(), false));
    out.extend(chunk("FTSP", format!(r#"{{"bytes":{block},"blocks":[{blocks}]}}"#).as_bytes(), false));
    for (index, rows) in frames.chunks(60).enumerate() {
        let first = (index * 60) as u32;
        let n = rows.len();
        // FRMS: u32 first, u16 count, u8 ports, u8 0, pads per port, checksums, u16 parts.
        let mut frms = vec![0u8; 8 + 2 * n * 0x40 + 4 * n + 2];
        frms[..4].copy_from_slice(&first.to_le_bytes());
        frms[4..6].copy_from_slice(&(n as u16).to_le_bytes());
        frms[6] = 0x3;
        // FTRM: u32 first, u32 count, u8 ports, pad, u32 block, the rows per port.
        let mut ftrm = vec![0u8; 16 + 2 * n * block];
        ftrm[..4].copy_from_slice(&first.to_le_bytes());
        ftrm[4..8].copy_from_slice(&(n as u32).to_le_bytes());
        ftrm[8] = 0x3;
        ftrm[12..16].copy_from_slice(&(block as u32).to_le_bytes());
        for p in 0..2 {
            let mut prev_pad = vec![0u8; 0x40];
            let mut prev_row = vec![0u8; block];
            for (f, row) in rows.iter().enumerate() {
                let mut pad = vec![0u8; 0x40];
                pad[..4].copy_from_slice(&row.buttons[p].to_be_bytes());
                let mut r = vec![0u8; block];
                let s = &row.fighters[p];
                let mut put = |at: usize, bytes: [u8; 4]| r[at..at + 4].copy_from_slice(&bytes);
                if !s.blank {
                    put(0x04, ENTRY_IDS[p].to_be_bytes());
                    put(128 + 0x24, s.damage.to_be_bytes());
                    put(128 + 0x34, s.stocks.to_be_bytes());
                    put(384 + 0x40, s.anim.to_be_bytes());
                    put(384 + 0x58, s.motion.to_be_bytes());
                    put(752 + 0x84, s.attacker.to_be_bytes());
                    put(924 + 0x34, s.status.to_be_bytes());
                    put(1088 + 0x0c, s.x.to_be_bytes());
                    put(1088 + 0x10, s.y.to_be_bytes());
                    put(1208 + 0x110, s.kind.to_be_bytes());
                    if l_cancel {
                        put(1592, s.landings.to_be_bytes());
                        put(1592 + 4, s.l_cancels.to_be_bytes());
                    }
                    if hit_blocks {
                        put(1592 + 0x10, s.hit_stop.to_be_bytes());
                    }
                }
                for k in 0..0x40 {
                    frms[8 + p * n * 0x40 + f * 0x40 + k] = pad[k] ^ prev_pad[k];
                }
                for k in 0..block {
                    ftrm[16 + p * n * block + f * block + k] = r[k] ^ prev_row[k];
                }
                prev_pad = pad;
                prev_row = r;
            }
        }
        out.extend(chunk("FRMS", &frms, true));
        out.extend(chunk("FTRM", &ftrm, true));
    }
    out
}

pub fn encode(frames: &[Frame]) -> Vec<u8> {
    encode_with(frames, 1, false, false)
}

pub fn idle(damage: f32) -> FighterFrame {
    FighterFrame { damage, stocks: 3, ..FighterFrame::default() }
}

/// 600 frames: Alice (P1) hits Bob (P2) with `moves` (one motion kind each) every 20 frames from
/// frame 100, 10% each, Bob in hitstun until 30 frames after the last; Alice holds `pressed` for
/// `hold` frames from frame 400.
pub fn game_pressing(moves: &[i32], hold: usize, pressed: u32) -> Vec<Frame> {
    let mut frames = Vec::with_capacity(600);
    let mut bob_damage = 0.0f32;
    let hit_at: Vec<usize> = (0..moves.len()).map(|i| 100 + i * 20).collect();
    let last_hit = hit_at[hit_at.len() - 1];
    for f in 0..600usize {
        if hit_at.contains(&f) {
            bob_damage += 10.0;
        }
        // Alice's move k runs from its hit - 5 to the next one (a new motion: a new move).
        let current = hit_at
            .iter()
            .enumerate()
            .position(|(i, h)| f + 5 >= *h && if i + 1 == hit_at.len() { f < h + 10 } else { f + 5 < hit_at[i + 1] });
        let alice = match current {
            Some(current) => FighterFrame {
                status: 0x24 + (current % 4) as i32,
                motion: moves[current],
                anim: (f + 5 - hit_at[current]) as f32,
                ..idle(0.0)
            },
            None => idle(0.0),
        };
        let bob = FighterFrame {
            status: if f >= 100 && f <= last_hit + 30 { 0x45 } else { 0 },
            attacker: ENTRY_IDS[0],
            ..idle(bob_damage)
        };
        let buttons = [if hold > 0 && f >= 400 && f < 400 + hold { pressed } else { 0 }, 0];
        frames.push(Frame { fighters: [alice, bob], buttons });
    }
    frames
}

pub fn game_holding(moves: &[i32], hold: usize) -> Vec<Frame> {
    game_pressing(moves, hold, L_R_Z)
}

pub fn game(moves: &[i32]) -> Vec<Frame> {
    game_pressing(moves, 0, L_R_Z)
}

/// A log line of the golden file as the launcher writes it: a batch's failed file there has the
/// error the database worker hands over, `{ code: ... }` (tests/golden/batch_error.json), where the
/// recording's database had better-sqlite3's SqliteError. Every such
/// line of the golden files is the players' insert of a file without players, SQLITE_ERROR.
pub fn as_in_the_launcher(line: String) -> String {
    match line.split_once("replay(s):  SqliteError: ") {
        Some((before, message)) => {
            assert_eq!(message, "near \")\": syntax error", "{line}");
            format!("{before}replay(s):  {{ code: 'SQLITE_ERROR' }}")
        }
        None => line,
    }
}
