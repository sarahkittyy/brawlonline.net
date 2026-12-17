//! A Wii game's save in Other Games rooms (docs/design/brawl-mods.md §6.5): the game plays from its
//! build's save store, `<netplay User>/Saves/<first 16 hex digits of the build hash>/`, laid out
//! like a NAND root (the game's files in `title/<hi>/<lo>/data/`). Dolphin's own NAND is never
//! read, so a player brings a save of their own in here (bug report #55: an NSMB Wii save imported
//! into Dolphin's NAND never reached the room).
//!
//! A save comes from either
//! - a `data.bin`: a save exported by Dolphin (Export Wii Save) or a Wii's Data Management, the
//!   files encrypted with the Wii's SD key (read as Dolphin's `Core/HW/WiiSave.cpp` reads it), or
//! - a folder: a Dolphin User folder, its `Wii` folder (a NAND root), or the save's own folder.
//!
//! The store's files are plain host files. One the store's `fst.bin` does not list gets owner 0,
//! group 0 and read-write for everyone (Dolphin's HostFileSystem), as every file a session wrote
//! back has (a non-empty file cannot be given another owner), so copied files play the same. File
//! names keep Dolphin's host escaping (`Common::EscapeFileName`).
//!
//! The save it replaces goes to `<netplay User>/SaveBackups/<16 hex>/<time>/data`; the newest
//! `KEEP_BACKUPS` are kept.
//!
//! The file work runs on a blocking thread; each async
//! function has a `_sync` twin for callers already on one.

use std::fs;
use std::path::Path;

use aes::cipher::{BlockDecryptMut, KeyIvInit};
use md5::{Digest, Md5};
use ppo_common::js::compare;
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, dirname, join};
use serde::{Deserialize, Serialize};

use ppo_common::node_fs::rename_sync;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// The Wii's SD key and the IV a save's header starts with (Dolphin's IOSC.cpp, WiiSave.cpp).
const SD_KEY: [u8; 16] = [0xab, 0x01, 0xb9, 0xd8, 0xe1, 0x62, 0x2b, 0x08, 0xaf, 0xba, 0xd8, 0x4d, 0xbf, 0xc2, 0xa5, 0x5d];
const SD_INITIAL_IV: [u8; 16] = [0x21, 0x67, 0x12, 0xe6, 0xaa, 0x1f, 0x68, 0x9f, 0x95, 0xc5, 0xa2, 0x23, 0x24, 0xdc, 0x6a, 0x98];
const MD5_BLANKER: [u8; 16] = [0x0e, 0x65, 0x37, 0x81, 0x99, 0xbe, 0x45, 0x17, 0xab, 0x06, 0xec, 0x22, 0x45, 0x1a, 0x57, 0x93];

const HEADER_SIZE: usize = 0xf0c0;
const BK_HEADER_SIZE: usize = 0x80;
const FILE_HEADER_SIZE: usize = 0x80;
const BLOCK_SIZE: usize = 0x40;
const BANNER_SIZE: u32 = 0x60a0;
const ICON_SIZE: u32 = 0x1200;
const FULL_BANNER_MIN: u32 = 0x72a0;
const FULL_BANNER_MAX: u32 = 0xf0a0;
const BK_LISTED_SIZE: u32 = 0x70;
const BK_MAGIC: u32 = 0x426b0001;
const FILE_MAGIC: u32 = 0x03adf17e;
const FULL_CERT_SIZE: u64 = 0x3c0;

/// A save is a few files of a few MB: more than this is not a save folder.
const MAX_FILES: usize = 1024;
const MAX_BYTES: u64 = 128 * 1024 * 1024;
pub const KEEP_BACKUPS: usize = 10;

const NOT_A_SAVE: &str = "This file is not a Wii save (data.bin).";
const CUT_SHORT: &str = "This data.bin is cut short or damaged.";

/// One entry of a save, its path inside the title's `data` folder ("/" between folders); a folder
/// has no data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveEntry {
    pub path: String,
    pub data: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveSummary {
    /// The save's folder in the store.
    pub folder: String,
    #[serde(with = "crate::serde_js::number")]
    pub files: f64,
    #[serde(with = "crate::serde_js::number")]
    pub bytes: f64,
    /// The newest file's modification time (ISO), or null for no save.
    pub modified: Option<String>,
}

pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("save_import")
}

pub fn save_store_dir(user_folder: &str, build_hash: &str) -> String {
    let prefix: String = ppo_common::js::slice(build_hash, 0, Some(16)).to_lowercase();
    join(&[user_folder, "Saves", &prefix])
}

/// A build hashed again to another hash (a newer launcher's build hash) keeps its save: the store
/// of its old hash becomes its new hash's, unless the new one has a store already. Returns whether
/// it moved.
pub async fn move_save_store(user_folder: &str, from_hash: &str, to_hash: &str) -> Result<bool, NodeError> {
    let (u, f, t) = (user_folder.to_owned(), from_hash.to_owned(), to_hash.to_owned());
    blocking(move || move_save_store_sync(&u, &f, &t)).await
}

pub fn move_save_store_sync(user_folder: &str, from_hash: &str, to_hash: &str) -> Result<bool, NodeError> {
    let from = save_store_dir(user_folder, from_hash);
    let to = save_store_dir(user_folder, to_hash);
    let present = |dir: &str| ppo_common::fs_stat::metadata(dir).is_ok();
    if from == to || !present(&from) || present(&to) {
        return Ok(false);
    }
    rename_sync(Path::new(&from), Path::new(&to))?;
    Ok(true)
}

fn title_parts(title_id: &str) -> Result<(String, String), NodeError> {
    if !(title_id.len() == 16 && title_id.bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(NodeError::plain(format!("Not a Wii title ID: {title_id}")));
    }
    let t = title_id.to_ascii_lowercase();
    Ok((t[..8].to_owned(), t[8..].to_owned()))
}

/// DolphinTool's `title_id` (a JSON number; Wii title IDs are below 2^53).
pub fn title_id_hex(id: f64) -> Result<String, NodeError> {
    if !id.is_finite() || id.fract() != 0.0 {
        return Err(NodeError::plain(format!(
            "The number {} cannot be converted to a BigInt because it is not an integer",
            ppo_common::js::number_to_string(id)
        )));
    }
    let text = if id < 0.0 { format!("-{:x}", (-id) as u128) } else { format!("{:x}", id as u128) };
    Ok(format!("{text:0>16}"))
}

/// The title's game ID part ("SMNE" of 00010000534d4e45), else its hex.
pub fn title_game_id(title_id: &str) -> Result<String, NodeError> {
    let (_, lo) = title_parts(title_id)?;
    let bytes: Vec<u8> = (0..4).map(|i| u8::from_str_radix(&lo[i * 2..i * 2 + 2], 16).unwrap()).collect();
    Ok(if bytes.iter().all(|&c| (0x30..=0x5a).contains(&c)) { bytes.iter().map(|&b| b as char).collect() } else { title_id.to_owned() })
}

fn game_id_or_self(title_id: &str) -> String {
    title_game_id(title_id).unwrap_or_else(|_| title_id.to_owned())
}

pub fn title_data_dir(store_dir: &str, title_id: &str) -> Result<String, NodeError> {
    let (hi, lo) = title_parts(title_id)?;
    Ok(join(&[store_dir, "title", &hi, &lo, "data"]))
}

/// Dolphin's host name for a NAND file name (`Common::EscapeFileName`, NandPaths.cpp).
pub fn escape_nand_name(name: &str) -> String {
    if !name.is_empty() && name.bytes().all(|b| b == b'.') {
        return name.replace('.', "__2e__");
    }
    let mut out = String::new();
    for c in name.replace("__", "__5f____5f__").chars() {
        let code = c as u32;
        if code <= 0x1f || "\"*/:<>?\\|\x7f".contains(c) {
            out.push_str(&format!("__{code:02x}__"));
        } else {
            out.push(c);
        }
    }
    out
}

fn decrypt(data: &[u8], iv: &[u8; 16]) -> Vec<u8> {
    let mut buf = data.to_vec();
    let dec = Aes128CbcDec::new(&SD_KEY.into(), iv.into());
    dec.decrypt_padded_mut::<cbc::cipher::block_padding::NoPadding>(&mut buf).expect("whole blocks");
    buf
}

fn u32be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// A save file's name inside the save: folders split by "/", none empty or "." / "..".
fn check_save_path(name: &str) -> Result<String, NodeError> {
    if name.is_empty() || name.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        return Err(NodeError::plain(format!("This data.bin has a file with a bad name: \"{name}\".")));
    }
    Ok(name.to_owned())
}

/// What [`read_data_bin`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataBin {
    pub title_id: String,
    pub entries: Vec<SaveEntry>,
}

/// Reads a `data.bin` (Dolphin's DataBinStorage): its title and every file and folder of the save,
/// `banner.bin` (the Wii Menu's banner, from the header) first.
pub fn read_data_bin(bin: &[u8]) -> Result<DataBin, NodeError> {
    let not_a_save = || NodeError::plain(NOT_A_SAVE);
    if bin.len() < HEADER_SIZE + BK_HEADER_SIZE {
        return Err(not_a_save());
    }
    let mut header = decrypt(&bin[..HEADER_SIZE], &SD_INITIAL_IV);
    let banner_size = u32be(&header, 8);
    if !(FULL_BANNER_MIN..=FULL_BANNER_MAX).contains(&banner_size) || (banner_size - BANNER_SIZE) % ICON_SIZE != 0 {
        return Err(not_a_save());
    }
    // The header's MD5 is of the header with the blanker in its place.
    let md5: Vec<u8> = header[14..30].to_vec();
    header[14..30].copy_from_slice(&MD5_BLANKER);
    if Md5::digest(&header).as_slice() != md5.as_slice() {
        return Err(NodeError::plain("This data.bin is damaged (its header does not check out)."));
    }
    let title_id = format!("{:016x}", u64::from_be_bytes(header[0..8].try_into().unwrap()));

    let bk = &bin[HEADER_SIZE..HEADER_SIZE + BK_HEADER_SIZE];
    let file_count = u32be(bk, 12) as usize;
    if u32be(bk, 0) != BK_LISTED_SIZE || u32be(bk, 4) != BK_MAGIC || u32be(bk, 16) as u64 + FULL_CERT_SIZE != u32be(bk, 28) as u64 || file_count > MAX_FILES {
        return Err(not_a_save());
    }

    let mut entries = vec![SaveEntry { path: "banner.bin".to_owned(), data: Some(header[32..32 + banner_size as usize].to_vec()) }];
    let mut pos = HEADER_SIZE + BK_HEADER_SIZE;
    let mut bytes: u64 = 0;
    for _ in 0..file_count {
        let fh = &bin[pos.min(bin.len())..(pos + FILE_HEADER_SIZE).min(bin.len())];
        if fh.len() < FILE_HEADER_SIZE || u32be(fh, 0) != FILE_MAGIC {
            return Err(NodeError::plain(CUT_SHORT));
        }
        pos += FILE_HEADER_SIZE;
        let size = u32be(fh, 4) as usize;
        let kind = fh[10];
        let raw_name = &fh[11..11 + 0x40];
        let end = raw_name.iter().position(|&b| b == 0).unwrap_or(raw_name.len());
        let name = check_save_path(&raw_name[..end].iter().map(|&b| b as char).collect::<String>())?;
        match kind {
            2 => entries.push(SaveEntry { path: name, data: None }),
            1 => {
                let rounded = size.div_ceil(BLOCK_SIZE) * BLOCK_SIZE;
                bytes += size as u64;
                if pos + rounded > bin.len() || bytes > MAX_BYTES {
                    return Err(NodeError::plain(CUT_SHORT));
                }
                let iv: [u8; 16] = fh[80..96].try_into().unwrap();
                let mut data = decrypt(&bin[pos..pos + rounded], &iv);
                data.truncate(size);
                entries.push(SaveEntry { path: name, data: Some(data) });
                pos += rounded;
            }
            _ => return Err(not_a_save()),
        }
    }
    Ok(DataBin { title_id, entries })
}

fn is_directory(p: &str) -> bool {
    ppo_common::fs_stat::metadata(p).map(|m| m.is_dir()).unwrap_or(false)
}

fn is_hex8(s: &str) -> bool {
    s.len() == 8 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The title's save folder in what the player picked: a Dolphin User folder, its `Wii` folder, a
/// NAND's `title/<hi>/<lo>` folder or the `data` folder in it. Throws, saying what to pick, when
/// there is none (or it is another game's).
pub async fn find_nand_save(folder: &str, title_id: &str) -> Result<String, NodeError> {
    let (f, t) = (folder.to_owned(), title_id.to_owned());
    blocking(move || find_nand_save_sync(&f, &t)).await
}

pub fn find_nand_save_sync(folder: &str, title_id: &str) -> Result<String, NodeError> {
    let (hi, lo) = title_parts(title_id)?;
    let mut candidates = Vec::new();
    let base = basename(folder).to_lowercase();
    let parent = basename(&dirname(folder)).to_lowercase();
    if base == "data" {
        if is_hex8(&parent) && parent != lo {
            return Err(NodeError::plain(format!(
                "This folder is the save of another game ({}), not {}.",
                game_id_or_self(&format!("{hi}{parent}")),
                game_id_or_self(title_id)
            )));
        }
        candidates.push(folder.to_owned());
    }
    if base == lo {
        candidates.push(join(&[folder, "data"]));
    }
    for root in [folder.to_owned(), join(&[folder, "Wii"]), join(&[folder, "User", "Wii"])] {
        candidates.push(join(&[&root, "title", &hi, &lo, "data"]));
    }
    for c in candidates {
        if is_directory(&c) {
            return Ok(c);
        }
    }
    Err(NodeError::plain(format!(
        "There's no save of {} in this folder. Pick your Dolphin's User folder (the one with a Wii folder in it), or the save's own folder: Wii/title/{hi}/{lo}/data.",
        game_id_or_self(title_id)
    )))
}

/// The title's save in the Dolphin a build's files sit in: a mod's Dolphin folder holds its
/// launcher (`<root>/User/Launcher/`, `<root>/Launcher/`) and SD card (`<root>/User/Wii/sd.raw`)
/// next to the NAND its own Dolphin plays (bug report #144: Cobalt's save, played in its own
/// Dolphin, never reached the room). Null when none of the folders up to three above a file has one.
pub async fn find_dolphin_save_near(files: Vec<Option<String>>, title_id: &str) -> Result<Option<String>, NodeError> {
    let t = title_id.to_owned();
    blocking(move || find_dolphin_save_near_sync(&files, &t)).await
}

pub fn find_dolphin_save_near_sync(files: &[Option<String>], title_id: &str) -> Result<Option<String>, NodeError> {
    for file in files.iter().flatten().filter(|f| !f.is_empty()) {
        let mut dir = dirname(file);
        for _ in 0..3 {
            if let Ok(found) = find_nand_save_sync(&dir, title_id) {
                if summarize_save_sync(&found)?.files > 0.0 {
                    return Ok(Some(found));
                }
            }
            let parent = dirname(&dir);
            if parent == dir {
                break;
            }
            dir = parent;
        }
    }
    Ok(None)
}

/// The User folders the player's own Dolphin keeps its NAND in, where Dolphin itself puts it
/// (UICommon::SetUserDirectory): on Windows `Documents\Dolphin Emulator` (older Dolphins, and a
/// OneDrive Documents) or `%APPDATA%\Dolphin Emulator`; on macOS `~/Library/Application
/// Support/Dolphin`; on Linux `$XDG_DATA_HOME/dolphin-emu`, `~/.dolphin-emu` and the Flatpak's
/// (Steam Deck, EmuDeck). A portable Dolphin's is wherever the player unpacked it: "From a Dolphin
/// folder". `platform` is Node's (`win32`, `darwin`, ...); `env` looks a variable up.
pub fn own_dolphin_user_folders(platform: &str, home: &str, env: &dyn Fn(&str) -> Option<String>) -> Vec<String> {
    let var = |name: &str| env(name).filter(|v| !v.is_empty());
    if platform == "win32" {
        let app_data = var("APPDATA").unwrap_or_else(|| join(&[home, "AppData", "Roaming"]));
        return vec![
            join(&[&app_data, "Dolphin Emulator"]),
            join(&[home, "Documents", "Dolphin Emulator"]),
            join(&[home, "OneDrive", "Documents", "Dolphin Emulator"]),
        ];
    }
    if platform == "darwin" {
        return vec![join(&[home, "Library", "Application Support", "Dolphin"])];
    }
    vec![
        join(&[&var("XDG_DATA_HOME").unwrap_or_else(|| join(&[home, ".local", "share"])), "dolphin-emu"]),
        join(&[home, ".dolphin-emu"]),
        join(&[home, ".var", "app", "org.DolphinEmu.dolphin-emu", "data", "dolphin-emu"]),
    ]
}

/// The title's save in the player's own Dolphin (`own_dolphin_user_folders`), the newest one when
/// there are several (bug report #193: a Tatsunoko vs. Capcom save with everything unlocked, played
/// in their own Dolphin, while rooms played a new save the room's game had made). Null for none.
pub async fn find_own_dolphin_save(folders: Vec<String>, title_id: &str) -> Result<Option<SaveSummary>, NodeError> {
    let t = title_id.to_owned();
    blocking(move || find_own_dolphin_save_sync(&folders, &t)).await
}

pub fn find_own_dolphin_save_sync(folders: &[String], title_id: &str) -> Result<Option<SaveSummary>, NodeError> {
    let mut best: Option<SaveSummary> = None;
    for folder in folders {
        let Ok(found) = find_nand_save_sync(folder, title_id) else { continue };
        let save = summarize_save_sync(&found)?;
        let newer = match &best {
            None => true,
            Some(b) => compare(save.modified.as_deref().unwrap_or(""), b.modified.as_deref().unwrap_or("")) == std::cmp::Ordering::Greater,
        };
        if save.files > 0.0 && newer {
            best = Some(save);
        }
    }
    Ok(best)
}

/// `readdir(dir, { withFileTypes: true })`: names with whether each is a folder or a file (links
/// and others are neither).
pub(crate) fn read_dir_typed(dir: &str) -> std::io::Result<Vec<(String, bool, bool)>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let t = entry.file_type()?;
        out.push((entry.file_name().to_string_lossy().into_owned(), t.is_dir(), t.is_file()));
    }
    // fs.readdir's order (by the names' bytes on macOS and Linux).
    ppo_common::node_fs::sort_as_readdir(&mut out, |(name, _, _)| name);
    Ok(out)
}

/// Whether two save folders hold the same files with the same bytes (an imported save not played
/// since).
pub async fn same_save(a: &str, b: &str) -> Result<bool, NodeError> {
    let (a, b) = (a.to_owned(), b.to_owned());
    blocking(move || same_save_sync(&a, &b)).await
}

pub fn same_save_sync(a: &str, b: &str) -> Result<bool, NodeError> {
    fn list(dir: &str, prefix: &str, out: &mut Vec<String>) {
        for (name, is_dir, is_file) in read_dir_typed(dir).unwrap_or_default() {
            if is_dir {
                list(&join(&[dir, &name]), &format!("{prefix}{name}/"), out);
            } else if is_file {
                out.push(format!("{prefix}{name}"));
            }
        }
    }
    let (mut files_a, mut files_b) = (Vec::new(), Vec::new());
    list(a, "", &mut files_a);
    list(b, "", &mut files_b);
    files_a.sort_by(|x, y| compare(x, y));
    files_b.sort_by(|x, y| compare(x, y));
    if files_a.is_empty() || files_a.join("\n") != files_b.join("\n") {
        return Ok(false);
    }
    for f in &files_a {
        let (pa, pb) = (join(&[a, f]), join(&[b, f]));
        let x = fs::read(&pa).map_err(|e| NodeError::from_io_read_file(&e, &pa))?;
        let y = fs::read(&pb).map_err(|e| NodeError::from_io_read_file(&e, &pb))?;
        if x != y {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) fn mkdir_p(p: &str) -> Result<(), NodeError> {
    ppo_common::fs_stat::create_dir_all(p).map_err(|e| NodeError::from_io(&e, "mkdir", p))
}

/// Copies a save folder's files and folders (no links), refusing what is too big to be a save.
fn copy_save_tree(from: &str, to: &str, count: &mut (usize, u64)) -> Result<(), NodeError> {
    mkdir_p(to)?;
    let entries = read_dir_typed(from).map_err(|e| NodeError::from_io(&e, "scandir", from))?;
    for (name, is_dir, is_file) in entries {
        let src = join(&[from, &name]);
        let dst = join(&[to, &name]);
        if is_dir {
            copy_save_tree(&src, &dst, count)?;
        } else if is_file {
            count.0 += 1;
            count.1 += ppo_common::fs_stat::metadata(&src).map_err(|e| NodeError::from_io(&e, "stat", &src))?.len();
            if count.0 > MAX_FILES || count.1 > MAX_BYTES {
                return Err(NodeError::plain("This folder is too big to be a game's save. Pick the save's own folder."));
            }
            ppo_common::node_fs::copy_file_sync(Path::new(&src), Path::new(&dst), 0)?;
        }
    }
    Ok(())
}

fn write_entries(entries: &[SaveEntry], to: &str) -> Result<usize, NodeError> {
    mkdir_p(to)?;
    let mut files = 0;
    for entry in entries {
        let mut parts = vec![to.to_owned()];
        parts.extend(entry.path.split('/').map(escape_nand_name));
        let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
        let dst = join(&refs);
        match &entry.data {
            None => mkdir_p(&dst)?,
            Some(data) => {
                mkdir_p(&dirname(&dst))?;
                fs::write(&dst, data).map_err(|e| NodeError::from_io(&e, "open", &dst))?;
                files += 1;
            }
        }
    }
    Ok(files)
}

/// What the store holds for the title: its files, their size, the newest change.
pub async fn summarize_save(folder: &str) -> Result<SaveSummary, NodeError> {
    let f = folder.to_owned();
    blocking(move || summarize_save_sync(&f)).await
}

pub fn summarize_save_sync(folder: &str) -> Result<SaveSummary, NodeError> {
    let mut summary = SaveSummary { folder: folder.to_owned(), files: 0.0, bytes: 0.0, modified: None };
    let mut newest = 0f64;
    fn walk(dir: &str, summary: &mut SaveSummary, newest: &mut f64) -> Result<(), NodeError> {
        for (name, is_dir, is_file) in read_dir_typed(dir).unwrap_or_default() {
            let p = join(&[dir, &name]);
            if is_dir {
                walk(&p, summary, newest)?;
            } else if is_file {
                // A file gone between the listing and the stat rejects, as Node's stat does.
                let s = ppo_common::fs_stat::metadata(&p).map_err(|e| NodeError::from_io(&e, "stat", &p))?;
                summary.files += 1.0;
                summary.bytes += s.len() as f64;
                *newest = newest.max(ppo_common::node_fs::mtime_ms(&s));
            }
        }
        Ok(())
    }
    walk(folder, &mut summary, &mut newest)?;
    summary.modified = if newest > 0.0 { ppo_common::js_date::to_iso_string(newest) } else { None };
    Ok(summary)
}

/// "20261018-223011-123": sorts by time, and two imports in one second still differ.
pub(crate) fn stamp(now_ms: f64) -> String {
    let iso = ppo_common::js_date::to_iso_string(now_ms).unwrap_or_default();
    let text = iso.replace(['-', ':'], "").replacen('T', "-", 1).replacen('.', "-", 1);
    ppo_common::js::slice(&text, 0, Some(19))
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportSaveOptions {
    /// A `data.bin`, or a folder with the save (`find_nand_save`).
    pub source: String,
    pub title_id: String,
    /// The netplay Dolphin's User folder.
    pub user_folder: String,
    pub build_hash: String,
    /// `now` in milliseconds (`None`: `Date.now()`).
    pub now: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportSaveResult {
    pub save: SaveSummary,
    pub backup: Option<String>,
}

/// Puts the save in `source` in the build's store, the one there before (if any) moved to
/// SaveBackups. The new save is written in full first, so a bad source leaves the store as it was.
pub async fn import_save(options: ImportSaveOptions) -> Result<ImportSaveResult, NodeError> {
    blocking(move || import_save_sync(&options)).await
}

pub fn import_save_sync(options: &ImportSaveOptions) -> Result<ImportSaveResult, NodeError> {
    let ImportSaveOptions { source, title_id, user_folder, build_hash, .. } = options;
    let dest = title_data_dir(&save_store_dir(user_folder, build_hash), title_id)?;
    let backups = join(&[user_folder, "SaveBackups"]);
    let staging = join(&[&backups, &format!(".import-{}", uuid::Uuid::new_v4())]);
    let staged = join(&[&staging, "data"]);
    let result = (|| -> Result<ImportSaveResult, NodeError> {
        let info = ppo_common::fs_stat::metadata(source).map_err(|e| NodeError::from_io(&e, "stat", source))?;
        let files = if info.is_file() {
            if info.len() > MAX_BYTES + HEADER_SIZE as u64 {
                return Err(NodeError::plain(NOT_A_SAVE));
            }
            let bin = fs::read(source).map_err(|e| NodeError::from_io_read_file(&e, source))?;
            let save = read_data_bin(&bin)?;
            if save.title_id != title_id.to_lowercase() {
                return Err(NodeError::plain(format!(
                    "This save is for another game ({}), not {}.",
                    game_id_or_self(&save.title_id),
                    game_id_or_self(title_id)
                )));
            }
            write_entries(&save.entries, &staged)?
        } else {
            let folder = find_nand_save_sync(source, title_id)?;
            let mut count = (0, 0);
            copy_save_tree(&folder, &staged, &mut count)?;
            count.0
        };
        if files == 0 {
            return Err(NodeError::plain("This save has no files in it."));
        }

        let mut backup: Option<String> = None;
        let current = summarize_save_sync(&dest)?;
        if current.files > 0.0 {
            let b = join(&[
                &backups,
                &ppo_common::js::slice(build_hash, 0, Some(16)).to_lowercase(),
                &stamp(options.now.unwrap_or_else(ppo_common::js::date_now)),
                "data",
            ]);
            mkdir_p(&dirname(&b))?;
            rename_sync(Path::new(&dest), Path::new(&b))?;
            backup = Some(b);
        } else {
            ppo_common::node_fs::rm_blocking(Path::new(&dest), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 })?;
        }
        mkdir_p(&dirname(&dest))?;
        if let Err(e) = rename_sync(Path::new(&staged), Path::new(&dest)) {
            if let Some(b) = &backup {
                let _ = rename_sync(Path::new(b), Path::new(&dest));
            }
            return Err(e);
        }
        if let Some(b) = &backup {
            prune_backups(&dirname(&dirname(b)))?;
        }
        Ok(ImportSaveResult { save: summarize_save_sync(&dest)?, backup })
    })();
    let _ = ppo_common::node_fs::rm_blocking(Path::new(&staging), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 });
    result
}

fn is_backup_name(n: &str) -> bool {
    let b = n.as_bytes();
    b.len() >= 15 && b[..8].iter().all(u8::is_ascii_digit) && b[8] == b'-' && b[9..15].iter().all(u8::is_ascii_digit)
}

/// Keeps the newest `KEEP_BACKUPS` of a build's backups (their names sort by time).
pub(crate) fn prune_backups(dir: &str) -> Result<(), NodeError> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map_err(|e| NodeError::from_io(&e, "scandir", dir))?
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| is_backup_name(n))
        .collect();
    names.sort_by(|a, b| compare(a, b));
    let drop = names.len().saturating_sub(KEEP_BACKUPS);
    for name in &names[..drop] {
        ppo_common::node_fs::rm_blocking(Path::new(&join(&[dir, name])), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 })?;
    }
    Ok(())
}
