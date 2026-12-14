//! HD textures from a mod's own Dolphin folder. A room's Dolphin is the netplay one, so it read custom textures only
//! from `<netplay User>/Load/Textures`. When the Dolphin folder the build's launcher or SD card is in (up to three
//! folders above either) has a pack for the game in its `Load/Textures`, the room's Dolphin uses that `Load` folder
//! (`General.LoadPath`) with custom textures on, unless that Dolphin has them off. Both are command-line settings
//! (mods_args), never written to an ini.
//!
//! The port of `mods/mod_textures.ts`. Each async function has a `_sync` twin.

use std::collections::HashSet;

use ppo_common::js::{slice, trim};
use ppo_common::node_path::{basename, dirname, join, relative, resolve};
use serde::Serialize;

use crate::save_import::blocking;

/// Dolphin's own name for it (D_LOAD_DIR); mods ship their User folder as `User` or `user`.
/// (`path.join("User", "Load")`: the system's separator.)
#[cfg(windows)]
const LOAD_DIRS: [&str; 3] = ["Load", "User\\Load", "user\\Load"];
#[cfg(not(windows))]
const LOAD_DIRS: [&str; 3] = ["Load", "User/Load", "user/Load"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModTextures {
    pub load_path: String,
}

fn is_dir(p: &str) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_dir())
}

/// The IDs Dolphin looks for textures under (SConfig::GetGameIDsForTextures): a launcher boot is
/// `ID-<launcher's name>` and keeps it in front of the disc's ID once the launcher boots the disc.
pub fn texture_game_ids(game_id: &str, launcher_path: Option<&str>) -> Vec<String> {
    let Some(launcher) = launcher_path.filter(|l| !l.is_empty()) else {
        return vec![game_id.to_owned()];
    };
    let name = basename(launcher);
    let stem = match name.rfind('.') {
        Some(dot) => &name[..dot],
        None => &name,
    };
    vec![format!("ID-{stem}-{game_id}"), game_id.to_owned()]
}

/// True if Dolphin finds textures for `game_id` in `textures` (VideoCommon's GetTextureDirectoriesWithGameId).
pub async fn has_texture_pack(textures: &str, game_id: &str, launcher_path: Option<&str>) -> bool {
    let (t, g, l) = (textures.to_owned(), game_id.to_owned(), launcher_path.map(str::to_owned));
    blocking(move || has_texture_pack_sync(&t, &g, l.as_deref())).await
}

pub fn has_texture_pack_sync(textures: &str, game_id: &str, launcher_path: Option<&str>) -> bool {
    let short = slice(game_id, 0, Some(3));
    let mut names = texture_game_ids(game_id, launcher_path);
    names.push(short.clone());
    if names.iter().any(|name| is_dir(&join(&[textures, name]))) {
        return true;
    }
    let markers: HashSet<String> = [game_id.to_owned(), short, "all".to_owned()].iter().map(|n| format!("{n}.txt")).collect();
    fn search(dir: &str, markers: &HashSet<String>) -> bool {
        let entries: Vec<(String, std::fs::FileType)> = match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter_map(|e| e.file_type().ok().map(|t| (e.file_name().to_string_lossy().into_owned(), t)))
                .collect(),
            Err(_) => Vec::new(),
        };
        if entries.iter().any(|(name, t)| t.is_file() && markers.contains(name)) {
            return true;
        }
        entries.iter().any(|(name, t)| t.is_dir() && search(&join(&[dir, name]), markers))
    }
    search(textures, &markers)
}

/// `^\[(.*)\]$` (`.` is no line terminator).
fn header(line: &str) -> Option<&str> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    (!inner.contains(['\n', '\r', '\u{2028}', '\u{2029}'])).then_some(inner)
}

fn is_js_space(c: char) -> bool {
    ppo_common::js::is_white_space(c)
}

/// `^(\w+)\s*=\s*(\S+)`: the key and the value's first run of non-space.
fn setting(line: &str) -> Option<(&str, &str)> {
    let key_end = line.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(line.len());
    if key_end == 0 {
        return None;
    }
    let rest = line[key_end..].trim_start_matches(is_js_space);
    let rest = rest.strip_prefix('=')?.trim_start_matches(is_js_space);
    let value_end = rest.find(is_js_space).unwrap_or(rest.len());
    (value_end > 0).then(|| (&line[..key_end], &rest[..value_end]))
}

/// A `[Settings]` switch in the GFX.ini of the User folder `user_folder`: true or false as written there, or `None`.
fn read_gfx_switch(user_folder: &str, key: &str) -> Option<bool> {
    let ini = std::fs::read(join(&[user_folder, "Config", "GFX.ini"])).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut section = String::new();
    for raw in ini.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let line = trim(raw);
        if let Some(h) = header(line) {
            section = h.to_owned();
            continue;
        }
        if section == "Settings" {
            if let Some((k, v)) = setting(line) {
                if k.to_lowercase() == key.to_lowercase() {
                    return Some(v.to_lowercase() != "false" && v != "0");
                }
            }
        }
    }
    None
}

/// `[Settings] HiresTextures` in the GFX.ini of the User folder (Dolphin's default is off).
pub async fn read_hires_textures_setting(user_folder: &str) -> Option<bool> {
    let u = user_folder.to_owned();
    blocking(move || read_gfx_switch(&u, "HiresTextures")).await
}

pub fn read_hires_textures_setting_sync(user_folder: &str) -> Option<bool> {
    read_gfx_switch(user_folder, "HiresTextures")
}

/// `[Settings] CacheHiresTextures` (Dolphin's default is on).
pub async fn read_cache_hires_textures_setting(user_folder: &str) -> Option<bool> {
    let u = user_folder.to_owned();
    blocking(move || read_gfx_switch(&u, "CacheHiresTextures")).await
}

pub fn read_cache_hires_textures_setting_sync(user_folder: &str) -> Option<bool> {
    read_gfx_switch(user_folder, "CacheHiresTextures")
}

/// The `Load` folder of the mod's Dolphin folder when it has textures for the build's game and that Dolphin uses
/// them, else `None` (the netplay User folder's own `Load`).
pub async fn find_mod_textures(launcher_path: Option<&str>, sd_path: Option<&str>, game_id: Option<&str>, netplay_user_folder: &str) -> Option<ModTextures> {
    let (l, s, g, n) = (launcher_path.map(str::to_owned), sd_path.map(str::to_owned), game_id.map(str::to_owned), netplay_user_folder.to_owned());
    blocking(move || find_mod_textures_sync(l.as_deref(), s.as_deref(), g.as_deref(), &n)).await
}

pub fn find_mod_textures_sync(launcher_path: Option<&str>, sd_path: Option<&str>, game_id: Option<&str>, netplay_user_folder: &str) -> Option<ModTextures> {
    let game_id = game_id.filter(|g| !g.is_empty())?;
    let launcher_path = launcher_path.filter(|l| !l.is_empty());
    let own_load = resolve(&[netplay_user_folder, "Load"]);
    for file in [launcher_path, sd_path].into_iter().flatten().filter(|f| !f.is_empty()) {
        let mut dir = dirname(&resolve(&[file]));
        for _ in 0..3 {
            for sub in LOAD_DIRS {
                let load = join(&[&dir, sub]);
                if relative(&load, &own_load).is_empty() {
                    // The netplay User folder's own (P+'s card as a build): what Dolphin reads anyway.
                    return None;
                }
                if has_texture_pack_sync(&join(&[&load, "Textures"]), game_id, launcher_path) {
                    let on = read_gfx_switch(&join(&[&load, ".."]), "HiresTextures").unwrap_or(true);
                    return on.then_some(ModTextures { load_path: load });
                }
            }
            let parent = dirname(&dir);
            if parent == dir {
                break;
            }
            dir = parent;
        }
    }
    None
}
