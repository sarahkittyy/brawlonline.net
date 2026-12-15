//! The save a lobby's game starts from (docs/design/room-lobby.md, decision 5). A lobby's starters boot the game each
//! on their own machine, so they need the same save; with none a Brawl game makes one with Brawl's own rules, items
//! on, and no name tags, in every room (bug report #461), and every other game starts from nothing (bug report #485).
//! Since 2026-12-04 the host's save is sent at the room's start, with no warning, without collect.vff for every Brawl
//! mod; since 2026-12-05 every game's, not only Brawl's (New Super Mario Bros. Wii and the rest).
//!
//! So the host's launcher packs the host's save of the game and puts it on the accounts server under its SHA-256, which
//! the room lists (`build.save`). A Wii game's save is its title's `data` folder, sub-folders included; a GameCube
//! game's is the .gci files of its build's memory card folder. Brawl's goes without collect.vff (Stage Builder stages,
//! replays and snapshots: a crafted stage runs code, Smash Stack). Every starter's launcher, the host's too, unpacks
//! that very pack into a folder of its own (a Brawl game's with the empty collect.vff of P+'s own save, `NetplaySave`,
//! the same file in every P+ release, checked by its hash: without one Brawl stops at its boot screen on a save error).
//! Dolphin starts the game from that folder. A save that cannot go whole (too large, a name no machine can write) is
//! not sent: the game starts with none.
//!
//! A pack (accounts `room_saves.rs` checks the header): `BOSV`, a version, a file count, then per file a name length,
//! the name and its size (u32 LE), then the files' bytes one after another, raw-deflated.
//! - Version 1 (every launcher reads it; written whenever a save fits it): at most 32 files, each a NAND file name of
//!   the folder itself (lowercase letters, digits, `.`, `_`, `-`; at most 12 characters).
//! - Version 2: at most 128 entries, each a path below the folder (`/` between its parts, at most 200 characters; a
//!   part is printable ASCII without `\ / : * ? " < > |`, at most 80 characters, as Dolphin writes NAND names on the
//!   disk, escaped); a path ending in `/` is an empty folder (size 0). No two paths differ only in case.
//!
//! The port of `mods/room_save.ts`. The file work runs on a blocking thread; each async function has a `_sync` twin.

use std::fs;
use std::path::Path;
use std::sync::Mutex;

use futures::future::BoxFuture;
use ppo_common::js::{compare, json_string, length};
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{dirname, join, resolve, sep};
use sha2::{Digest, Sha256};

use crate::save_import::{blocking, mkdir_p, read_dir_typed};

/// Brawl's Stage Builder stages, replays and snapshots: never sent, every machine has the same empty one.
pub const COLLECT_VFF: &str = "collect.vff";
/// SHA-256 of the empty collect.vff in P+'s NetplaySave (14,630,912 bytes; the same in every P+ release so far).
pub const EMPTY_COLLECT_VFF_SHA256: &str = "49fa237403dc0208c06a98ea482f27244556e196b506aaf327e7775096d25b65";

/// The accounts server's limits (room_saves.rs).
const MAX_PACK_BYTES: usize = 4 * 1024 * 1024;
const MAX_FILES_V1: usize = 32;
const MAX_FILES_V2: usize = 128;
const MAX_NAME_V1: usize = 12;
const MAX_PATH_V2: usize = 200;
const MAX_PART_V2: usize = 80;
const MAX_DEPTH: usize = 8;
const MAX_TOTAL_SIZE: usize = 32 * 1024 * 1024;
const MAGIC: &[u8; 4] = b"BOSV";

/// `/^[a-z0-9._-]{1,12}$/`.
fn name_v1(name: &str) -> bool {
    (1..=12).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

/// `/^[\x20-\x7e]+$/`: printable ASCII but what no file name on Windows may hold.
fn part_v2(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// `/[\\/:*?"<>|]/`.
fn illegal_v2(part: &str) -> bool {
    part.chars().any(|c| "\\/:*?\"<>|".contains(c))
}

/// `/^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\..*)?$/i`: names no file on Windows may have (CON, NUL, COM1 ... with any
/// extension), in every version. (Without the `u` flag `i` folds ASCII letters only; `.` is no line terminator.)
fn reserved_v2(part: &str) -> bool {
    let b = part.as_bytes();
    let lower = |i: usize| b.get(i).map(|c| c.to_ascii_lowercase());
    let stem = match (lower(0), lower(1), lower(2)) {
        (Some(b'c'), Some(b'o'), Some(b'n')) | (Some(b'p'), Some(b'r'), Some(b'n')) | (Some(b'a'), Some(b'u'), Some(b'x')) | (Some(b'n'), Some(b'u'), Some(b'l')) => 3,
        (Some(b'c'), Some(b'o'), Some(b'm')) | (Some(b'l'), Some(b'p'), Some(b't')) if b.get(3).is_some_and(u8::is_ascii_digit) => 4,
        _ => return false,
    };
    let rest = &part[stem..];
    rest.is_empty() || (rest.starts_with('.') && !rest.chars().any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')))
}

/// Brawl's title, any region (RSBE, RSBP, RSBJ, RSBK): its saves go without collect.vff.
pub fn is_brawl_title(title_id: Option<&str>) -> bool {
    let Some(t) = title_id else { return false };
    t.len() == 16 && t.as_bytes()[..14].eq_ignore_ascii_case(b"00010000525342") && t.as_bytes()[14..].iter().all(u8::is_ascii_hexdigit)
}

/// What a save is: a Wii title's `data` folder, or a GameCube game's memory card folder (its .gci files).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoomSaveKind {
    #[default]
    Wii,
    Gamecube,
}

/// A packed save and its key (SHA-256 of the pack, 64 hex digits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomSavePack {
    pub pack: Vec<u8>,
    pub key: String,
}

/// A pack's entry: a file's path below the save folder and its bytes, or an empty folder (`dir`, no bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomSaveEntry {
    pub name: String,
    pub bytes: Vec<u8>,
    pub dir: bool,
}

/// What the functions here throw: a `RoomSaveError` (`err instanceof RoomSaveError`), or another error (a file that
/// cannot be read, with Node's text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomSaveFailure {
    RoomSave(String),
    Other(NodeError),
}

impl RoomSaveFailure {
    pub fn message(&self) -> &str {
        match self {
            RoomSaveFailure::RoomSave(m) => m,
            RoomSaveFailure::Other(e) => &e.message,
        }
    }
    pub fn is_room_save_error(&self) -> bool {
        matches!(self, RoomSaveFailure::RoomSave(_))
    }
}

impl From<NodeError> for RoomSaveFailure {
    fn from(e: NodeError) -> Self {
        RoomSaveFailure::Other(e)
    }
}

fn room_save_error(message: impl Into<String>) -> RoomSaveFailure {
    RoomSaveFailure::RoomSave(message.into())
}

/// A path part a version 2 pack may hold.
fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && length(part) <= MAX_PART_V2
        && part_v2(part)
        && !illegal_v2(part)
        && !reserved_v2(part)
        && part != "."
        && part != ".."
        && !part.starts_with(' ')
        && !part.ends_with(' ')
        && !part.ends_with('.')
}

/// A version 2 entry's name (a folder's ends in `/`).
fn valid_path(name: &str, dir: bool) -> bool {
    let body = if dir { ppo_common::js::slice(name, 0, Some(-1)) } else { name.to_owned() };
    let parts: Vec<&str> = body.split('/').collect();
    length(name) <= MAX_PATH_V2
        && (!dir || name.ends_with('/'))
        && parts.len() <= MAX_DEPTH
        && parts.iter().all(|p| valid_part(p))
        && !(parts.len() == 1 && !dir && body == COLLECT_VFF)
}

struct SaveItem {
    name: String,
    file: Option<String>,
    dir: bool,
}

/// The entries of a save folder, in path order; a `RoomSaveError` for one that cannot go whole.
fn save_entries(dir: &str, kind: RoomSaveKind) -> Result<Vec<SaveItem>, RoomSaveFailure> {
    fn walk(folder: &str, prefix: &str, depth: usize, kind: RoomSaveKind, out: &mut Vec<SaveItem>) -> Result<(), RoomSaveFailure> {
        let Ok(entries) = read_dir_typed(folder) else {
            if depth == 0 {
                return Ok(());
            }
            return Err(room_save_error(format!("{prefix} cannot be read")));
        };
        if depth > 0 && entries.is_empty() {
            out.push(SaveItem { name: prefix.to_owned(), file: None, dir: true });
        }
        for (e_name, is_dir, is_file) in entries {
            let name = format!("{prefix}{e_name}");
            if kind == RoomSaveKind::Gamecube {
                // The card is its .gci files (gc_save.rs); anything else in the folder is not on it.
                if is_file && e_name.to_lowercase().ends_with(".gci") {
                    out.push(SaveItem { name, file: Some(join(&[folder, &e_name])), dir: false });
                }
                continue;
            }
            if depth == 0 && e_name == COLLECT_VFF {
                continue;
            }
            if is_file {
                out.push(SaveItem { name, file: Some(join(&[folder, &e_name])), dir: false });
            } else if is_dir && depth + 1 < MAX_DEPTH {
                walk(&join(&[folder, &e_name]), &format!("{name}/"), depth + 1, kind, out)?;
            } else {
                return Err(room_save_error(format!("{name} is not a file the save can send")));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, "", 0, kind, &mut out)?;
    out.sort_by(|a, b| compare(&a.name, &b.name));
    Ok(out)
}

/// A `RoomSaveError` when two names are one file on a disk that ignores case (Windows, macOS).
fn check_case_clashes<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), RoomSaveFailure> {
    let mut seen = std::collections::HashSet::new();
    for name in names {
        if !seen.insert(name.to_lowercase()) {
            return Err(room_save_error(format!("{name} is there twice")));
        }
    }
    Ok(())
}

/// The name without its folder's trailing `/`.
fn bare(name: &str, dir: bool) -> String {
    if dir {
        ppo_common::js::slice(name, 0, Some(-1))
    } else {
        name.to_owned()
    }
}

/// `zlib.deflateRawSync(data, { level: 9 })`: zlib's deflate data without the zlib stream's header and Adler-32
/// (the same window and level, so the same bytes).
fn deflate_raw_level9(data: &[u8]) -> Vec<u8> {
    let z = ppo_brawl_assets::deflate::deflate_sync_level9(data);
    z[2..z.len() - 4].to_vec()
}

/// `zlib.inflateRawSync(data, { maxOutputLength })`, or `None` where Node throws (damaged, cut short, longer than
/// the limit). Bytes after the stream's end are ignored.
fn inflate_raw(data: &[u8], max_output_length: usize) -> Option<Vec<u8>> {
    use flate2::{Decompress, FlushDecompress, Status};
    let mut stream = Decompress::new(false);
    let mut out: Vec<u8> = Vec::with_capacity(max_output_length + 1);
    loop {
        let (in_before, out_before) = (stream.total_in(), stream.total_out());
        let input = &data[(in_before as usize).min(data.len())..];
        let status = stream.decompress_vec(input, &mut out, FlushDecompress::Finish).ok()?;
        if out.len() > max_output_length {
            return None;
        }
        match status {
            Status::StreamEnd => return Some(out),
            Status::Ok | Status::BufError => {
                if stream.total_in() == in_before && stream.total_out() == out_before {
                    return None;
                }
            }
        }
    }
}

fn sha256_hex(data: &[u8]) -> String {
    crate::hash::hex(&Sha256::digest(data))
}

/// A save folder as a pack (version 1 when it fits, else 2); `None` without a save in it. A `RoomSaveError` for a save
/// that cannot go whole: too large, too many files, or a name another machine could not write.
pub async fn pack_room_save(dir: &str, kind: RoomSaveKind) -> Result<Option<RoomSavePack>, RoomSaveFailure> {
    let d = dir.to_owned();
    blocking(move || pack_room_save_sync(&d, kind)).await
}

pub fn pack_room_save_sync(dir: &str, kind: RoomSaveKind) -> Result<Option<RoomSavePack>, RoomSaveFailure> {
    let entries = save_entries(dir, kind)?;
    if !entries.iter().any(|e| e.file.is_some()) {
        return Ok(None);
    }
    if let Some(reserved) = entries.iter().find(|e| e.name.split('/').any(reserved_v2)) {
        return Err(room_save_error(format!("{} is not a name every player's disk can hold", json_string(&reserved.name))));
    }
    let v1 = entries.len() <= MAX_FILES_V1 && entries.iter().all(|e| e.file.is_some() && name_v1(&e.name) && length(&e.name) <= MAX_NAME_V1);
    if !v1 {
        if entries.len() > MAX_FILES_V2 {
            return Err(room_save_error(format!("{} files, more than a room's save holds ({MAX_FILES_V2})", entries.len())));
        }
        if let Some(bad) = entries.iter().find(|e| !valid_path(&e.name, e.dir)) {
            return Err(room_save_error(format!("{} is not a name every player's disk can hold", json_string(&bad.name))));
        }
        let names: Vec<String> = entries.iter().map(|e| bare(&e.name, e.dir)).collect();
        check_case_clashes(names.iter().map(String::as_str))?;
    }
    let mut header: Vec<u8> = MAGIC.to_vec();
    header.push(if v1 { 1 } else { 2 });
    header.push(entries.len() as u8);
    let mut bodies: Vec<u8> = Vec::new();
    let mut total = 0usize;
    for e in &entries {
        let bytes = match &e.file {
            Some(f) => fs::read(f).map_err(|err| NodeError::from_io_read_file(&err, f))?,
            None => Vec::new(),
        };
        total += bytes.len();
        if total > MAX_TOTAL_SIZE {
            return Err(room_save_error(format!("more than {} MB", MAX_TOTAL_SIZE >> 20)));
        }
        // (Names are ASCII here: version 1's and version 2's rules allow nothing else.)
        header.push(length(&e.name) as u8);
        header.extend(e.name.chars().map(|c| c as u32 as u8));
        header.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        bodies.extend_from_slice(&bytes);
    }
    if total == 0 {
        return Ok(None);
    }
    let mut pack = header;
    pack.extend(deflate_raw_level9(&bodies));
    if pack.len() > MAX_PACK_BYTES {
        return Err(room_save_error(format!("{} bytes packed, more than a room's save holds ({MAX_PACK_BYTES})", pack.len())));
    }
    let key = sha256_hex(&pack);
    Ok(Some(RoomSavePack { pack, key }))
}

/// A pack's entries; a `RoomSaveError` for one that is not a pack, or not `key`'s.
pub fn unpack_room_save(buf: &[u8], key: &str) -> Result<Vec<RoomSaveEntry>, RoomSaveFailure> {
    if sha256_hex(buf) != key {
        return Err(room_save_error("the room's save is not the one the room names"));
    }
    let bad = || room_save_error("the room's save is not valid");
    let version = buf.get(4).copied();
    if buf.len() < 6 || &buf[..4] != MAGIC || (version != Some(1) && version != Some(2)) {
        return Err(bad());
    }
    let version = version.unwrap();
    let count = buf[5] as usize;
    if count == 0 || count > (if version == 1 { MAX_FILES_V1 } else { MAX_FILES_V2 }) {
        return Err(bad());
    }
    let mut pos = 6usize;
    let mut files: Vec<(String, usize, bool)> = Vec::new();
    for _ in 0..count {
        let len = buf.get(pos).copied().unwrap_or(0) as usize;
        if len == 0 || len > (if version == 1 { MAX_NAME_V1 } else { MAX_PATH_V2 }) || pos + 1 + len + 4 > buf.len() {
            return Err(bad());
        }
        let name: String = buf[pos + 1..pos + 1 + len].iter().map(|&b| b as char).collect();
        pos += 1 + len;
        let size = u32::from_le_bytes(buf[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        let dir = version == 2 && name.ends_with('/');
        let valid = if version == 1 { name_v1(&name) && name != COLLECT_VFF && !reserved_v2(&name) } else { valid_path(&name, dir) };
        if !valid || (dir && size != 0) || files.iter().any(|f| f.0 == name) {
            return Err(bad());
        }
        files.push((name, size, dir));
    }
    let names: Vec<String> = files.iter().map(|f| bare(&f.0, f.2)).collect();
    if check_case_clashes(names.iter().map(String::as_str)).is_err() {
        return Err(bad());
    }
    let total: usize = files.iter().map(|f| f.1).sum();
    if total == 0 || total > MAX_TOTAL_SIZE || pos >= buf.len() {
        return Err(bad());
    }
    let raw = inflate_raw(&buf[pos..], total).ok_or_else(bad)?;
    if raw.len() != total {
        return Err(bad());
    }
    let mut at = 0;
    Ok(files
        .into_iter()
        .map(|(name, size, dir)| {
            let bytes = raw[at..at + size].to_vec();
            at += size;
            RoomSaveEntry { name: bare(&name, dir), bytes, dir }
        })
        .collect())
}

/// P+'s empty collect.vff in the netplay User folder (`NetplaySave`), the last one checked by its size and time.
static CHECKED_VFF: Mutex<Option<(String, String)>> = Mutex::new(None);

/// The empty collect.vff every machine of a lobby adds to the room's save: P+'s own (NetplaySave), when it is the one
/// every player has (`expected`: the original's default is `EMPTY_COLLECT_VFF_SHA256`). `None` otherwise: this
/// player's game cannot start with the others.
pub async fn empty_collect_vff(user_folder: &str, expected: &str) -> Result<Option<String>, NodeError> {
    let (u, e) = (user_folder.to_owned(), expected.to_owned());
    blocking(move || empty_collect_vff_sync(&u, &e)).await
}

pub fn empty_collect_vff_sync(user_folder: &str, expected: &str) -> Result<Option<String>, NodeError> {
    let mut parts = vec![user_folder, ppo_dolphin_install::pplus_release::NETPLAY_SAVE_DIR];
    parts.extend(ppo_dolphin_install::brawl_save::BRAWL_SAVE_DIR);
    parts.push(COLLECT_VFF);
    let file = join(&parts);
    let Ok(s) = fs::metadata(&file) else { return Ok(None) };
    if !s.is_file() {
        return Ok(None);
    }
    let stamp = format!("{expected}:{}:{}", s.len(), ppo_common::js::number_to_string(ppo_common::node_fs::mtime_ms(&s)));
    if CHECKED_VFF.lock().unwrap().as_ref().is_some_and(|(f, st)| *f == file && *st == stamp) {
        return Ok(Some(file));
    }
    let data = fs::read(&file).map_err(|e| NodeError::from_io_read_file(&e, &file))?;
    if sha256_hex(&data) != expected {
        return Ok(None);
    }
    *CHECKED_VFF.lock().unwrap() = Some((file.clone(), stamp));
    Ok(Some(file))
}

/// Where lobbies' start saves are unpacked, one folder per save (`write_start_save`).
fn start_saves_dir(user_folder: &str) -> String {
    join(&[user_folder, "Online", "room-saves"])
}

/// The folder a lobby's game starts from (`start_save` for Dolphin): `<User>/Online/room-saves/<key's first 16>`,
/// emptied, with the pack's files (and folders), and for a Brawl game the empty collect.vff (`vff`). A
/// `RoomSaveError` for a pack that is not `key`'s.
pub async fn write_start_save(user_folder: &str, pack: Vec<u8>, key: &str, vff: Option<String>) -> Result<String, RoomSaveFailure> {
    let (u, k) = (user_folder.to_owned(), key.to_owned());
    blocking(move || write_start_save_sync(&u, &pack, &k, vff.as_deref())).await
}

pub fn write_start_save_sync(user_folder: &str, pack: &[u8], key: &str, vff: Option<&str>) -> Result<String, RoomSaveFailure> {
    let files = unpack_room_save(pack, key)?;
    let dir = join(&[&start_saves_dir(user_folder), &ppo_common::js::slice(key, 0, Some(16))]);
    ppo_common::node_fs::rm_blocking(Path::new(&dir), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 })?;
    mkdir_p(&dir)?;
    let root = resolve(&[&dir]);
    for f in &files {
        let mut parts = vec![root.as_str()];
        parts.extend(f.name.split('/'));
        let dest = resolve(&parts);
        if !dest.starts_with(&format!("{root}{}", sep())) {
            return Err(room_save_error("the room's save is not valid"));
        }
        if f.dir {
            mkdir_p(&dest)?;
        } else {
            mkdir_p(&dirname(&dest))?;
            fs::write(&dest, &f.bytes).map_err(|e| NodeError::from_io(&e, "open", &dest))?;
        }
    }
    if let Some(vff) = vff.filter(|v| !v.is_empty()) {
        let to = join(&[&dir, COLLECT_VFF]);
        ppo_common::node_fs::copy_file_sync(Path::new(vff), Path::new(&to), 0)?;
    }
    Ok(dir)
}

/// Deletes the start saves other than `keep` (Dolphin is closed: none of them is in use).
pub async fn clear_start_saves(user_folder: &str, keep: Option<String>) {
    let u = user_folder.to_owned();
    blocking(move || clear_start_saves_sync(&u, keep.as_deref())).await
}

pub fn clear_start_saves_sync(user_folder: &str, keep: Option<&str>) {
    let root = start_saves_dir(user_folder);
    let names: Vec<String> = fs::read_dir(&root)
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect())
        .unwrap_or_default();
    for name in names {
        let dir = join(&[&root, &name]);
        let keep = keep.filter(|k| !k.is_empty());
        if keep.is_none_or(|k| resolve(&[&dir]) != resolve(&[k])) {
            let _ = ppo_common::node_fs::rm_blocking(Path::new(&dir), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 });
        }
    }
}

/// Where a lobby's save is kept between its host's launcher and its starters' (accounts `room_saves.rs`).
pub trait RoomSaveStore: Send + Sync {
    /// Stores the pack under its key (the server keeps one per key).
    fn upload(&self, uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>>;
    /// The pack of `key`, or `None` when the server has none.
    fn fetch(&self, uid: &str, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>>;
}

/// `noRoomSaves`.
pub struct NoRoomSaves;

impl RoomSaveStore for NoRoomSaves {
    fn upload(&self, _uid: &str, _key: &str, _pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        Box::pin(async { Err(NodeError::plain("no server for room saves")) })
    }
    fn fetch(&self, _uid: &str, _key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        Box::pin(async { Ok(None) })
    }
}
