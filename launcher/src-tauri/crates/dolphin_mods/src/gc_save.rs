//! A GameCube game's saves in Other Games rooms (docs/design/brawl-mods.md §6.5): the game's memory
//! card in a room is a GCI folder card with the build's saves, `<netplay User>/Saves/<first 16 hex
//! digits of the build hash>/GC/`, one `.gci` file per save (Dolphin's GCMemcardDirectory, with only
//! the game's own saves). The room's host plays it and keeps what the game saved when the room's
//! game closes; a joiner plays the host's card.
//!
//! Dolphin's own memory cards are never read, so a player brings their saves in here, from
//! - a `.gci` file (Dolphin's GCI folders and its Memory Card Manager's export),
//! - a memory card image (`.raw`, `.gcp`: Dolphin's raw cards, a real card's dump), or
//! - a folder: a Dolphin User folder (its `GC` folder), a GCI folder (`GC/USA/Card A`), or one with
//!   `.gci` files or card images in it.
//!
//! Only the game's saves are taken: the save's game code and maker are the disc's game ID (a game
//! opens only those; a hack that keeps the game code under another maker has its own). The saves it
//! replaces go to `<netplay User>/SaveBackups/<16 hex>/<time>/GC`.
//!
//! The file work runs on a blocking thread; each async function has
//! a `_sync` twin.

use std::fs;
use std::path::Path;

use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, dirname, join};

use ppo_common::node_fs::rename_sync;
use crate::save_import::{blocking, escape_nand_name, mkdir_p, prune_backups, read_dir_typed, save_store_dir, stamp, ImportSaveResult, SaveSummary};

pub const GC_BLOCK_SIZE: usize = 0x2000;
pub const DENTRY_SIZE: usize = 0x40;
/// The card's own blocks: header, directory and its backup, block map and its backup.
const SYSTEM_BLOCKS: usize = 5;
const DIRECTORY_ENTRIES: usize = 127;
/// The biggest card (2043 blocks, 16 MB) and its blocks.
const MAX_CARD_BYTES: usize = 2048 * GC_BLOCK_SIZE;
const MAX_SAVE_BLOCKS: usize = 2043;
/// A folder's files and card images looked at, at most.
const MAX_CANDIDATES: usize = 4096;

const NOT_A_GCI: &str = "This file is not a GameCube save (.gci).";

/// One save: the file's 0x40-byte directory entry and its blocks, as a `.gci` holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GciSave {
    /// The save's game code ("GALE"), maker ("01") and file name, from its directory entry.
    pub game_code: String,
    pub maker: String,
    pub file_name: String,
    /// The entry's modification time (seconds since 2000), to keep the newest of two copies.
    pub modified: u32,
    /// The whole `.gci`: entry and blocks.
    pub data: Vec<u8>,
}

pub fn gc_save_dir(user_folder: &str, build_hash: &str) -> String {
    join(&[&save_store_dir(user_folder, build_hash), "GC"])
}

/// A save's game ID: its game code and maker ("GALE01"), as the disc's.
fn save_id(game_code: &str, maker: &str) -> String {
    format!("{game_code}{maker}")
}

/// Latin-1 text up to the first NUL.
fn text(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    b[..end].iter().map(|&c| c as char).collect()
}

fn u16be(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn u32be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

struct Entry {
    game_code: String,
    maker: String,
    file_name: String,
    modified: u32,
    first_block: usize,
    blocks: usize,
}

fn read_entry(entry: &[u8]) -> Entry {
    Entry {
        game_code: text(&entry[0..4]),
        maker: text(&entry[4..6]),
        file_name: text(&entry[8..40]),
        modified: u32be(entry, 0x28),
        first_block: u16be(entry, 0x36) as usize,
        blocks: u16be(entry, 0x38) as usize,
    }
}

/// The name Dolphin gives a save in a GCI folder (GenerateDefaultGCIFilename): maker, game code
/// and file name, escaped as host file names are.
pub fn gci_file_name(maker: &str, game_code: &str, file_name: &str) -> String {
    escape_nand_name(&format!("{maker}-{game_code}-{file_name}.gci"))
}

/// A `.gci` file: its entry and exactly as many blocks as the entry says.
pub fn read_gci(file: &[u8]) -> Result<GciSave, NodeError> {
    if file.len() < DENTRY_SIZE || (file.len() - DENTRY_SIZE) % GC_BLOCK_SIZE != 0 {
        return Err(NodeError::plain(NOT_A_GCI));
    }
    let entry = read_entry(file);
    let blocks = (file.len() - DENTRY_SIZE) / GC_BLOCK_SIZE;
    // (`gameCode.length` is in UTF-16 units; Latin-1 text has one per byte.)
    if entry.blocks != blocks || blocks == 0 || blocks > MAX_SAVE_BLOCKS || entry.game_code.chars().count() != 4 {
        return Err(NodeError::plain(NOT_A_GCI));
    }
    Ok(GciSave { game_code: entry.game_code, maker: entry.maker, file_name: entry.file_name, modified: entry.modified, data: file.to_vec() })
}

/// The newer of a block and its backup by their update counters (Dolphin's GCMemcard: the one
/// with the higher signed counter).
fn newer(card: &[u8], a: usize, b: usize, counter_offset: usize) -> &[u8] {
    let block_a = &card[a * GC_BLOCK_SIZE..(a + 1) * GC_BLOCK_SIZE];
    let block_b = &card[b * GC_BLOCK_SIZE..(b + 1) * GC_BLOCK_SIZE];
    let counter = |blk: &[u8]| u16be(blk, counter_offset) as i16;
    if counter(block_b) > counter(block_a) {
        block_b
    } else {
        block_a
    }
}

/// Every save on a memory card image (`.raw`, `.gcp`), as `.gci` files.
pub fn read_card_image(card: &[u8]) -> Result<Vec<GciSave>, NodeError> {
    if card.len() < (SYSTEM_BLOCKS + 1) * GC_BLOCK_SIZE || card.len() > MAX_CARD_BYTES || card.len() % GC_BLOCK_SIZE != 0 {
        return Err(NodeError::plain("This file is not a GameCube memory card."));
    }
    let total_blocks = card.len() / GC_BLOCK_SIZE;
    let directory = newer(card, 1, 2, 0x1ffa);
    let map = newer(card, 3, 4, 0x4);
    // The block map: entry i (at 0xa) is the block after block i + 5; 0xffff ends a save.
    let next = |block: usize| u16be(map, 0xa + (block - SYSTEM_BLOCKS) * 2) as usize;
    let mut saves = Vec::new();
    for i in 0..DIRECTORY_ENTRIES {
        let entry_bytes = &directory[i * DENTRY_SIZE..(i + 1) * DENTRY_SIZE];
        if u32be(entry_bytes, 0) == 0xffff_ffff {
            continue;
        }
        let entry = read_entry(entry_bytes);
        if entry.blocks == 0 || entry.blocks > total_blocks - SYSTEM_BLOCKS {
            continue;
        }
        let mut blocks: Vec<&[u8]> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut block = entry.first_block;
        while blocks.len() < entry.blocks && block >= SYSTEM_BLOCKS && block < total_blocks && !seen.contains(&block) {
            seen.insert(block);
            blocks.push(&card[block * GC_BLOCK_SIZE..(block + 1) * GC_BLOCK_SIZE]);
            block = next(block);
        }
        if blocks.len() != entry.blocks {
            continue; // a broken chain: not a save Dolphin would load either
        }
        let mut data = entry_bytes.to_vec();
        for b in blocks {
            data.extend_from_slice(b);
        }
        saves.push(GciSave { game_code: entry.game_code, maker: entry.maker, file_name: entry.file_name, modified: entry.modified, data });
    }
    Ok(saves)
}

/// `/\.(raw|gcp)$/i`.
fn is_card_image(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l.ends_with(".raw") || l.ends_with(".gcp")
}

/// `/\.gci$/i`.
fn is_gci(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".gci")
}

fn list_files(dir: &str) -> Vec<String> {
    read_dir_typed(dir)
        .unwrap_or_default()
        .into_iter()
        .filter(|(name, _, is_file)| *is_file && (is_gci(name) || is_card_image(name)))
        .map(|(name, _, _)| join(&[dir, &name]))
        .collect()
}

/// `/^card [ab]$/i`.
fn is_card_folder(name: &str) -> bool {
    let l = name.to_ascii_lowercase();
    l == "card a" || l == "card b"
}

/// The `.gci` files and card images in a folder the player picked: the folder itself, and a
/// Dolphin User folder's `GC` folder with its region folders' GCI folders (`GC/USA/Card A`).
fn find_save_files(folder: &str) -> Vec<String> {
    let mut files = list_files(folder);
    for gc in [join(&[folder, "GC"]), join(&[folder, "User", "GC"]), folder.to_owned()] {
        if gc != folder {
            files.extend(list_files(&gc));
        }
        let regions = read_dir_typed(&gc).unwrap_or_default();
        for (name, _, _) in regions.into_iter().filter(|r| r.1) {
            let region_dir = join(&[&gc, &name]);
            if is_card_folder(&name) {
                files.extend(list_files(&region_dir));
                continue;
            }
            for card in ["Card A", "Card B"] {
                files.extend(list_files(&join(&[&region_dir, card])));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    files.retain(|f| seen.insert(f.clone()));
    files.truncate(MAX_CANDIDATES);
    files
}

fn read_save_file(file: &str) -> Result<Vec<GciSave>, NodeError> {
    let info = ppo_common::fs_stat::metadata(file).map_err(|e| NodeError::from_io(&e, "stat", file))?;
    if info.len() > MAX_CARD_BYTES as u64 {
        return Err(NodeError::plain(format!("{} is too big to be a GameCube save or memory card.", basename(file))));
    }
    let data = fs::read(file).map_err(|e| NodeError::from_io_read_file(&e, file))?;
    if is_card_image(file) {
        read_card_image(&data)
    } else {
        Ok(vec![read_gci(&data)?])
    }
}

/// The game's saves in `source` (a `.gci`, a card image or a folder), the newest of each save
/// when the folder has several copies. Throws, saying what is there, when there are none.
pub async fn read_gc_saves(source: &str, game_id: &str) -> Result<Vec<GciSave>, NodeError> {
    let (s, g) = (source.to_owned(), game_id.to_owned());
    blocking(move || read_gc_saves_sync(&s, &g)).await
}

pub fn read_gc_saves_sync(source: &str, game_id: &str) -> Result<Vec<GciSave>, NodeError> {
    let code = game_id.to_uppercase();
    let info = ppo_common::fs_stat::metadata(source).map_err(|e| NodeError::from_io(&e, "stat", source))?;
    let is_dir = info.is_dir();
    let files = if is_dir { find_save_files(source) } else { vec![source.to_owned()] };
    let mut all: Vec<GciSave> = Vec::new();
    for file in &files {
        match read_save_file(file) {
            Ok(saves) => all.extend(saves),
            Err(err) => {
                if !is_dir {
                    return Err(err);
                }
            }
        }
    }
    // A Map in insertion order: a newer copy takes the first copy's place.
    let mut newest: Vec<(String, GciSave)> = Vec::new();
    for save in all.iter().filter(|s| save_id(&s.game_code, &s.maker).to_uppercase() == code) {
        let key = format!("{}\0{}", save.maker, save.file_name);
        match newest.iter_mut().find(|(k, _)| *k == key) {
            None => newest.push((key, save.clone())),
            Some((_, had)) => {
                if save.modified > had.modified {
                    *had = save.clone();
                }
            }
        }
    }
    if !newest.is_empty() {
        return Ok(newest.into_iter().map(|(_, s)| s).collect());
    }
    if !is_dir && !all.is_empty() {
        let mut ids: Vec<String> = Vec::new();
        for s in &all {
            let id = save_id(&s.game_code, &s.maker);
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids.truncate(3);
        let others = ids.join(", ");
        return Err(NodeError::plain(if is_card_image(source) {
            format!("This memory card has no save of {code} (it has {others}).")
        } else {
            format!("This save is for another game ({others}), not {code}.")
        }));
    }
    Err(NodeError::plain(if is_dir {
        format!(
            "There's no save of {code} in this folder. Pick your Dolphin's User folder (the one with a GC folder in it), a GCI folder like GC/USA/Card A, or a .gci file or memory card."
        )
    } else {
        "This memory card has no saves.".to_owned()
    }))
}

/// What the store holds: its `.gci` files (not the `.deleted` ones Dolphin keeps of replaced
/// saves), their size, the newest change.
pub async fn summarize_gc_save(folder: &str) -> Result<SaveSummary, NodeError> {
    let f = folder.to_owned();
    blocking(move || summarize_gc_save_sync(&f)).await
}

pub fn summarize_gc_save_sync(folder: &str) -> Result<SaveSummary, NodeError> {
    let mut summary = SaveSummary { folder: folder.to_owned(), files: 0.0, bytes: 0.0, modified: None };
    let mut newest = 0f64;
    for file in list_files(folder).into_iter().filter(|f| is_gci(f)) {
        let s = ppo_common::fs_stat::metadata(&file).map_err(|e| NodeError::from_io(&e, "stat", &file))?;
        summary.files += 1.0;
        summary.bytes += s.len() as f64;
        newest = newest.max(ppo_common::node_fs::mtime_ms(&s));
    }
    summary.modified = if newest > 0.0 { ppo_common::js_date::to_iso_string(newest) } else { None };
    Ok(summary)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportGcSaveOptions {
    /// A `.gci`, a memory card image, or a folder (`read_gc_saves`).
    pub source: String,
    pub game_id: String,
    /// The netplay Dolphin's User folder.
    pub user_folder: String,
    pub build_hash: String,
    /// `now` in milliseconds (`None`: `new Date()`).
    pub now: Option<f64>,
}

/// Puts the game's saves in `source` in the build's store, the ones there before (if any) moved to
/// SaveBackups. The new saves are written in full first, so a bad source leaves the store as it was.
pub async fn import_gc_save(options: ImportGcSaveOptions) -> Result<ImportSaveResult, NodeError> {
    blocking(move || import_gc_save_sync(&options)).await
}

pub fn import_gc_save_sync(options: &ImportGcSaveOptions) -> Result<ImportSaveResult, NodeError> {
    let ImportGcSaveOptions { source, game_id, user_folder, build_hash, .. } = options;
    let saves = read_gc_saves_sync(source, game_id)?;
    let dest = gc_save_dir(user_folder, build_hash);
    let backups = join(&[user_folder, "SaveBackups"]);
    let staging = join(&[&backups, &format!(".import-{}", uuid::Uuid::new_v4())]);
    let staged = join(&[&staging, "GC"]);
    let result = (|| -> Result<ImportSaveResult, NodeError> {
        mkdir_p(&staged)?;
        let mut names: Vec<String> = Vec::new();
        for save in &saves {
            let base = gci_file_name(&save.maker, &save.game_code, &save.file_name);
            let mut name = base.clone();
            let mut n = 1;
            while names.contains(&name.to_lowercase()) {
                // `.replace(/\.gci$/, ...)`: the escaped name always ends in ".gci".
                name = match base.strip_suffix(".gci") {
                    Some(stem) => format!("{stem}-{n}.gci"),
                    None => base.clone(),
                };
                n += 1;
            }
            names.push(name.to_lowercase());
            let p = join(&[&staged, &name]);
            fs::write(&p, &save.data).map_err(|e| NodeError::from_io(&e, "open", &p))?;
        }

        let mut backup: Option<String> = None;
        let current = fs::read_dir(&dest).map(|d| d.count()).unwrap_or(0);
        if current > 0 {
            let b = join(&[
                &backups,
                &ppo_common::js::slice(build_hash, 0, Some(16)).to_lowercase(),
                &stamp(options.now.unwrap_or_else(ppo_common::js::date_now)),
                "GC",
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
        Ok(ImportSaveResult { save: summarize_gc_save_sync(&dest)?, backup })
    })();
    let _ = ppo_common::node_fs::rm_blocking(Path::new(&staging), ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 });
    result
}
