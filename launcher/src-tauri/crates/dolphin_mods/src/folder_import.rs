//! "Add a mod folder" (docs/design/brawl-mods.md §8): most Brawl mods ship as a whole Dolphin folder (Brawl Minus,
//! REX, Project+): a launcher (`.dol` or `.elf`) under `Launcher/`, and maybe an SD card image under the User folder.
//! This finds them so the player only picks the folder.
//!
//! The port of `mods/folder_import.ts`.

use ppo_common::js::{compare, is_white_space, slice, trim};
use ppo_common::node_error::NodeError;
use ppo_common::node_path::{basename, join};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderParts {
    /// A name for the build: the folder's, without " - Dolphin" and the like.
    pub name: String,
    pub launcher_path: Option<String>,
    pub sd_path: Option<String>,
}

const LAUNCHER_DIRS: [&str; 4] = ["Launcher", "launcher", "user/Launcher", "User/Launcher"];
// "Wii/sd.raw": the User folder itself picked (Brawl Online's own P+ is `<game files>/User`).
const SD_FILES: [&str; 6] = ["user/Wii/sd.raw", "User/Wii/sd.raw", "User/Load/WiiSD.raw", "user/Load/WiiSD.raw", "Wii/sd.raw", "sd.raw"];

pub const NOTHING_FOUND: &str = "No mod launcher (.dol or .elf) or SD card was found in that folder.";

fn is_file(p: &str) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file())
}

/// `readdir(dir, { withFileTypes: true })` (none when it fails): each name, a file, a folder (links are neither).
fn entries(dir: &str) -> Vec<(String, bool, bool)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut entries: Vec<(String, bool, bool)> = read
        .filter_map(Result::ok)
        .map(|e| {
            let t = e.file_type().ok();
            (e.file_name().to_string_lossy().into_owned(), t.is_some_and(|t| t.is_file()), t.is_some_and(|t| t.is_dir()))
        })
        .collect();
    // fs.readdir's order (by the names' bytes on macOS and Linux).
    ppo_common::node_fs::sort_as_readdir(&mut entries, |(name, _, _)| name);
    entries
}

/// The folder itself, or its only subfolder when that holds the Dolphin (archives often nest one).
fn dolphin_root(dir: &str) -> String {
    let entries = entries(dir);
    if entries.iter().any(|(name, _, _)| matches!(name.as_str(), "Launcher" | "launcher" | "user" | "User" | "Sys")) {
        return dir.to_owned();
    }
    let dirs: Vec<&String> = entries.iter().filter(|e| e.2).map(|e| &e.0).collect();
    if dirs.len() == 1 {
        join(&[dir, dirs[0]])
    } else {
        dir.to_owned()
    }
}

/// `/\.(dol|elf)$/i`.
fn is_launcher_file(f: &str) -> bool {
    let b = f.as_bytes();
    b.len() >= 4 && (b[b.len() - 4..].eq_ignore_ascii_case(b".dol") || b[b.len() - 4..].eq_ignore_ascii_case(b".elf"))
}

/// Of a mod's launchers, the one for netplay ("REX Netplay Launcher.elf" over the offline one).
pub fn pick_launcher(files: &[String]) -> Option<String> {
    let mut launchers: Vec<&String> = files.iter().filter(|f| is_launcher_file(f)).collect();
    if launchers.is_empty() {
        return None;
    }
    if let Some(f) = launchers.iter().find(|f| basename(f).to_ascii_lowercase().contains("netplay")) {
        return Some((*f).clone());
    }
    launchers.sort_by(|a, b| compare(a, b));
    Some(launchers[0].clone())
}

/// Strips `/\s*<word>\s*$/i` once, where `word` is matched by `strip_word` (which returns what is before it).
fn strip_suffix_ws<'a>(s: &'a str, strip_word: impl Fn(&'a str) -> Option<&'a str>) -> Option<&'a str> {
    let before = strip_word(s.trim_end_matches(is_white_space))?;
    Some(before.trim_end_matches(is_white_space))
}

fn strip_ascii_ci<'a>(s: &'a str, word: &str) -> Option<&'a str> {
    let n = word.len();
    (s.len() >= n && s.is_char_boundary(s.len() - n) && s[s.len() - n..].eq_ignore_ascii_case(word)).then(|| &s[..s.len() - n])
}

pub fn clean_folder_name(folder: &str) -> String {
    let base = basename(folder);
    // .replace(/\s*[-–]\s*Dolphin\s*$/i, "")
    let mut cleaned: &str = &base;
    if let Some(rest) = strip_suffix_ws(cleaned, |s| {
        strip_ascii_ci(s, "dolphin").map(|s| s.trim_end_matches(is_white_space)).and_then(|s| s.strip_suffix('-').or_else(|| s.strip_suffix('–')))
    }) {
        cleaned = rest;
    }
    // .replace(/\s*\(Dolphin\)\s*$/i, "")
    if let Some(rest) = strip_suffix_ws(cleaned, |s| strip_ascii_ci(s, "(dolphin)")) {
        cleaned = rest;
    }
    // .replace(/\s+/g, " ").trim()
    let mut spaced = String::with_capacity(cleaned.len());
    let mut in_space = false;
    for c in cleaned.chars() {
        if is_white_space(c) {
            if !in_space {
                spaced.push(' ');
            }
            in_space = true;
        } else {
            spaced.push(c);
            in_space = false;
        }
    }
    let cleaned = trim(&spaced);
    slice(if cleaned.is_empty() { &base } else { cleaned }, 0, Some(64))
}

pub async fn find_mod_parts(folder: &str) -> Result<FolderParts, NodeError> {
    let f = folder.to_owned();
    crate::save_import::blocking(move || find_mod_parts_sync(&f)).await
}

pub fn find_mod_parts_sync(folder: &str) -> Result<FolderParts, NodeError> {
    let root = dolphin_root(folder);
    let mut files = Vec::new();
    for sub in LAUNCHER_DIRS {
        let dir = join(&[&root, sub]);
        files.extend(entries(&dir).into_iter().filter(|e| e.1).map(|e| join(&[&dir, &e.0])));
    }
    let launcher_path = pick_launcher(&files);
    let sd_path = SD_FILES.iter().map(|rel| join(&[&root, rel])).find(|p| is_file(p));
    if launcher_path.is_none() && sd_path.is_none() {
        return Err(NodeError::plain(NOTHING_FOUND));
    }
    Ok(FolderParts { name: clean_folder_name(folder), launcher_path, sd_path })
}
