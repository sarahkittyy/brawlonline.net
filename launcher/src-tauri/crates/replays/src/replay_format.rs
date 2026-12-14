//! Brawl Online replay files (`.brep`, docs/design/replays.md §4), as Dolphin writes them
//! (dolphin/Source/Core/Core/Rollback/ReplayFile.cpp): a 32-byte header, then chunks
//! `{u32 type, u32 flags, u32 stored length, u32 raw length, u32 CRC-32}` + the stored bytes, then
//! a 16-byte trailer once the game has ended. The indexer reads only the metadata: the INFO
//! chunk (always the first, JSON) and the result (ENDG, JSON), which the trailer points at.
//!
//! A replay is a file anyone can share, so everything here is bounded: sizes are checked before
//! anything is read, every chunk's CRC is checked, JSON is parsed only from a checked chunk, and
//! text that ends up on screen is cut to length (React escapes it).
//!
//! The indexer stores Slippi's `ParsedFileInfo` shape (GameStartType/MetadataType); ours fills the
//! fields the browser and the database use.
//!
//! (launcher/src/replays/replay_format.ts)

use crate::js::{self, Json};
use crate::js_date;
use crate::node_fs::{self, NodeFsError};
use crate::node_path;
use crate::zlib::inflate_sync;
use ppo_ipc::js::undefined_if_none;
use serde::Serialize;
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Our replay files.
pub const REPLAY_EXTENSIONS: &[&str] = &[".brep"];

pub fn is_replay_file_name(file_name: &str) -> bool {
    // (`extname(fileName).toLowerCase()`: no letter of ".brep" is the lower case of anything but its
    // own capital.)
    let extension = node_path::extname(file_name).to_ascii_lowercase();
    REPLAY_EXTENSIONS.contains(&extension.as_str())
}

pub(crate) const MAGIC: [u8; 8] = [0x89, 0x42, 0x52, 0x50, 0x0d, 0x0a, 0x1a, 0x0a];
pub(crate) const HEADER_SIZE: usize = 32;
pub(crate) const CHUNK_HEADER: usize = 20;
pub(crate) const TRAILER_SIZE: usize = 16;
pub(crate) const MAX_FILE_SIZE: u64 = 64 * 1024 * 1024;
const MAX_INFO: usize = 64 * 1024;
const MAX_ENDG: usize = 16 * 1024;
pub(crate) const FLAG_DEFLATE: u32 = 1;
pub(crate) const FLAG_CRITICAL: u32 = 2;
/// Slippi counts frames from -123 (the countdown); the browser shows durations that way.
const SLIPPI_FIRST_FRAME: i64 = -123;

pub(crate) const fn four_cc(s: &[u8; 4]) -> u32 {
    s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | (s[3] as u32) << 24
}
const CHUNK_INFO: u32 = four_cc(b"INFO");
const CHUNK_ENDG: u32 = four_cc(b"ENDG");
pub(crate) const TRAILER_MAGIC: u32 = four_cc(b"BRPT");

const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}
static CRC_TABLE: [u32; 256] = crc_table();

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc = CRC_TABLE[((crc ^ byte as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

pub(crate) fn u32_le(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

/// The metadata a replay carries (INFO), as the indexer and the launcher use it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPlayer {
    /// 1-4
    pub port: i64,
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// gmCharacterKind
    pub character_id: i64,
    pub costume: i64,
    pub team_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMeta {
    pub start_time: Option<String>,
    /// "ranked" | "unranked" | "direct" | "teams" | "room" | "twos" | "unknown"
    pub mode: String,
    pub match_id: String,
    pub game_index: i64,
    pub is_teams: bool,
    pub stage_id: Option<i64>,
    pub players: Vec<ReplayPlayer>,
    pub recorder_port: Option<i64>,
    pub start_frame: i64,
    pub stocks: Option<i64>,
    pub minutes: Option<i64>,
    pub sim: Option<i64>,
    pub game: String,
    pub dolphin: String,
    /// The Project+ release it was recorded on (common/pplus_releases.ts), or null when unknown.
    pub pplus_release: Option<String>,
    /// The build of the game it was played on (INFO `build.gameBuild`, Dolphin's Online/GameBuild.h:
    /// "<folder on the SD card>:<hash>"), or null from recordings before the field. A mod of P+
    /// (docs/design/pplus-mods.md) has another folder than "Project+": its replay plays back only on
    /// that mod's card.
    pub game_build: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayEndPlayer {
    pub port: i64,
    pub stocks: i64,
    #[serde(serialize_with = "js::ser_f64")]
    pub damage: f64,
    pub place: Option<i64>,
    pub is_winner: bool,
}

/// The result (ENDG), or null while the game is in progress or after a crash.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayEnd {
    pub end_method: String,
    /// The first and last frames recorded (the frames playback seeks: FRAM's), -1 when unknown.
    pub first_frame: i64,
    pub last_frame: i64,
    pub final_frame: i64,
    /// 1-4; null: none or a draw
    pub winner_port: Option<i64>,
    pub draw: bool,
    pub players: Vec<ReplayEndPlayer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayHeaderInfo {
    /// hex, the same in every player's file of the game
    pub uid: String,
    pub meta: ReplayMeta,
    pub end: Option<ReplayEnd>,
    /// the trailer is there: the game ended and the file is whole
    pub complete: bool,
}

/// Not a replay this launcher can read (`err.message`; its `name` is "Error").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFormatError(pub String);

impl fmt::Display for ReplayFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReplayFormatError {}

/// What reading a replay's file fails with: the file is not a replay, or it could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayReadError {
    Format(ReplayFormatError),
    Fs(NodeFsError),
}

impl ReplayReadError {
    /// `err.message`.
    pub fn message(&self) -> &str {
        match self {
            ReplayReadError::Format(e) => &e.0,
            ReplayReadError::Fs(e) => &e.message,
        }
    }
}

impl fmt::Display for ReplayReadError {
    /// `String(err)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Error: {}", self.message())
    }
}

impl std::error::Error for ReplayReadError {}

impl From<ReplayFormatError> for ReplayReadError {
    fn from(e: ReplayFormatError) -> Self {
        ReplayReadError::Format(e)
    }
}

impl From<NodeFsError> for ReplayReadError {
    fn from(e: NodeFsError) -> Self {
        ReplayReadError::Fs(e)
    }
}

fn num(v: &Json, min: f64, max: f64) -> Option<i64> {
    js::integer_in(v, min, max)
}

fn text_max(v: &Json, max: usize) -> String {
    match v.as_str() {
        Some(s) => s
            .chars()
            .filter(|c| {
                let cp = *c as u32;
                cp >= 0x20
                    && cp != 0x7f
                    && !(0x80..0xa0).contains(&cp)
                    && !(0x202a..=0x202e).contains(&cp)
                    && !(0x2066..=0x2069).contains(&cp)
            })
            .take(max)
            .collect(),
        None => String::new(),
    }
}

/// A chunk at `offset` of `buf`: its type, flags and raw bytes (CRC-checked, inflated), or `None`.
struct Chunk {
    kind: u32,
    raw: Vec<u8>,
    end: usize,
}

fn read_chunk(buf: &[u8], offset: usize, max_raw: usize) -> Option<Chunk> {
    if offset + CHUNK_HEADER > buf.len() {
        return None;
    }
    let kind = u32_le(buf, offset);
    let flags = u32_le(buf, offset + 4);
    let stored_len = u32_le(buf, offset + 8) as usize;
    let raw_len = u32_le(buf, offset + 12) as usize;
    let crc = u32_le(buf, offset + 16);
    let start = offset + CHUNK_HEADER;
    if stored_len > buf.len() - start || raw_len > max_raw || flags & !(FLAG_DEFLATE | FLAG_CRITICAL) != 0 {
        return None;
    }
    let stored = &buf[start..start + stored_len];
    if crc32(stored) != crc {
        return None;
    }
    let raw = if flags & FLAG_DEFLATE != 0 { inflate_sync(stored, max_raw)? } else { stored.to_vec() };
    if raw.len() != raw_len {
        return None;
    }
    Some(Chunk { kind, raw, end: start + stored_len })
}

fn parse_json(raw: &[u8]) -> Option<Json> {
    js::json_parse(&js::utf8_to_string(raw)).filter(Json::is_object)
}

/// `build.gameBuild`'s form: `/^[^:\s]{1,48}:[0-9a-f]{32}$/` (counted in UTF-16 units, as the
/// expression counts without its `u` flag).
pub(crate) fn is_game_build(s: &str) -> bool {
    let Some((folder, hash)) = s.split_once(':') else {
        return false;
    };
    let units = folder.encode_utf16().count();
    (1..=48).contains(&units)
        && !folder.chars().any(is_js_white_space)
        && hash.len() == 32
        && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The expression class `\s`.
fn is_js_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

// TODO(port): use ppo_common::pplus_releases::replay_pplus_release once it is ported
// (common/pplus_releases.ts).
mod pplus_releases {
    /// The last launcher build (CI run) that played Project+ v3.2.0.
    const LAST_V3_2_0_BUILD: u32 = 89;

    fn digits(s: &[u8], max: usize) -> usize {
        s.iter().take(max).take_while(|b| b.is_ascii_digit()).count()
    }

    /// `/^v\d{1,3}\.\d{1,3}(\.\d{1,3})?([a-z][0-9a-z]{0,8})?$/`
    pub fn is_pplus_release(s: &str) -> bool {
        let b = s.as_bytes();
        if b.first() != Some(&b'v') {
            return false;
        }
        let mut i = 1;
        let n = digits(&b[i..], 3);
        if n == 0 {
            return false;
        }
        i += n;
        if b.get(i) != Some(&b'.') {
            return false;
        }
        i += 1;
        let n = digits(&b[i..], 3);
        if n == 0 {
            return false;
        }
        i += n;
        if b.get(i) == Some(&b'.') {
            let n = digits(&b[i + 1..], 3);
            if n == 0 {
                return false;
            }
            i += 1 + n;
        }
        if let Some(c) = b.get(i) {
            if !c.is_ascii_lowercase() {
                return false;
            }
            i += 1;
            let more = b[i..].iter().take(8).take_while(|c| c.is_ascii_digit() || c.is_ascii_lowercase()).count();
            i += more;
        }
        i == b.len()
    }

    /// A replay's P+ release from its INFO `build`, or `None` when it is unknown (a development build).
    pub fn replay_pplus_release(pplus: &str, dolphin: &str) -> Option<String> {
        if is_pplus_release(pplus) {
            return Some(pplus.to_string());
        }
        // /^v0\.1\.(\d{1,6})$/
        let run = dolphin.strip_prefix("v0.1.")?;
        if run.is_empty() || run.len() > 6 || !run.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // (Builds from 90 on write build.pplus once they have it; until then they played v3.2.1.)
        Some(if run.parse::<u32>().ok()? <= LAST_V3_2_0_BUILD { "v3.2.0" } else { "v3.2.1" }.to_string())
    }
}

fn parse_meta(info: &Json) -> ReplayMeta {
    let mut players: Vec<ReplayPlayer> = Vec::new();
    let list = info.get("players").as_array().map(|l| &l[..l.len().min(4)]).unwrap_or(&[]);
    for p in list {
        let o = p.obj();
        let Some(port) = num(o.get("port"), 1.0, 4.0) else {
            continue;
        };
        if players.iter().any(|q| q.port == port) {
            continue;
        }
        players.push(ReplayPlayer {
            port,
            uid: text_max(o.get("uid"), 128),
            display_name: text_max(o.get("displayName"), 32),
            connect_code: text_max(o.get("connectCode"), 16),
            character_id: num(o.get("characterId"), 0.0, 255.0).unwrap_or(0xff),
            costume: num(o.get("costume"), 0.0, 255.0).unwrap_or(0),
            team_id: num(o.get("teamId"), 0.0, 2.0),
        });
    }
    players.sort_by_key(|p| p.port);
    let rules = info.get("rules").obj();
    let build = info.get("build").obj();
    let session = info.get("session").obj();
    let recorder = info.get("recorder").obj();
    let start_time = text_max(info.get("startTime"), 40);
    let mode = text_max(info.get("mode"), 16);
    let game_build = text_max(build.get("gameBuild"), 96);
    ReplayMeta {
        start_time: if !start_time.is_empty() && !js_date::date_parse(&start_time, local_zone()).is_nan() {
            Some(start_time)
        } else {
            None
        },
        mode: if mode.is_empty() { "unknown".into() } else { mode },
        match_id: text_max(info.get("matchId"), 128),
        game_index: num(info.get("gameIndex"), 0.0, 255.0).unwrap_or(1),
        is_teams: info.get("isTeams") == &Json::Bool(true),
        stage_id: num(info.get("stageId"), 0.0, 65535.0),
        players,
        recorder_port: num(recorder.get("port"), 1.0, 4.0),
        start_frame: num(session.get("startFrame"), 0.0, 1000.0).unwrap_or(120),
        stocks: num(rules.get("stocks"), 1.0, 99.0),
        minutes: num(rules.get("timeMinutes"), 0.0, 99.0),
        sim: num(build.get("sim"), 0.0, 4_294_967_295.0),
        game: text_max(build.get("game"), 8),
        dolphin: text_max(build.get("dolphin"), 64),
        pplus_release: pplus_releases::replay_pplus_release(
            &text_max(build.get("pplus"), 16),
            &text_max(build.get("dolphin"), 64),
        ),
        game_build: if is_game_build(&game_build) { Some(game_build) } else { None },
    }
}

/// The zone of this process's local times (read once, as V8 reads it).
pub(crate) fn local_zone() -> &'static chrono_tz::Tz {
    static ZONE: std::sync::OnceLock<chrono_tz::Tz> = std::sync::OnceLock::new();
    ZONE.get_or_init(js_date::local_zone)
}

fn parse_end(endg: &Json) -> ReplayEnd {
    let winner = endg.get("winnerPort");
    let mut players = Vec::new();
    for p in endg.get("players").as_array().map(|l| &l[..l.len().min(4)]).unwrap_or(&[]) {
        let o = p.obj();
        let Some(port) = num(o.get("port"), 1.0, 4.0) else {
            continue;
        };
        players.push(ReplayEndPlayer {
            port,
            stocks: num(o.get("stocks"), -1000.0, 1000.0).unwrap_or(0),
            damage: o.get("damage").as_number().filter(|d| d.is_finite()).unwrap_or(0.0),
            place: num(o.get("place"), 1.0, 4.0),
            is_winner: o.get("isWinner") == &Json::Bool(true),
        });
    }
    let end_method = text_max(endg.get("endMethod"), 16);
    ReplayEnd {
        end_method: if end_method.is_empty() { "unknown".into() } else { end_method },
        first_frame: num(endg.get("firstFrame"), -1.0, 1_000_000.0).unwrap_or(-1),
        last_frame: num(endg.get("lastFrame"), -1.0, 1_000_000.0).unwrap_or(-1),
        final_frame: num(endg.get("finalFrame"), -1.0, 1_000_000.0).unwrap_or(-1),
        winner_port: num(winner, 1.0, 4.0),
        draw: winner.as_str() == Some("draw"),
        players,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The metadata of a replay from its first bytes (`head`, at least the header and the INFO
/// chunk) and its last bytes (`tail`, the trailer and the ENDG chunk before it), with the file's
/// size. Fails with ReplayFormatError when it is not a replay this launcher can read.
pub fn parse_replay_header(head: &[u8], tail: &[u8], size: u64) -> Result<ReplayHeaderInfo, ReplayFormatError> {
    let fail = |message: &str| Err(ReplayFormatError(message.to_string()));
    if size > MAX_FILE_SIZE {
        return fail("the file is too large to be a replay");
    }
    if head.len() < HEADER_SIZE || head[..8] != MAGIC {
        return fail("not a Brawl Online replay");
    }
    let major = u16::from_le_bytes([head[8], head[9]]);
    let header_size = u32_le(head, 12) as usize;
    if major != 1 {
        return Err(ReplayFormatError(format!("replay format {major} is newer than this launcher")));
    }
    if !(HEADER_SIZE..=4096).contains(&header_size) {
        return fail("damaged replay header");
    }
    let uid = hex(&head[16..32]);
    let Some(first) = read_chunk(head, header_size, MAX_INFO).filter(|c| c.kind == CHUNK_INFO) else {
        return fail("damaged replay (no metadata)");
    };
    let Some(info) = parse_json(&first.raw) else {
        return fail("damaged replay (bad metadata)");
    };
    let meta = parse_meta(&info);

    // The trailer: "BRPT", the ENDG chunk's offset, the last frame, CRC-32 of these 12 bytes.
    let mut end: Option<ReplayEnd> = None;
    let mut complete = false;
    if tail.len() >= TRAILER_SIZE && size >= (HEADER_SIZE + TRAILER_SIZE) as u64 {
        let t = &tail[tail.len() - TRAILER_SIZE..];
        if u32_le(t, 0) == TRAILER_MAGIC && u32_le(t, 12) == crc32(&t[..12]) {
            let endg_offset = u32_le(t, 4) as i64;
            let tail_start = size as i64 - tail.len() as i64;
            if endg_offset >= tail_start && endg_offset < size as i64 - TRAILER_SIZE as i64 {
                let body = &tail[..tail.len() - TRAILER_SIZE];
                let chunk = read_chunk(body, (endg_offset - tail_start) as usize, MAX_ENDG);
                let endg = chunk.as_ref().filter(|c| c.kind == CHUNK_ENDG).and_then(|c| parse_json(&c.raw));
                if let (Some(endg), Some(chunk)) = (endg, chunk) {
                    if chunk.end == body.len() {
                        end = Some(parse_end(&endg));
                        complete = true;
                    }
                }
            }
        }
    }
    Ok(ReplayHeaderInfo { uid, meta, end, complete })
}

/// Fills `buf` from `position` of the file with one read's worth (what `handle.read` gives: a
/// whole regular file's bytes; the rest stays zero if the file got shorter meanwhile).
fn read_at(file: &mut File, buf: &mut [u8], position: u64) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(position))?;
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(())
}

/// Reads a replay's metadata from the file (its first 64 KiB and last 16 KiB).
pub fn read_replay_header(full_path: &str) -> Result<ReplayHeaderInfo, ReplayReadError> {
    let mut file = match File::open(full_path) {
        Ok(file) => file,
        // A folder: Node opens it. On Windows it then has no bytes (not a replay); elsewhere the
        // read fails (below).
        Err(_) if cfg!(windows) && std::path::Path::new(full_path).is_dir() => {
            return Ok(parse_replay_header(&[], &[], 0)?);
        }
        Err(e) => return Err(node_fs::node_fs_error(&e, "open", full_path).into()),
    };
    let size = file.metadata().map_err(|e| node_fs::node_fd_error(&e, "fstat"))?.len();
    if size > MAX_FILE_SIZE {
        return Err(ReplayFormatError("the file is too large to be a replay".into()).into());
    }
    let size_usize = size as usize;
    let mut head = vec![0u8; size_usize.min(HEADER_SIZE + CHUNK_HEADER + MAX_INFO)];
    read_at(&mut file, &mut head, 0).map_err(|e| node_fs::node_fd_error(&e, "read"))?;
    let mut tail = vec![0u8; size_usize.min(CHUNK_HEADER + MAX_ENDG + TRAILER_SIZE)];
    let tail_start = size - tail.len() as u64;
    read_at(&mut file, &mut tail, tail_start).map_err(|e| node_fs::node_fd_error(&e, "read"))?;
    Ok(parse_replay_header(&head, &tail, size)?)
}

/// Slippi's `GameStartType`, as far as ours fills it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStartType {
    pub slp_version: String,
    pub is_teams: bool,
    #[serde(rename = "isPAL")]
    pub is_pal: bool,
    #[serde(serialize_with = "undefined_if_none")]
    pub stage_id: Option<i64>,
    /// online
    pub game_mode: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub timer_type: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub starting_timer_seconds: Option<i64>,
    pub players: Vec<GameStartPlayer>,
    pub match_info: MatchInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStartPlayer {
    pub player_index: i64,
    pub port: i64,
    pub character_id: i64,
    pub character_color: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub start_stocks: Option<i64>,
    #[serde(rename = "type")]
    pub kind: i64,
    #[serde(serialize_with = "undefined_if_none")]
    pub team_id: Option<i64>,
    /// Always null.
    pub controller_fix: Option<String>,
    pub nametag: String,
    pub display_name: String,
    pub connect_code: String,
    pub user_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchInfo {
    #[serde(serialize_with = "undefined_if_none")]
    pub match_id: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub session_id: Option<String>,
    pub game_number: i64,
    pub tiebreaker_number: i64,
}

/// Slippi's `MetadataType`, as far as ours fills it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataType {
    #[serde(serialize_with = "undefined_if_none")]
    pub start_at: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub last_frame: Option<i64>,
    pub played_on: String,
}

/// What the indexer stores about a replay file (Slippi's `ParsedFileInfo` shape).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayFileInfo {
    pub filename: String,
    pub size_bytes: u64,
    #[serde(serialize_with = "undefined_if_none")]
    pub birth_time: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub settings: Option<GameStartType>,
    #[serde(serialize_with = "undefined_if_none")]
    pub metadata: Option<MetadataType>,
    pub winner_indices: Vec<i64>,
    /// The Project+ release it was recorded on; null when unknown. (Outer `None`: the file is not
    /// readable as a replay, and the field is not there.)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pplus_release: Option<Option<String>>,
    /// The build it was played on (ReplayMeta `gameBuild`); null from recordings before the field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_build: Option<Option<String>>,
}

/// `settings`, `metadata` and `winnerIndices` of [`ReplayFileInfo`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlippiShapes {
    pub settings: GameStartType,
    pub metadata: MetadataType,
    pub winner_indices: Vec<i64>,
}

/// ReplayHeaderInfo in the shapes of Slippi's indexer (GameStartType, MetadataType).
pub fn to_slippi_shapes(h: &ReplayHeaderInfo) -> SlippiShapes {
    let m = &h.meta;
    let match_id = if m.match_id.is_empty() { None } else { Some(m.match_id.clone()) };
    let settings = GameStartType {
        slp_version: format!("brep-{}", h.meta.sim.unwrap_or(0)),
        is_teams: m.is_teams,
        is_pal: false,
        stage_id: m.stage_id,
        game_mode: 8,
        timer_type: None,
        starting_timer_seconds: m.minutes.filter(|minutes| *minutes != 0).map(|minutes| minutes * 60),
        players: m
            .players
            .iter()
            .map(|p| GameStartPlayer {
                player_index: p.port - 1,
                port: p.port,
                character_id: p.character_id,
                character_color: p.costume,
                start_stocks: m.stocks,
                kind: 0,
                team_id: p.team_id,
                controller_fix: None,
                nametag: String::new(),
                display_name: p.display_name.clone(),
                connect_code: p.connect_code.clone(),
                user_id: p.uid.clone(),
            })
            .collect(),
        match_info: MatchInfo {
            match_id: match_id.clone(),
            session_id: match_id,
            game_number: m.game_index,
            tiebreaker_number: 0,
        },
    };
    let last_frame =
        h.end.as_ref().filter(|end| end.last_frame >= 0).map(|end| end.last_frame + m.start_frame + SLIPPI_FIRST_FRAME);
    let metadata = MetadataType { start_at: m.start_time.clone(), last_frame, played_on: "brawlonline".into() };
    // A team battle: every player on the winner's team won.
    let winner_port = h.end.as_ref().and_then(|end| end.winner_port);
    let winner_team =
        if m.is_teams { m.players.iter().find(|p| Some(p.port) == winner_port).and_then(|p| p.team_id) } else { None };
    let winner_indices = match (winner_port, winner_team) {
        (None, _) => Vec::new(),
        (Some(_), Some(team)) => m.players.iter().filter(|p| p.team_id == Some(team)).map(|p| p.port - 1).collect(),
        (Some(port), None) => vec![port - 1],
    };
    SlippiShapes { settings, metadata, winner_indices }
}

pub fn read_replay_file_info(folder: &str, filename: &str) -> ReplayFileInfo {
    let full_path = node_path::join(&[folder, filename]);
    let mut size_bytes = 0;
    let mut birth_time: Option<String> = None;
    if let Ok(info) = std::fs::metadata(&full_path) {
        // (Node rounds the time to a whole millisecond for `birthtime`. Where the file system has no
        // creation time, libuv gives 0: 1970.)
        let created = info.created().map(node_fs::time_ms).unwrap_or(0.0);
        // (A folder given as a file: on Windows libuv's size of a folder is 0, its end of file,
        // where Rust's is the size of the folder's index.)
        size_bytes = if cfg!(windows) && info.is_dir() { 0 } else { info.len() };
        birth_time = js_date::to_iso_string(js::math_round(created));
    }
    match read_replay_header(&full_path) {
        Ok(header) => {
            let shapes = to_slippi_shapes(&header);
            ReplayFileInfo {
                filename: filename.to_string(),
                size_bytes,
                birth_time,
                settings: Some(shapes.settings),
                metadata: Some(shapes.metadata),
                winner_indices: shapes.winner_indices,
                pplus_release: Some(header.meta.pplus_release),
                game_build: Some(header.meta.game_build),
            }
        }
        // Not readable as a replay (damaged, or from a newer launcher): listed by name and date.
        Err(_) => ReplayFileInfo {
            filename: filename.to_string(),
            size_bytes,
            birth_time,
            settings: None,
            metadata: None,
            winner_indices: Vec::new(),
            pplus_release: None,
            game_build: None,
        },
    }
}
