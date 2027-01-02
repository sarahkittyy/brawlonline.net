//! The per-frame fighter state highlights and stats need, from a `.brep`'s recorded fighter memory
//! (FTSP/FTRM) and pads (FRMS) (docs/design/replays.md §4; the prototype's timeline.py). A frame's
//! fighter memory is 2,256 bytes a player; only ~48 of them and 10 pad bytes are decoded here: each
//! chunk's rows are XORed with the row before (byte by byte), so the wanted bytes are XOR-accumulated
//! on their own and the rest is skipped.
//!
//! Fields (docs/brawl-memory-map.md): damage f32 ftOwner+0x24, stocks s32 ftOwner+0x34, status kind
//! s32 soStatusModule+0x34, animation frame f32 soMotionModule+0x40, motion kind s32
//! soMotionModule+0x58, the attacker's ftEntry id soDamageModuleImpl+0x84 (m_attackerInfo's indirect
//! entry id), the player's own id ftEntry+0x04; for stats also position x/y f32 soPostureModule+0xC
//! / +0x10, ftKind u32 Fighter+0x110 and P+'s L-cancel counters (block `lCancel`: aerial landings
//! f32 +0, L-cancelled f32 +4; files from before 2026-11-08 have none: zeros), and a hash of the
//! words a hit writes (HIT_FIELDS). Pads (gfPadStatus): buttons u32 +0x0 (GameCube bits), stick s8
//! +0x30/+0x31 (full tilt ±127), C-stick +0x32/+0x33, L/R analog u8 +0x34/+0x35. All big-endian.
//!
//! A replay is a file anyone can share: sizes are checked before anything is read, every chunk's
//! CRC is checked and nothing is inflated past its stated (bounded) size.

use crate::js::{self, integer_in, Json};
use ppo_common::node_error::NodeError as NodeFsError;
use crate::replay_format::{
    crc32, four_cc, is_game_build, u32_le, CHUNK_HEADER, FLAG_CRITICAL, FLAG_DEFLATE, HEADER_SIZE, MAGIC,
    MAX_FILE_SIZE, TRAILER_MAGIC, TRAILER_SIZE,
};
use ppo_common::node_zlib::inflate_sync;
use std::collections::HashMap;
use std::fmt;

const MAX_CHUNK_RAW: usize = 4 * 1024 * 1024;
const MAX_JSON: usize = 64 * 1024;
const MAX_CHUNKS: usize = 20_000;
const PORTS: usize = 4;
pub const PAD_SIZE: usize = 0x40;
/// Bytes of a pad kept per frame: buttons (0x0-0x3), sticks and triggers (0x30-0x35).
pub const PAD_KEPT: usize = 10;
/// 2 hours at 60 frames a second: more than any game.
const MAX_FRAMES: u64 = 2 * 60 * 60 * 60;

const CHUNK_INFO: u32 = four_cc(b"INFO");
const CHUNK_FTSP: u32 = four_cc(b"FTSP");
const CHUNK_FRMS: u32 = four_cc(b"FRMS");
const CHUNK_FTRM: u32 = four_cc(b"FTRM");
const CHUNK_AFTR: u32 = four_cc(b"AFTR");
/// Frames of buttons after the end a file may hold (Dolphin's AFTER_MAX_FRAMES).
const MAX_AFTER_FRAMES: usize = 30 * 60;

/// A `ReplayFramesError`: its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFramesError(pub String);

impl fmt::Display for ReplayFramesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReplayFramesError {}

/// What `readTimeline` throws: a `ReplayFramesError`, or Node's error for a file it cannot read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadTimelineError {
    Frames(ReplayFramesError),
    Fs(NodeFsError),
}

impl ReadTimelineError {
    /// The error's `message`.
    pub fn message(&self) -> &str {
        match self {
            ReadTimelineError::Frames(e) => &e.0,
            ReadTimelineError::Fs(e) => &e.message,
        }
    }

    /// `error instanceof ReplayFramesError`.
    pub fn is_replay_frames_error(&self) -> bool {
        matches!(self, ReadTimelineError::Frames(_))
    }
}

impl fmt::Display for ReadTimelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ReadTimelineError {}

impl From<ReplayFramesError> for ReadTimelineError {
    fn from(e: ReplayFramesError) -> Self {
        ReadTimelineError::Frames(e)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimelinePlayer {
    /// Among the recorded fighters.
    pub index: usize,
    /// 1-4.
    pub port: i64,
    pub display_name: String,
    pub connect_code: String,
    pub character_id: i64,
    pub costume: i64,
    pub team_id: Option<i64>,
    pub entry_id: u32,
    /// On the computer that recorded it: the recorder, and every player of an offline game who is no CPU.
    pub local: bool,
}

/// The recording player's buttons after the match's last frame (the AFTR chunk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct After {
    pub port: i64,
    pub buttons: Vec<u16>,
}

/// Per player (the recorded fighters, in port order), per frame (from `first_frame`).
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    pub first_frame: i64,
    pub frames: usize,
    pub players: Vec<TimelinePlayer>,
    /// The recording player's port (INFO's recorder), or None.
    pub recorder_port: Option<i64>,
    pub is_teams: bool,
    /// The stage id (INFO's, its game's), or None.
    pub stage_id: Option<i64>,
    /// The build it was played on (INFO's `gameBuild`), or None (none: Project+'s).
    pub game_build: Option<String>,
    pub damage: Vec<Vec<f32>>,
    pub stocks: Vec<Vec<i32>>,
    pub status: Vec<Vec<i32>>,
    pub attacker: Vec<Vec<u32>>,
    pub anim: Vec<Vec<f32>>,
    pub motion: Vec<Vec<i32>>,
    pub x: Vec<Vec<f32>>,
    pub y: Vec<Vec<f32>>,
    /// The active Fighter's ftKind (it changes with Zelda/Sheik, Pokémon Trainer).
    pub kind: Vec<Vec<u32>>,
    /// P+'s counts of aerial landings and of those L-cancelled, per fighter instance; zeros in a
    /// file from before the counters (2026-11-08).
    pub aerial_landings: Vec<Vec<f32>>,
    pub l_cancels: Vec<Vec<f32>>,
    /// A hash of the words a hit writes in the fighter's memory (HIT_FIELDS), or None (a file
    /// without those blocks): it changes on the frames a hit lands (or the frame after), and not on
    /// damage from no one, such as the 1% a second of Brawl's off-screen bubble.
    pub hit_record: Option<Vec<Vec<u32>>>,
    /// PAD_KEPT bytes a frame: pad bytes 0x0-0x3, then 0x30-0x35. (Always `frames * PAD_KEPT` long:
    /// a port with fighter memory and no pads in a game of over 64 seconds reads as 0 past what the
    /// file has.)
    pub pads: Vec<Vec<u8>>,
    /// The recording player's buttons (the low 16 bits of the pad's +0x0) a frame from the frame
    /// after the last, while the game still showed the match's end (GAME!), or None: the file's
    /// AFTR chunk (ReplayRecorder.h AfterEnd, since 2026-11-14), written when a button was down
    /// there.
    pub after: Option<After>,
}

/// The wanted bytes of a fighter block, by field: (block name, offset in the block, needed). A file
/// without an unneeded field's block (lCancel: recorded since 2026-11-08) leaves it zero.
const FIELDS: [(&str, i64, bool); 12] = [
    ("entry", 0x04, true),     // entry id
    ("owner", 0x24, true),     // damage
    ("owner", 0x34, true),     // stocks
    ("status", 0x34, true),    // status kind
    ("damage", 0x84, true),    // attacker's entry id
    ("motion", 0x40, true),    // animation frame
    ("motion", 0x58, true),    // motion kind
    ("posture", 0x0c, true),   // x
    ("posture", 0x10, true),   // y
    ("fighter", 0x110, true),  // ftKind
    ("lCancel", 0x0, false),   // aerial landings
    ("lCancel", 0x4, false),   // L-cancelled
];
const F_HIT: usize = FIELDS.len();
const F_ENTRY: usize = 0;
const F_DAMAGE: usize = 1;
const F_STOCKS: usize = 2;
const F_STATUS: usize = 3;
const F_ATTACKER: usize = 4;
const F_ANIM: usize = 5;
const F_MOTION: usize = 6;
const F_X: usize = 7;
const F_Y: usize = 8;
const F_KIND: usize = 9;
const F_LANDINGS: usize = 10;
const F_LCANCELS: usize = 11;
const ALL_FIELDS_LEN: usize = FIELDS.len() + 18;
const PAD_BYTES: [usize; PAD_KEPT] = [0, 1, 2, 3, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35];

/// FIELDS, then the words a hit writes in the victim's memory (BrawlHeaders): soStopModuleImpl's
/// hitlag (m_hitStopRealFrame +0x10) and its flags (+0x1C: m_isStop, m_isHit, m_isDamage),
/// soDamageModuleImpl's m_attackerInfo (+0x64-+0x8B: what hit, directly and for whom, and when that
/// clears) and soCollisionHitModuleImpl's +0x50-+0x67. In 672 replays of 2026-10/11, 53,142 of
/// 59,683 damage rises wrote one of them on their frame or the next; those that wrote none were
/// throws (the victim held the frame before), a multi-hit's repeats, a hit on a sleeping fighter,
/// and damage from no one: the off-screen bubble's 1% a second, some stages' damage.
fn all_fields() -> Vec<(&'static str, i64, bool)> {
    let mut fields: Vec<(&'static str, i64, bool)> = FIELDS.to_vec();
    fields.push(("stop", 0x10, false));
    fields.push(("stop", 0x1c, false));
    fields.extend((0..10).map(|i| ("damage", 0x64 + 4 * i, false)));
    fields.extend((0..6).map(|i| ("collisionHit", 0x50 + 4 * i, false)));
    debug_assert_eq!(fields.len(), ALL_FIELDS_LEN);
    fields
}

/// `typeof v === "string" ? Array.from(v).slice(0, max).join("") : ""`.
fn str_max(v: &Json, max: usize) -> String {
    v.as_str().map(|s| s.chars().take(max).collect()).unwrap_or_default()
}

/// A build key ("<folder>:<32 hex digits>", replay_format.rs `gameBuild`), or None.
fn build_of(v: &Json) -> Option<String> {
    v.as_str().filter(|s| is_game_build(s)).map(str::to_string)
}

/// The chunk's JSON as an object, `{}` for anything else.
fn parse_json(raw: &[u8]) -> Json {
    js::json_parse(&js::utf8_to_string(raw)).filter(Json::is_object).unwrap_or(Json::Object(Vec::new()))
}

struct Chunk {
    kind: u32,
    raw: Vec<u8>,
}

/// The file's chunks, CRC-checked and inflated (a damaged chunk ends the list: what came before stays).
struct Chunks<'a> {
    data: &'a [u8],
    end: usize,
    off: usize,
    n: usize,
}

fn chunks(data: &[u8]) -> Result<Chunks<'_>, ReplayFramesError> {
    if data.len() < HEADER_SIZE || data[..8] != MAGIC {
        return Err(ReplayFramesError("not a Brawl Online replay".into()));
    }
    if u16::from_le_bytes([data[8], data[9]]) != 1 {
        return Err(ReplayFramesError("replay format is newer than this launcher".into()));
    }
    let header_size = u32_le(data, 12) as usize;
    if !(HEADER_SIZE..=4096).contains(&header_size) {
        return Err(ReplayFramesError("damaged replay header".into()));
    }
    let mut end = data.len();
    if data.len() >= header_size + TRAILER_SIZE {
        let t = &data[data.len() - TRAILER_SIZE..];
        if u32_le(t, 0) == TRAILER_MAGIC && u32_le(t, 12) == crc32(&t[..12]) {
            end -= TRAILER_SIZE;
        }
    }
    Ok(Chunks { data, end, off: header_size, n: 0 })
}

impl Iterator for Chunks<'_> {
    type Item = Chunk;

    fn next(&mut self) -> Option<Chunk> {
        // (A header longer than the file: `end - off` is negative there.)
        if self.n >= MAX_CHUNKS || self.end < self.off || self.end - self.off < CHUNK_HEADER {
            return None;
        }
        self.n += 1;
        let data = self.data;
        let off = self.off;
        let kind = u32_le(data, off);
        let flags = u32_le(data, off + 4);
        let stored_len = u32_le(data, off + 8) as usize;
        let raw_len = u32_le(data, off + 12) as usize;
        let crc = u32_le(data, off + 16);
        let start = off + CHUNK_HEADER;
        let ended = |this: &mut Self| {
            this.n = MAX_CHUNKS;
            None
        };
        if stored_len > self.end - start || raw_len > MAX_CHUNK_RAW || flags & !(FLAG_DEFLATE | FLAG_CRITICAL) != 0 {
            return ended(self);
        }
        let stored = &data[start..start + stored_len];
        self.off = start + stored_len;
        if crc32(stored) != crc {
            return ended(self);
        }
        let raw = if flags & FLAG_DEFLATE != 0 {
            // (Node refuses a `maxOutputLength` of 0: a deflated chunk of no bytes ends the list.)
            if raw_len == 0 {
                return ended(self);
            }
            match inflate_sync(stored, raw_len) {
                Some(raw) => raw,
                None => return ended(self),
            }
        } else {
            stored.to_vec()
        };
        if raw.len() != raw_len {
            return ended(self);
        }
        Some(Chunk { kind, raw })
    }
}

fn popcount(ports: u8) -> usize {
    (0..PORTS).filter(|p| (ports >> p) & 1 != 0).count()
}

/// A fighter's columns while its frames arrive (a chunk at a time).
#[derive(Default)]
struct Columns {
    damage: Vec<f32>,
    stocks: Vec<i32>,
    status: Vec<i32>,
    attacker: Vec<u32>,
    anim: Vec<f32>,
    motion: Vec<i32>,
    entry: Vec<u32>,
    x: Vec<f32>,
    y: Vec<f32>,
    kind: Vec<u32>,
    landings: Vec<f32>,
    l_cancels: Vec<f32>,
    hit: Vec<u32>,
}

/// The timeline of a replay's bytes. An error when it has no fighter memory (a damaged or an older
/// file).
pub fn decode_timeline(data: &[u8]) -> Result<Timeline, ReplayFramesError> {
    let fields = all_fields();
    let mut info = Json::Object(Vec::new());
    let mut spec: Option<HashMap<String, i64>> = None;
    let mut block: u64 = 0;
    let mut fighter_ports: u8 = 0;
    let mut fighter_frames: u64 = 0;
    let mut first_frame: i64 = -1;
    let mut pad_frames: u64 = 0;
    let mut pad_ports: u8 = 0;
    let mut cols: Vec<Columns> = Vec::new();
    let mut pads: Vec<Vec<u8>> = vec![Vec::new(); PORTS];
    let mut field_offsets: Vec<i64> = Vec::new();
    let mut hit_recorded = false;
    let mut after: Option<After> = None;

    for Chunk { kind, raw } in chunks(data)? {
        if kind == CHUNK_INFO && raw.len() <= MAX_JSON {
            info = parse_json(&raw);
        } else if kind == CHUNK_AFTR && raw.len() <= MAX_JSON {
            after = parse_after(&parse_json(&raw));
        } else if kind == CHUNK_FTSP && raw.len() <= MAX_JSON {
            let json = parse_json(&raw);
            let mut map = HashMap::new();
            for b in json.get("blocks").as_array().unwrap_or(&[]) {
                let o = b.obj();
                let name = str_max(o.get("name"), 32);
                let offset = integer_in(o.get("offset"), 0.0, 65536.0);
                let size = integer_in(o.get("size"), 0.0, 65536.0);
                if let (false, Some(offset), Some(size)) = (name.is_empty(), offset, size) {
                    map.insert(name.clone(), offset);
                    map.insert(format!("{name}.size"), size);
                }
            }
            spec = Some(map);
        } else if kind == CHUNK_FRMS {
            if raw.len() < 8 {
                break;
            }
            let first = u32_le(&raw, 0) as i64;
            let count = u16::from_le_bytes([raw[4], raw[5]]) as u64;
            let ports = raw[6] & 0xf;
            if pad_frames == 0 {
                first_frame = first;
                pad_ports = ports;
            }
            if first != first_frame + pad_frames as i64 || ports != pad_ports || pad_frames + count > MAX_FRAMES {
                break;
            }
            if 8 + popcount(ports) as u64 * count * PAD_SIZE as u64 > raw.len() as u64 {
                break;
            }
            let count = count as usize;
            let mut off = 8;
            for (port, col) in pads.iter_mut().enumerate() {
                if (ports >> port) & 1 == 0 {
                    continue;
                }
                col.resize((pad_frames as usize + count) * PAD_KEPT, 0);
                let mut acc = [0u8; PAD_KEPT];
                for f in 0..count {
                    let row = off + f * PAD_SIZE;
                    let dst = (pad_frames as usize + f) * PAD_KEPT;
                    for k in 0..PAD_KEPT {
                        acc[k] ^= raw[row + PAD_BYTES[k]];
                        col[dst + k] = acc[k];
                    }
                }
                off += count * PAD_SIZE;
            }
            pad_frames += count as u64;
        } else if kind == CHUNK_FTRM {
            let Some(spec) = spec.as_ref().filter(|_| raw.len() >= 16) else {
                break;
            };
            let first = u32_le(&raw, 0) as i64;
            let count = u32_le(&raw, 4) as u64;
            let ports = raw[8] & 0xf;
            let block_size = u32_le(&raw, 12) as u64;
            if fighter_frames == 0 {
                block = block_size;
                fighter_ports = ports;
                field_offsets = Vec::with_capacity(fields.len());
                for (name, at, needed) in &fields {
                    let base = spec.get(*name).copied();
                    let size = spec.get(&format!("{name}.size")).copied().unwrap_or(0);
                    match base {
                        Some(base) if at + 4 <= size && (base + at + 4) as u64 <= block => field_offsets.push(base + at),
                        _ if !needed => field_offsets.push(-1),
                        _ => return Err(ReplayFramesError(format!("no {name} block in the fighter memory"))),
                    }
                }
                cols = (0..popcount(ports)).map(|_| Columns::default()).collect();
                hit_recorded = field_offsets[F_HIT..].iter().all(|o| *o >= 0);
            }
            if block_size != block
                || ports != fighter_ports
                || first != first_frame + fighter_frames as i64
                || fighter_frames + count > MAX_FRAMES
                || 16 + cols.len() as u128 * count as u128 * block as u128 > raw.len() as u128
            {
                break;
            }
            let count = count as usize;
            let block = block as usize;
            let total = fighter_frames as usize + count;
            let mut off = 16;
            for c in cols.iter_mut() {
                c.damage.resize(total, 0.0);
                c.stocks.resize(total, 0);
                c.status.resize(total, 0);
                c.attacker.resize(total, 0);
                c.anim.resize(total, 0.0);
                c.motion.resize(total, 0);
                c.entry.resize(total, 0);
                c.x.resize(total, 0.0);
                c.y.resize(total, 0.0);
                c.kind.resize(total, 0);
                c.landings.resize(total, 0.0);
                c.l_cancels.resize(total, 0.0);
                c.hit.resize(total, 0);
                let mut acc = [0u8; ALL_FIELDS_LEN * 4];
                let word = |acc: &[u8; ALL_FIELDS_LEN * 4], k: usize| {
                    u32::from_be_bytes([acc[k * 4], acc[k * 4 + 1], acc[k * 4 + 2], acc[k * 4 + 3]])
                };
                for f in 0..count {
                    let row = off + f * block;
                    for (k, offset) in field_offsets.iter().enumerate() {
                        if *offset < 0 {
                            continue;
                        }
                        let src = row + *offset as usize;
                        let a = k * 4;
                        acc[a] ^= raw[src];
                        acc[a + 1] ^= raw[src + 1];
                        acc[a + 2] ^= raw[src + 2];
                        acc[a + 3] ^= raw[src + 3];
                    }
                    let i = fighter_frames as usize + f;
                    c.entry[i] = word(&acc, F_ENTRY);
                    c.damage[i] = f32::from_bits(word(&acc, F_DAMAGE));
                    c.stocks[i] = word(&acc, F_STOCKS) as i32;
                    c.status[i] = word(&acc, F_STATUS) as i32;
                    c.attacker[i] = word(&acc, F_ATTACKER);
                    c.anim[i] = f32::from_bits(word(&acc, F_ANIM));
                    c.motion[i] = word(&acc, F_MOTION) as i32;
                    c.x[i] = f32::from_bits(word(&acc, F_X));
                    c.y[i] = f32::from_bits(word(&acc, F_Y));
                    c.kind[i] = word(&acc, F_KIND);
                    c.landings[i] = f32::from_bits(word(&acc, F_LANDINGS));
                    c.l_cancels[i] = f32::from_bits(word(&acc, F_LCANCELS));
                    if hit_recorded {
                        let mut h: u32 = 0x811c_9dc5;
                        for k in F_HIT..ALL_FIELDS_LEN {
                            h = (h ^ word(&acc, k)).wrapping_mul(0x0100_0193);
                        }
                        c.hit[i] = h;
                    }
                }
                off += count * block;
            }
            fighter_frames += count as u64;
        }
    }
    if fighter_frames == 0 || cols.is_empty() {
        return Err(ReplayFramesError("the replay has no fighter memory".into()));
    }

    let frames = fighter_frames as usize;
    let recorded: Vec<usize> = (0..PORTS).filter(|p| (fighter_ports >> p) & 1 != 0).collect();
    let mut info_players: HashMap<i64, &Json> = HashMap::new();
    for p in info.get("players").as_array().unwrap_or(&[]).iter().take(PORTS) {
        let o = p.obj();
        if let Some(port) = integer_in(o.get("port"), 1.0, PORTS as f64) {
            info_players.insert(port, o);
        }
    }
    let empty = Json::Object(Vec::new());
    let recorder_port = integer_in(info.get("recorder").obj().get("port"), 1.0, PORTS as f64);
    let offline = info.get("mode").as_str() == Some("offline");
    let players: Vec<TimelinePlayer> = recorded
        .iter()
        .enumerate()
        .map(|(index, port0)| {
            let port = *port0 as i64 + 1;
            let meta = info_players.get(&port).copied().unwrap_or(&empty);
            let display_name = str_max(meta.get("displayName"), 32);
            let cpu = integer_in(meta.get("cpu"), 0.0, 255.0).is_some();
            TimelinePlayer {
                index,
                port,
                display_name: match display_name.is_empty() {
                    true if cpu => "CPU".into(),
                    true => format!("P{port}"),
                    false => display_name,
                },
                connect_code: str_max(meta.get("connectCode"), 16),
                character_id: integer_in(meta.get("characterId"), 0.0, 255.0).unwrap_or(0xff),
                costume: integer_in(meta.get("costume"), 0.0, 255.0).unwrap_or(0),
                team_id: integer_in(meta.get("teamId"), 0.0, 2.0),
                entry_id: entry_id(&cols[index].entry),
                local: if offline { !cpu } else { Some(port) == recorder_port },
            }
        })
        .collect();
    let entries: Vec<Vec<u32>> = cols.iter_mut().map(|c| std::mem::take(&mut c.entry)).collect();
    let mut t = Timeline {
        first_frame,
        frames,
        players,
        recorder_port,
        is_teams: matches!(info.get("isTeams"), Json::Bool(true)),
        stage_id: integer_in(info.get("stageId"), 0.0, 65535.0),
        game_build: build_of(info.get("build").obj().get("gameBuild")),
        damage: cols.iter_mut().map(|c| std::mem::take(&mut c.damage)).collect(),
        stocks: cols.iter_mut().map(|c| std::mem::take(&mut c.stocks)).collect(),
        status: cols.iter_mut().map(|c| std::mem::take(&mut c.status)).collect(),
        attacker: cols.iter_mut().map(|c| std::mem::take(&mut c.attacker)).collect(),
        anim: cols.iter_mut().map(|c| std::mem::take(&mut c.anim)).collect(),
        motion: cols.iter_mut().map(|c| std::mem::take(&mut c.motion)).collect(),
        x: cols.iter_mut().map(|c| std::mem::take(&mut c.x)).collect(),
        y: cols.iter_mut().map(|c| std::mem::take(&mut c.y)).collect(),
        kind: cols.iter_mut().map(|c| std::mem::take(&mut c.kind)).collect(),
        aerial_landings: cols.iter_mut().map(|c| std::mem::take(&mut c.landings)).collect(),
        l_cancels: cols.iter_mut().map(|c| std::mem::take(&mut c.l_cancels)).collect(),
        hit_record: if hit_recorded { Some(cols.iter_mut().map(|c| std::mem::take(&mut c.hit)).collect()) } else { None },
        // (The pads cover the same frames: FTRM and FRMS are written together.)
        pads: recorded
            .iter()
            .map(|p| {
                let mut kept = if pad_frames >= frames as u64 { pads[*p].clone() } else { Vec::new() };
                kept.resize(frames * PAD_KEPT, 0);
                kept
            })
            .collect(),
        after,
    };
    hold_unrecorded(&mut t, &entries);
    Ok(t)
}

/// AFTR's {"port", "frames", "buttons": [[frame, buttons], ...]} (a pair where they change), per frame.
fn parse_after(o: &Json) -> Option<After> {
    let port = integer_in(o.get("port"), 1.0, PORTS as f64)?;
    let frames = integer_in(o.get("frames"), 1.0, MAX_AFTER_FRAMES as f64)? as usize;
    let changes = o.get("buttons").as_array()?;
    let mut buttons = vec![0u16; frames];
    let mut from: i64 = -1;
    let mut value: u16 = 0;
    for change in changes.iter().take(MAX_AFTER_FRAMES) {
        let pair = change.as_array()?;
        let at = integer_in(pair.first().unwrap_or(&Json::Null), 0.0, frames as f64 - 1.0)?;
        let held = integer_in(pair.get(1).unwrap_or(&Json::Null), 0.0, 65535.0)?;
        if at <= from {
            return None;
        }
        buttons[from.max(0) as usize..at as usize].fill(value);
        from = at;
        value = held as u16;
    }
    if from < 0 {
        return None;
    }
    buttons[from as usize..].fill(value);
    Some(After { port, buttons })
}

/// The frames a fighter's memory was not read on (zeros: its ftEntry did not resolve, between a KO
/// and the respawn, and on the last frame of a game that ended in a disconnect or a desync) keep its
/// last recorded values: no stock is lost there and found again, and nobody is KO'd at the end.
fn hold_unrecorded(t: &mut Timeline, entries: &[Vec<u32>]) {
    for (i, ids) in entries.iter().enumerate() {
        for f in 1..t.frames {
            if ids[f] == 0 {
                t.damage[i][f] = t.damage[i][f - 1];
                t.stocks[i][f] = t.stocks[i][f - 1];
                t.status[i][f] = t.status[i][f - 1];
                t.attacker[i][f] = t.attacker[i][f - 1];
                t.anim[i][f] = t.anim[i][f - 1];
                t.motion[i][f] = t.motion[i][f - 1];
                t.x[i][f] = t.x[i][f - 1];
                t.y[i][f] = t.y[i][f - 1];
                t.kind[i][f] = t.kind[i][f - 1];
                t.aerial_landings[i][f] = t.aerial_landings[i][f - 1];
                t.l_cancels[i][f] = t.l_cancels[i][f - 1];
                if let Some(hit) = t.hit_record.as_mut() {
                    hit[i][f] = hit[i][f - 1];
                }
            }
        }
    }
}

/// A fighter's ftEntry id: the most common nonzero value's low 16 bits win (zeros where the entry
/// did not resolve), and the first value with them is the id (as timeline.py).
fn entry_id(ids: &[u32]) -> u32 {
    let mut counts: HashMap<u32, u64> = HashMap::new();
    for id in ids {
        if *id != 0 {
            *counts.entry(id & 0xffff).or_insert(0) += 1;
        }
    }
    // (The most frames; of two with as many, the lower: the same whatever the order they are met in.)
    let Some((best, _)) = counts.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))) else {
        return 0;
    };
    ids.iter().copied().find(|id| *id != 0 && id & 0xffff == *best).unwrap_or(0)
}

/// Reads and decodes a replay file.
pub fn read_timeline(full_path: &str) -> Result<Timeline, ReadTimelineError> {
    let meta = ppo_common::fs_stat::metadata(full_path).map_err(|e| ReadTimelineError::Fs(NodeFsError::from_io(&e, "stat", full_path)))?;
    if meta.len() > MAX_FILE_SIZE {
        return Err(ReplayFramesError("the file is too large to be a replay".into()).into());
    }
    if meta.is_dir() {
        return Err(ReadTimelineError::Fs(NodeFsError::is_a_directory("read")));
    }
    let data = std::fs::read(full_path).map_err(|e| ReadTimelineError::Fs(NodeFsError::from_io(&e, "open", full_path)))?;
    Ok(decode_timeline(&data)?)
}
