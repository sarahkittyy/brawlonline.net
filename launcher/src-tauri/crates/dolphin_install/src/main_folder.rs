//! The Brawl Online folder (Settings > Dolphin, player feedback 2026-10-25: "it
//! would be nice to have all these things in one place rather than have so many different
//! settings to choose a path for"): one folder the player picks, with the game files (the netplay
//! folder) in `Game Files` and the replays (with their `Highlights` clips and `Spectated` games) in
//! `Replays`. Unset (`mainFolder` null) everything stays where it is, as before: the game files in
//! `<userData>/netplay` or Settings' game files folder, the replays in `Documents/Brawl Online`.
//! DolphinManager.moveMainFolder moves them; these are its pieces that need no launcher.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::fsx;
use ppo_common::is_subdirectory::is_subdirectory;
use ppo_dolphin_base::node_path;
use ppo_settings::types::{SettingUpdate, SettingsSchema};
use serde_json::Value;

pub const MAIN_FOLDER_GAME_FILES: &str = "Game Files";
pub const MAIN_FOLDER_REPLAYS: &str = "Replays";
const MAIN_FOLDER_ENTRIES: [&str; 2] = [MAIN_FOLDER_GAME_FILES, MAIN_FOLDER_REPLAYS];
// Files Explorer and Finder put in folders: they don't make a folder the player's.
const SYSTEM_FILES: [&str; 3] = ["desktop.ini", "thumbs.db", ".ds_store"];

/// `new MainFolderError(message)`.
pub fn main_folder_error(message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::MainFolder, message)
}

/// A move of a folder: everything at or under `from` is now under `to`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderMove {
    pub from: String,
    pub to: String,
}

pub fn same_path(a: &str, b: &str) -> bool {
    node_path::relative(&node_path::resolve(&[a]), &node_path::resolve(&[b])).is_empty()
}

/// `name.toLowerCase()` of a file name, as JavaScript lowers it.
fn js_lower(name: &str) -> String {
    // (Rust's and V8's full lower-casing agree, final sigma included, up to their Unicode
    // versions; what the result is compared with is ASCII.)
    name.to_lowercase()
}

/// True if `dir` is missing, empty or holds nothing but a Brawl Online folder's own folders.
async fn usable_main_folder(dir: &str) -> InstallResult<bool> {
    let names = match fsx::readdir(dir).await {
        Ok(names) => names,
        Err(err) if err.code() == "ENOENT" => return Ok(true),
        Err(err) if err.code() == "ENOTDIR" => return Ok(false),
        Err(err) => return Err(err),
    };
    Ok(names.iter().all(|name| is_main_folder_entry(name)))
}

/// The Brawl Online folder when the player picks `picked`: the folder itself when it is missing,
/// empty or already a Brawl Online folder, else a `<subfolder_name>` folder inside it (picking `D:\`
/// gives `D:\Brawl Online`), as the game files folder did.
pub async fn choose_main_folder(picked: &str, subfolder_name: &str) -> InstallResult<String> {
    let folder = node_path::resolve(&[picked]);
    if usable_main_folder(&folder).await? {
        return Ok(folder);
    }
    let inside = node_path::join(&[&folder, subfolder_name]);
    if usable_main_folder(&inside).await? {
        return Ok(inside);
    }
    Err(main_folder_error(format!("{inside} already exists and is not empty.")))
}

/// The Brawl Online folder a new install starts with beside a launcher installed on another drive.
pub const FIRST_START_FOLDER: &str = "Brawl Online Files";
/// Dolphin and Project+'s files (4.2 GB with the margin) and some room for replays.
const FIRST_START_BYTES: f64 = 5e9;

/// What [`first_start_main_folder`] looks at.
pub struct FirstStart<'a> {
    /// `paths::launcher_install_folder`.
    pub install_folder: Option<&'a str>,
    pub user_data: &'a str,
    /// `disk_space::disk_place` on Windows ("C:").
    pub drive_of: &'a dyn Fn(&str) -> String,
    pub free_bytes: &'a dyn Fn(&str) -> Option<f64>,
}

/// Where a new install keeps its game files and replays when the player installed the launcher on
/// another drive than the profile's: `<install folder's parent>/Brawl Online Files`, else the same
/// folder at the drive's root when that parent cannot be written. Never inside the install folder,
/// which updates delete. `None`: the defaults (the launcher is on the profile's drive, or the other
/// drive has no room or cannot be written). The folder with its `Game Files` is made.
/// Bug report #1075: a full C:, the launcher installed on Z:, and 4 GB still went to C:.
pub fn first_start_main_folder(start: &FirstStart<'_>) -> Option<String> {
    let install = start.install_folder?;
    let drive = (start.drive_of)(install);
    if drive == (start.drive_of)(start.user_data) || !(start.free_bytes)(install).is_some_and(|free| free >= FIRST_START_BYTES) {
        return None;
    }
    let mut parents = vec![node_path::dirname(install)];
    let root = format!("{drive}\\");
    if drive.ends_with(':') && !same_path(&parents[0], &root) {
        parents.push(root);
    }
    parents.into_iter().map(|parent| node_path::join(&[&parent, FIRST_START_FOLDER])).find(|folder| {
        !same_path(folder, install)
            && !is_subdirectory(install, folder)
            && usable_names(std::fs::read_dir(folder).map(|entries| {
                entries.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()
            }))
            && ppo_common::fs_stat::create_dir_all(std::path::Path::new(&node_path::join(&[folder, MAIN_FOLDER_GAME_FILES]))).is_ok()
    })
}

/// [`usable_main_folder`] of a listing already read.
fn usable_names(names: std::io::Result<Vec<String>>) -> bool {
    match names {
        Ok(names) => names.iter().all(|name| is_main_folder_entry(name)),
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

fn is_main_folder_entry(name: &str) -> bool {
    MAIN_FOLDER_ENTRIES.contains(&name) || SYSTEM_FILES.contains(&js_lower(name).as_str())
}

/// `p` after `move_`: its new path when it is `move_.from` or inside it, else `None`.
pub fn rebase_path(p: &str, move_: &FolderMove) -> Option<String> {
    if same_path(p, &move_.from) {
        return Some(move_.to.clone());
    }
    if is_subdirectory(&move_.from, p) {
        return Some(node_path::join(&[&move_.to, &node_path::relative(&move_.from, p)]));
    }
    None
}

fn rebase_all(p: &str, moves: &[FolderMove]) -> String {
    moves.iter().fold(p.to_owned(), |current, move_| rebase_path(&current, move_).unwrap_or(current))
}

/// `Pick<SettingsSchema, "extraSlpPaths" | "clipsFolder" | "favoriteHighlights" | "favoriteReplays" | "manualClips" | "removedHotkeyClips">`.
/// A manual clip is the setting's object as stored (`ManualClip`).
#[derive(Debug, Clone, Copy)]
pub struct RebaseSettingsInput<'a> {
    pub extra_slp_paths: &'a [String],
    pub clips_folder: Option<&'a str>,
    pub favorite_highlights: &'a [String],
    pub favorite_replays: &'a [String],
    pub manual_clips: &'a [Value],
    pub removed_hotkey_clips: &'a [String],
}

impl<'a> From<&'a SettingsSchema> for RebaseSettingsInput<'a> {
    fn from(settings: &'a SettingsSchema) -> Self {
        Self {
            extra_slp_paths: &settings.extra_slp_paths,
            clips_folder: settings.clips_folder.as_deref(),
            favorite_highlights: &settings.favorite_highlights,
            favorite_replays: &settings.favorite_replays,
            manual_clips: &settings.manual_clips,
            removed_hotkey_clips: &settings.removed_hotkey_clips,
        }
    }
}

/// The settings that hold paths of moved folders, changed to the new paths: the other replay
/// folders (Dolphin's own one is in the game files' User folder), the clips folder, the starred
/// highlights (keyed by replay path, favorites.ts) and replays, the manual clips and the removed hotkey
/// clips (keyed by replay path, hotkey_clips.ts). Empty when none does.
///
/// A manual clip whose `path` is not a text is left as it is here; [`try_rebase_settings`] throws
/// JavaScript's TypeError for it.
pub fn rebase_settings(settings: RebaseSettingsInput<'_>, moves: &[FolderMove]) -> Vec<SettingUpdate> {
    rebase_settings_with(settings, moves, false).unwrap_or_default()
}

/// `rebaseSettings` with its errors: a manual clip that is `null` throws V8's TypeError of
/// `clip.path`, and one whose `path` is not a text throws `path.resolve`'s when there is a move.
pub fn try_rebase_settings(settings: RebaseSettingsInput<'_>, moves: &[FolderMove]) -> InstallResult<Vec<SettingUpdate>> {
    rebase_settings_with(settings, moves, true)
}

/// `<replay path>|<two more parts>` with its path changed: the path may have `|` in it, the rest never does.
fn rebase_row_key(key: &String, moves: &[FolderMove]) -> String {
    let parts: Vec<&str> = key.split('|').collect();
    if parts.len() < 3 {
        return key.clone();
    }
    let (replay, rest) = parts.split_at(parts.len() - 2);
    format!("{}|{}", rebase_all(&replay.join("|"), moves), rest.join("|"))
}

fn rebase_settings_with(settings: RebaseSettingsInput<'_>, moves: &[FolderMove], throws: bool) -> InstallResult<Vec<SettingUpdate>> {
    if throws {
        for clip in settings.manual_clips {
            if clip.is_null() {
                return Err(InstallError::of(ErrorKind::Type, "Cannot read properties of null (reading 'path')"));
            }
            let path = clip.as_object().and_then(|o| o.get("path"));
            if !moves.is_empty() && !path.is_some_and(Value::is_string) {
                return Err(InstallError::invalid_path_arg("paths[0]", path));
            }
        }
    }
    let mut updates = Vec::new();
    let extra_slp_paths: Vec<String> = settings.extra_slp_paths.iter().map(|p| rebase_all(p, moves)).collect();
    if extra_slp_paths.iter().zip(settings.extra_slp_paths).any(|(p, was)| p != was) {
        updates.push(SettingUpdate::new("extraSlpPaths", extra_slp_paths));
    }
    if let Some(was) = settings.clips_folder {
        let clips_folder = rebase_all(was, moves);
        if clips_folder != was {
            updates.push(SettingUpdate::new("clipsFolder", clips_folder));
        }
    }
    // `<replay path>|<kind>|<start frame>`.
    let favorite_highlights: Vec<String> = settings.favorite_highlights.iter().map(|key| rebase_row_key(key, moves)).collect();
    if favorite_highlights.iter().zip(settings.favorite_highlights).any(|(k, was)| k != was) {
        updates.push(SettingUpdate::new("favoriteHighlights", favorite_highlights));
    }
    let favorite_replays: Vec<String> = settings.favorite_replays.iter().map(|p| rebase_all(p, moves)).collect();
    if favorite_replays.iter().zip(settings.favorite_replays).any(|(p, was)| p != was) {
        updates.push(SettingUpdate::new("favoriteReplays", favorite_replays));
    }
    let mut any_clip_moved = false;
    let manual_clips: Vec<Value> = settings
        .manual_clips
        .iter()
        .map(|clip| {
            // (A clip without a text `path`: `try_rebase_settings` threw already.)
            let Some(path) = clip.get("path").and_then(Value::as_str) else {
                return clip.clone();
            };
            let moved = rebase_all(path, moves);
            if moved == path {
                return clip.clone();
            }
            any_clip_moved = true;
            // `{ ...clip, path: moved }`: the key keeps its place.
            let mut clip = clip.clone();
            clip["path"] = Value::String(moved);
            clip
        })
        .collect();
    if any_clip_moved {
        updates.push(SettingUpdate::new("manualClips", manual_clips));
    }
    // `<replay path>|<start frame>|<end frame>`.
    let removed_hotkey_clips: Vec<String> = settings.removed_hotkey_clips.iter().map(|key| rebase_row_key(key, moves)).collect();
    if removed_hotkey_clips.iter().zip(settings.removed_hotkey_clips).any(|(k, was)| k != was) {
        updates.push(SettingUpdate::new("removedHotkeyClips", removed_hotkey_clips));
    }
    Ok(updates)
}

/// True if the replay folder `root_slp_path` is the launcher's own, which moves with the Brawl
/// Online folder: the default one (`Documents/Brawl Online`) or the Brawl Online folder's
/// `Replays`. A replay folder the player chose stays where it is.
pub fn is_own_replay_folder(root_slp_path: &str, default_root_slp_path: &str, main_folder: Option<&str>) -> bool {
    same_path(root_slp_path, default_root_slp_path)
        || main_folder.is_some_and(|main_folder| same_path(root_slp_path, &node_path::join(&[main_folder, MAIN_FOLDER_REPLAYS])))
}
