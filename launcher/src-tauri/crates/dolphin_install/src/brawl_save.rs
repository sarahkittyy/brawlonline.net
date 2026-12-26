//! Gives the netplay NAND a Brawl save before Play boots P+, so P+ never asks
//! "Create save file for Project+?".
//!
//! Brawl's boot save check (sora_menu_boot, muBootNandTask) opens that prompt whenever the NAND
//! has no save under /title/00010000/52534245/data (RSBE). Play boots P+ from the User folder's
//! own NAND (`<User>/Wii`, or Dolphin's [General] NANDRootPath), which starts empty, so every new
//! player met the prompt on their first Play (and, with No, on every Play). Answering Yes spends
//! about 13 s writing a fresh 14.6 MB save.
//!
//! The save comes from P+'s own Brawl save template, `Sys/NetplaySave` of P+'s official release
//! (the files Dolphin's WiiRoot.cpp copies into the NAND of a Dolphin netplay session), which
//! the launcher already downloads (pplus_release). Only the save's data files are copied:
//! Dolphin writes the title's TMD itself when the disc boots, and the template's would be the
//! TMD of one disc revision. A player's own save starts without the template's trophies, stickers and Subspace saves
//! (`empty_collection`).
//!
//! Never overwrites a save that has its banner.bin (of the game's size), so what the game writes (name tags, rules,
//! records) stays. A save folder with files but no banner.bin is replaced: Brawl takes such a save
//! for broken, deletes its own files and makes a new save, which it then refuses as "not enough
//! available space in Wii system memory" because the files it left (filelist.dat, wc24pubk.mod)
//! put the 128 blocks over the title's 16 MB NAND quota (NANDCheck), on every boot. Dolphin's
//! whole-machine sessions used to leave the player's save like that before 2026-10-14 (WiiRoot.cpp,
//! CleanUpWiiFileSystemContents; the user's PC 2026-10-15). The copy goes to a staging folder that
//! is renamed into place, so an interrupted copy never leaves a partial save that would count as
//! present.
//!
//! A save whose banner.bin is not the 29344 bytes (one icon) the game writes is replaced too: P+
//! takes it for no save and asks "Create save file for Project+?" at every boot (bug report #138,
//! 2026-10-24: a 61600-byte banner, eight icons, in the playback NAND, likely written by another
//! Brawl build booted from that Dolphin). The playback Dolphin can't answer the prompt (the replay
//! has the controllers), so every replay and spectated game stayed on it. Only the size counts:
//! banners of that size with other pixels or text boot. That save is moved to
//! `<NAND root's folder>/SaveBackups/RSBE/<time>`, not deleted.
//!
//! The NANDs replays and spectated games play from (playback, render) also replace a save that lacks
//! the template's unlocks (`with_unlocks`): no player's save is there, only the template seeded or one
//! the game made itself. A playback NAND had one the game made on 2026-10-12 (P+'s "Create save
//! file" prompt, answered there), with nothing unlocked. P+ unlocks everything through its own codes,
//! so that save went unnoticed for two months. vBrawl keeps Brawl's own unlock checks, so the first
//! spectated vBrawl game showed "<character> has joined the brawl!" for every character
//! (2026-12-10). The check compares bits only (the template's must all be set, and a save only gains
//! them), so a session's own writes (records, play time) never cause a replacement.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use ppo_common::fs_stat::PathStat as _;
use crate::error::InstallResult;
use crate::collection::without_collection;
use crate::{clock, fsx};
use ppo_dolphin_base::node_path;

/// Brawl NTSC-U's save folder inside a NAND root (title 00010000/52534245, "RSBE").
pub const BRAWL_SAVE_DIR: [&str; 4] = ["title", "00010000", "52534245", "data"];

const STAGING_SUFFIX: &str = ".seeding";
/// Brawl writes it last when it makes its save, and treats a save without it as broken.
const BANNER: &str = "banner.bin";
/// The size of the banner.bin the game writes (0xA0 header, 192x64 banner, one 48x48 icon). P+
/// asks to create a save when banner.bin has any other size (bug report #138).
pub const BRAWL_BANNER_SIZE: i64 = 0x72a0;

/// Where autosv0.bin/autosv1.bin hold Brawl's unlocks (the file is the global record from its +0x14):
/// the record's announced-unlock flags and the words after them (+0x1C..+0x54, a character's "has
/// joined the brawl!" among them), and its unlock bits (+0x258..+0x28C, fn_8004F3BC's, Assist
/// Trophies 0-5 included). P+'s template has them set; a save the game makes has none.
pub const SAVE_UNLOCK_BYTES: [(usize, usize); 2] = [(0x08, 0x40), (0x244, 0x278)];
const UNLOCK_FILES: [&str; 2] = ["autosv0.bin", "autosv1.bin"];

/// Whether `save` lacks any unlock bit `template` has ([`SAVE_UNLOCK_BYTES`]).
pub fn lacks_unlocks_of(save: &[u8], template: &[u8]) -> bool {
    for (from, to) in SAVE_UNLOCK_BYTES {
        for i in from..to.min(template.len()) {
            if (save.get(i).copied().unwrap_or(0) & template[i]) != template[i] {
                return true;
            }
        }
    }
    false
}

/// The first file of UNLOCK_FILES in `save_dir` that lacks an unlock of the template's in `template_dir`, or `None`.
async fn file_lacking_unlocks(save_dir: &str, template_dir: &str) -> Option<&'static str> {
    for name in UNLOCK_FILES {
        let Ok(template) = fsx::read_file(&node_path::join(&[template_dir, name])).await else {
            continue;
        };
        let save = fsx::read_file(&node_path::join(&[save_dir, name])).await.unwrap_or_default();
        if lacks_unlocks_of(&save, &template) {
            return Some(name);
        }
    }
    None
}

/// A file of a save folder: its size, -1 when it could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrawlSaveFile {
    pub name: String,
    pub size: i64,
}

/// What [`ensure_brawl_save`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrawlSaveResult {
    Present {
        dir: String,
    },
    Seeded {
        dir: String,
        from: String,
        files: usize,
        bytes: u64,
        removed: Vec<String>,
        /// Where a save P+ refuses was moved, or `None`.
        backup: Option<String>,
    },
    NoTemplate {
        dir: String,
        removed: Vec<String>,
        backup: Option<String>,
    },
}

impl BrawlSaveResult {
    /// The `action` text: "present", "seeded" or "no-template".
    pub fn action(&self) -> &'static str {
        match self {
            BrawlSaveResult::Present { .. } => "present",
            BrawlSaveResult::Seeded { .. } => "seeded",
            BrawlSaveResult::NoTemplate { .. } => "no-template",
        }
    }

    pub fn dir(&self) -> &str {
        match self {
            BrawlSaveResult::Present { dir } | BrawlSaveResult::Seeded { dir, .. } | BrawlSaveResult::NoTemplate { dir, .. } => dir,
        }
    }
}

pub fn brawl_save_dir(nand_root: &str) -> String {
    let mut parts = vec![nand_root];
    parts.extend(BRAWL_SAVE_DIR);
    node_path::join(&parts)
}

fn find_banner(files: &[BrawlSaveFile]) -> Option<&BrawlSaveFile> {
    files.iter().find(|f| f.name.to_lowercase() == BANNER)
}

/// Whether a save folder's files are a save P+ boots with (it has its banner, of the game's size).
pub fn is_usable_brawl_save(files: &[BrawlSaveFile]) -> bool {
    find_banner(files).is_some_and(|banner| banner.size == BRAWL_BANNER_SIZE)
}

/// The files of a save folder with their sizes, or `None` when there is no folder.
pub async fn list_brawl_save_files(dir: &str) -> Option<Vec<BrawlSaveFile>> {
    let entries = fsx::readdir_types(dir).await.ok()?;
    let mut files = Vec::new();
    for e in entries.into_iter().filter(|e| e.is_file) {
        let size = fsx::stat(&node_path::join(&[dir, &e.name])).await.map_or(-1, |st| st.len() as i64);
        files.push(BrawlSaveFile { name: e.name, size });
    }
    Some(files)
}

/// Moves the save folder `dir` to a new folder under `backup_root`; returns it.
async fn move_to_backup(dir: &str, backup_root: &str) -> InstallResult<String> {
    let stamp = clock::iso_now().replace([':', '.'], "-");
    let mut backup = node_path::join(&[backup_root, &stamp]);
    let mut n = 1;
    while std::path::Path::new(&backup).fs_exists() {
        backup = node_path::join(&[backup_root, &format!("{stamp}-{n}")]);
        n += 1;
    }
    fsx::mkdir_p(backup_root).await?;
    if fsx::rename(dir, &backup).await.is_err() {
        // Another volume, or a file held open: copy, then empty the folder
        ppo_common::node_fs::cp_recursive(dir, &backup).await?;
        fsx::rm_rf(dir).await?;
    }
    Ok(backup)
}

/// What [`ensure_brawl_save`] is told.
pub struct EnsureBrawlSave<'a> {
    pub nand_root: &'a str,
    pub template_roots: &'a [String],
    /// Where a save P+ refuses is moved (a folder per time). `None`:
    /// `<NAND root's folder>/SaveBackups/RSBE`.
    pub backup_root: Option<&'a str>,
    /// Only a save no Brawl boots with (files without banner.bin) is replaced. No save, and one with
    /// a banner of any size (another Brawl build's), stay: the Dolphin opens without a game, and the
    /// player may boot something other than P+ from it.
    pub broken_only: bool,
    /// A save that lacks an unlock of the template's (the first template with a save) is moved away
    /// and the template seeded: for the NANDs of replays and spectated games, which hold no player's
    /// save.
    pub with_unlocks: bool,
    /// The save seeded becomes the player's own: without the template's trophies, stickers and Subspace saves
    /// (collection). Not for replays and spectated games.
    pub empty_collection: bool,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
}

impl<'a> EnsureBrawlSave<'a> {
    pub fn new(nand_root: &'a str, template_roots: &'a [String]) -> Self {
        Self { nand_root, template_roots, backup_root: None, broken_only: false, with_unlocks: false, empty_collection: false, log: None }
    }
}

/// Copies the Brawl save from the first template root that has one into `nand_root`, unless the
/// NAND already has a save. A template root is laid out like a NAND root (`title/...`), as P+'s
/// `Sys/NetplaySave` is.
pub async fn ensure_brawl_save(opts: EnsureBrawlSave<'_>) -> InstallResult<BrawlSaveResult> {
    let EnsureBrawlSave { nand_root, template_roots, backup_root, broken_only, with_unlocks, empty_collection, log } = opts;
    let default_backup_root = node_path::join(&[&node_path::dirname(nand_root), "SaveBackups", "RSBE"]);
    let backup_root = backup_root.unwrap_or(&default_backup_root);
    let log = |message: String| {
        if let Some(log) = log {
            log(message);
        }
    };
    let dir = brawl_save_dir(nand_root);
    let mut existing = list_brawl_save_files(&dir).await;
    let mut backup: Option<String> = None;
    if existing.as_deref().is_some_and(is_usable_brawl_save) {
        let template = if with_unlocks { first_template(template_roots).await } else { None };
        let lacking = match &template {
            Some(template) => file_lacking_unlocks(&dir, template).await,
            None => None,
        };
        let Some(lacking) = lacking else {
            return Ok(BrawlSaveResult::Present { dir });
        };
        let moved = move_to_backup(&dir, backup_root).await?;
        log(format!(
            "Moved a Brawl save without the unlocks of {} (its {lacking}) to {moved}",
            template.as_deref().unwrap_or("null")
        ));
        backup = Some(moved);
        existing = None;
    }
    if broken_only && existing.as_deref().is_none_or(|files| files.is_empty() || find_banner(files).is_some()) {
        return Ok(BrawlSaveResult::Present { dir });
    }
    // A banner of another size: a whole save, which P+ still takes for none
    let banner = existing.as_deref().and_then(find_banner).cloned();
    if let Some(banner) = banner {
        let moved = move_to_backup(&dir, backup_root).await?;
        log(format!("Moved a Brawl save P+ refuses ({BANNER} of {} bytes, not {BRAWL_BANNER_SIZE}) to {moved}", banner.size));
        backup = Some(moved);
        existing = None;
    }
    // Files without a banner: what is left of a broken save, which only stops Brawl making a new one
    let mut removed: Vec<String> = existing.unwrap_or_default().into_iter().map(|e| e.name).collect();
    removed.sort_by(|a, b| ppo_common::js::compare(a, b));
    if !removed.is_empty() {
        for name in &removed {
            fsx::rm_force(&node_path::join(&[&dir, name])).await?;
        }
        log(format!("Removed a Brawl save without {BANNER} from {dir} ({})", removed.join(", ")));
    }

    for root in template_roots {
        let from = brawl_save_dir(root);
        let Some(files) = list_brawl_save_files(&from).await.filter(|files| !files.is_empty()) else {
            continue;
        };
        if let Some(template_banner) = find_banner(&files).filter(|banner| banner.size != BRAWL_BANNER_SIZE) {
            log(format!("Skipped the Brawl save template {from}: P+ refuses its {BANNER} ({} bytes)", template_banner.size));
            continue;
        }
        let staging = format!("{dir}{STAGING_SUFFIX}");
        fsx::rm_rf(&staging).await?;
        fsx::mkdir_p(&staging).await?;
        let mut bytes = 0u64;
        for f in &files {
            let staged = node_path::join(&[&staging, &f.name]);
            let source = node_path::join(&[&from, &f.name]);
            fsx::copy_file(&source, &staged).await?;
            if empty_collection {
                if let Some(own) = without_collection(&f.name, &fsx::read_file(&source).await?) {
                    fsx::write_file(&staged, &own).await?;
                }
            }
            bytes += fsx::stat(&staged).await?.len();
        }
        // The game (or another Play) may have written a save meanwhile: then keep that one.
        let now = list_brawl_save_files(&dir).await;
        if now.as_deref().is_some_and(is_usable_brawl_save) {
            fsx::rm_rf(&staging).await?;
            return Ok(BrawlSaveResult::Present { dir });
        }
        if now.is_some() {
            // Empty (Dolphin made it at a disc boot), or what the removal above left
            fsx::rm_rf(&dir).await?;
        }
        fsx::rename(&staging, &dir).await?;
        log(format!("Seeded the Brawl save in {dir} from {from} ({} files, {bytes} bytes)", files.len()));
        return Ok(BrawlSaveResult::Seeded { dir, from, files: files.len(), bytes, removed, backup });
    }
    log(format!("No Brawl save template found ({}); P+ will offer to create a save", template_roots.join(", ")));
    Ok(BrawlSaveResult::NoTemplate { dir, removed, backup })
}

/// The save folder of the first template root that has a save, or `None`.
async fn first_template(template_roots: &[String]) -> Option<String> {
    for root in template_roots {
        let from = brawl_save_dir(root);
        if list_brawl_save_files(&from).await.is_some_and(|files| !files.is_empty()) {
            return Some(from);
        }
    }
    None
}

/// The NAND root Dolphin uses for a User folder: `[General] NANDRootPath` of its Dolphin.ini when
/// set, else `<User>/Wii` (Dolphin's default, D_WIIROOT_IDX).
pub fn nand_root_for(user_folder: &str, configured_nand_root: Option<&str>) -> String {
    let configured = configured_nand_root.map(ppo_common::js::trim).unwrap_or("");
    if !configured.is_empty() {
        return if node_path::is_absolute(configured) { configured.to_owned() } else { node_path::resolve(&[user_folder, configured]) };
    }
    node_path::join(&[user_folder, "Wii"])
}
