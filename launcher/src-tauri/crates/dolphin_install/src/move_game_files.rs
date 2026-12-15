//! move_game_files.ts: moves the netplay folder (`<userData>/netplay` by default: the User folder
//! with P+'s 2 GB SD card, P+'s files and the 2 GB patched copy of the card) to a folder chosen in
//! Settings > Dolphin, so the game files need not stay on the system drive (player feedback
//! 2026-10-12: setting the Dolphin executable to a copy on another drive left the launcher
//! installing everything on C: again). Only the launcher's data is moved; the bundled Dolphin build
//! is installed into the new folder afterwards, as after a launcher update.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::bundled_dolphin::{read_dolphin_manifest, DOLPHIN_MANIFEST_NAME, OLD_DOLPHIN_DIR, PROTECTED_ENTRIES};
use crate::error::{ErrorKind, InstallError, InstallResult};
use crate::fsx::{self, LinkKind};
use crate::paths::patched_sd_card_folder;
use crate::sd_card::{relocate_patched_sd_source, stat_sd_source};
use crate::{BoxFuture, ByteProgress};
use ppo_common::copy_file::{copy_file_with_progress, CopyOptions};
use ppo_common::is_subdirectory::is_subdirectory;
use ppo_dolphin_base::node_path;

/// The netplay folder's entries that hold the launcher's and the player's data (not the Dolphin build).
pub fn game_data_entries() -> Vec<&'static str> {
    PROTECTED_ENTRIES.iter().copied().filter(|name| *name != DOLPHIN_MANIFEST_NAME).collect()
}

/// `new GameFilesMoveError(message)`.
pub fn game_files_move_error(message: impl Into<String>) -> InstallError {
    InstallError::of(ErrorKind::GameFilesMove, message)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GameFilesTargetKind {
    /// The game files are moved into `folder` (missing or empty).
    Move,
    /// `folder` already holds game files (a copy the player made): they are used as they are and
    /// the old ones are deleted, once the player agrees.
    Adopt,
}

/// `{ folder, kind }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct GameFilesTarget {
    pub folder: String,
    pub kind: GameFilesTargetKind,
}

fn same_path(a: &str, b: &str) -> bool {
    node_path::relative(&node_path::resolve(&[a]), &node_path::resolve(&[b])).is_empty()
}

fn sd_card_of(netplay_dir: &str) -> String {
    node_path::join(&[netplay_dir, "User", "Wii", "sd.raw"])
}

async fn entries(dir: &str) -> InstallResult<Option<Vec<String>>> {
    match fsx::readdir(dir).await {
        Ok(names) => Ok(Some(names)),
        Err(err) if err.code() == "ENOENT" => Ok(None),
        Err(err) => Err(err),
    }
}

/// True if `dir` has a Dolphin User folder: game files the player copied there.
async fn holds_game_files(dir: &str) -> bool {
    fsx::stat(&node_path::join(&[dir, "User"])).await.is_ok_and(|st| st.is_dir())
}

/// True if `folder` is the launcher's install folder or inside it (paths.ts launcherInstallFolder),
/// where every launcher update deletes it.
pub fn is_in_install_folder(folder: &str, install_folder: Option<&str>) -> bool {
    install_folder.is_some_and(|install| same_path(folder, install) || is_subdirectory(install, folder))
}

/// What `folder` would be as the game files' folder (`current` is the netplay folder in use): a
/// move into it when it is missing or empty, the game files in it when it holds a copy, `None` when
/// it has other things. Fails for the folder in use, a folder inside it or around it, and the
/// launcher's install folder or a folder inside it (`install_folder`): a player report 2026-10-19
/// lost the custom textures, Dolphin settings, hotkeys and controller settings in the User folder
/// to an update.
pub async fn check_game_files_target(folder: &str, current: &str, install_folder: Option<&str>) -> InstallResult<Option<GameFilesTarget>> {
    if same_path(folder, current) {
        return Err(game_files_move_error(format!("The game files are already in {folder}.")));
    }
    if is_subdirectory(current, folder) || is_subdirectory(folder, current) {
        return Err(game_files_move_error(format!("Choose a folder outside {current}.")));
    }
    if is_in_install_folder(folder, install_folder) {
        return Err(game_files_move_error(format!(
            "{folder} is inside the launcher's install folder ({}), which every launcher update deletes. Choose a folder outside it.",
            install_folder.unwrap_or_default()
        )));
    }
    if holds_game_files(folder).await {
        return Ok(Some(GameFilesTarget { folder: folder.to_owned(), kind: GameFilesTargetKind::Adopt }));
    }
    let names = entries(folder).await?;
    Ok(names.is_none_or(|names| names.is_empty()).then(|| GameFilesTarget { folder: folder.to_owned(), kind: GameFilesTargetKind::Move }))
}

/// Where the game files go when the player picks `picked`: the folder itself when it is empty (or
/// missing) or already holds game files, else a `<subfolder_name>` folder inside it (picking
/// `D:\Games` gives `D:\Games\Brawl Online`). `current` is the netplay folder in use. Never the
/// launcher's install folder or a folder inside it (`check_game_files_target`).
pub async fn choose_game_files_target(
    picked: &str,
    current: &str,
    subfolder_name: &str,
    install_folder: Option<&str>,
) -> InstallResult<GameFilesTarget> {
    let folder = node_path::resolve(&[picked]);
    let target = match check_game_files_target(&folder, current, install_folder).await? {
        Some(target) => Some(target),
        None => check_game_files_target(&node_path::join(&[&folder, subfolder_name]), current, install_folder).await?,
    };
    target.ok_or_else(|| game_files_move_error(format!("{} already exists and is not empty.", node_path::join(&[&folder, subfolder_name]))))
}

fn tree_size(p: String) -> BoxFuture<'static, InstallResult<f64>> {
    Box::pin(async move {
        let st = fsx::lstat(&p).await?;
        if !st.is_dir() {
            return Ok(if st.is_file() { st.len() as f64 } else { 0.0 });
        }
        let mut total = 0.0;
        for child in fsx::readdir(&p).await? {
            total += tree_size(node_path::join(&[&p, &child])).await?;
        }
        Ok(total)
    })
}

type OnBytes<'a> = dyn FnMut(f64) -> InstallResult<()> + Send + 'a;

/// Copies a tree, keeping symbolic links and modification times, reporting each file's bytes.
fn copy_tree<'a>(from: String, to: String, on_bytes: &'a mut OnBytes<'_>) -> BoxFuture<'a, InstallResult<()>> {
    Box::pin(async move {
        let st = fsx::lstat(&from).await?;
        if st.is_dir() {
            fsx::mkdir_p(&to).await?;
            for child in fsx::readdir(&from).await? {
                copy_tree(node_path::join(&[&from, &child]), node_path::join(&[&to, &child]), on_bytes).await?;
            }
        } else if st.is_symlink() {
            // A link to a folder (a texture pack kept on another drive, linked into User/Load/Textures) is
            // made again as a junction on Windows: a folder symbolic link needs administrator rights or
            // Developer Mode there. (A junction's target is absolute: a relative one is taken from where
            // the link now is, as it would be read there.)
            let target = fsx::readlink(&from).await?;
            let is_folder = fsx::stat(&from).await.is_ok_and(|s| s.is_dir());
            if cfg!(windows) && is_folder {
                fsx::symlink(&node_path::resolve(&[&node_path::dirname(&to), &target]), &to, LinkKind::Junction).await?;
            } else {
                fsx::symlink(&target, &to, LinkKind::Auto).await?;
            }
        } else if st.is_file() {
            let mut last = 0u64;
            let on_progress: Box<ByteProgress<'_>> = Box::new(|done, _total| {
                let bytes = done as f64 - last as f64;
                last = done;
                on_bytes(bytes)
            });
            copy_file_with_progress::<InstallError>(&from, &to, CopyOptions { on_progress: Some(on_progress), ..CopyOptions::default() }).await?;
            fsx::utimes_like(&to, &st).await?;
        }
        Ok(())
    })
}

/// `fs.promises.rename` as a test hook (fails with EXDEV between drives).
pub type RenameFn = dyn Fn(String, String) -> BoxFuture<'static, InstallResult<()>> + Send + Sync;

/// `moveEntries`' argument.
pub struct MoveEntries<'a, 'p> {
    pub from: &'a str,
    pub to: &'a str,
    pub names: &'a [&'a str],
    pub on_progress: Option<&'a mut ByteProgress<'p>>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// Test hook: fails with EXDEV between drives. `None`: `fs.promises.rename`.
    pub rename: Option<&'a RenameFn>,
}

impl<'a, 'p> MoveEntries<'a, 'p> {
    pub fn new(from: &'a str, to: &'a str, names: &'a [&'a str]) -> Self {
        Self { from, to, names, on_progress: None, log: None, rename: None }
    }
}

/// `{ renamed, copied }`.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
pub struct MovedEntries {
    pub renamed: Vec<String>,
    pub copied: Vec<String>,
}

/// Moves the entries `names` of `from` (those that are there) into `to`: renamed where both are on
/// one drive (instant), else copied with byte progress. On failure everything already moved is put
/// back and the copies are removed, so `from` is whole again. The sources of copied entries stay
/// for the caller to remove once the new folder is in use.
pub async fn move_entries(opts: MoveEntries<'_, '_>) -> InstallResult<MovedEntries> {
    let MoveEntries { from, to, names, mut on_progress, log, rename } = opts;
    let log = |message: String| {
        if let Some(log) = log {
            log(message);
        }
    };
    let present: Vec<String> = entries(from).await?.unwrap_or_default().into_iter().filter(|name| names.contains(&name.as_str())).collect();
    fsx::mkdir_p(to).await?;

    let mut renamed: Vec<String> = Vec::new();
    let mut copied: Vec<String> = Vec::new();
    let mut to_copy: Vec<String> = Vec::new();
    let attempt: InstallResult<()> = async {
        for name in &present {
            let (a, b) = (node_path::join(&[from, name]), node_path::join(&[to, name]));
            let moved = match rename {
                Some(rename) => rename(a, b).await,
                None => fsx::rename(&a, &b).await,
            };
            match moved {
                Ok(()) => renamed.push(name.clone()),
                Err(err) if err.code() == "EXDEV" => to_copy.push(name.clone()),
                Err(err) => return Err(err),
            }
        }
        if !to_copy.is_empty() {
            let mut total = 0.0;
            for name in &to_copy {
                total += tree_size(node_path::join(&[from, name])).await?;
            }
            let mut done: f64 = 0.0;
            if let Some(report) = on_progress.as_mut() {
                report(0, total as u64)?;
            }
            for name in &to_copy {
                copied.push(name.clone());
                let mut on_bytes = |bytes: f64| -> InstallResult<()> {
                    done = f64::min(total, done + bytes);
                    match on_progress.as_mut() {
                        Some(report) => report(done as u64, total as u64),
                        None => Ok(()),
                    }
                };
                copy_tree(node_path::join(&[from, name]), node_path::join(&[to, name]), &mut on_bytes).await?;
            }
            if let Some(report) = on_progress.as_mut() {
                report(total as u64, total as u64)?;
            }
        }
        Ok(())
    }
    .await;
    if let Err(err) = attempt {
        log(format!("Moving {from} to {to} failed ({}); putting it back", err.message));
        for name in &copied {
            let _ = fsx::rm_rf(&node_path::join(&[to, name])).await;
        }
        for name in &renamed {
            if let Err(e) = fsx::rename(&node_path::join(&[to, name]), &node_path::join(&[from, name])).await {
                log(format!("Could not put {name} back into {from}: {}", e.message));
            }
        }
        return Err(err);
    }
    Ok(MovedEntries { renamed, copied })
}

/// `moveGameFiles`' argument.
pub struct MoveGameFiles<'a, 'p> {
    pub from: &'a str,
    pub to: &'a str,
    pub on_progress: Option<&'a mut ByteProgress<'p>>,
    pub log: Option<&'a (dyn Fn(String) + Send + Sync)>,
    /// Test hook: fails with EXDEV between drives.
    pub rename: Option<&'a RenameFn>,
}

impl<'a, 'p> MoveGameFiles<'a, 'p> {
    pub fn new(from: &'a str, to: &'a str) -> Self {
        Self { from, to, on_progress: None, log: None, rename: None }
    }
}

/// Moves the game data entries (`game_data_entries`) of `from` into `to` (`move_entries`). The
/// sources of copied entries stay until the caller removes the old folder (`remove_game_files`),
/// once the new one is in use.
pub async fn move_game_files(opts: MoveGameFiles<'_, '_>) -> InstallResult<MovedEntries> {
    let MoveGameFiles { from, to, on_progress, log, rename } = opts;
    let sd_before = stat_sd_source(&sd_card_of(from)).await;
    let names = game_data_entries();
    let moved = move_entries(MoveEntries { from, to, names: &names, on_progress, log, rename }).await?;

    if let Some(sd_before) = &sd_before {
        if relocate_patched_sd_source(&patched_sd_card_folder(to), sd_before, &sd_card_of(to)).await? {
            if let Some(log) = log {
                log("The patched SD card now refers to the moved card".to_owned());
            }
        }
    }
    if let Some(log) = log {
        let mut line = format!("Game files moved from {from} to {to}");
        if !moved.renamed.is_empty() {
            line.push_str(&format!("; renamed: {}", moved.renamed.join(", ")));
        }
        if !moved.copied.is_empty() {
            line.push_str(&format!("; copied: {}", moved.copied.join(", ")));
        }
        log(line);
    }
    Ok(moved)
}

/// Removes the launcher's files from an old netplay folder: the game data entries, the Dolphin
/// build its manifest lists, old builds moved aside, and the folder itself if nothing else is left
/// in it (it may be a folder the player also uses for other things).
pub async fn remove_game_files(dir: &str) -> InstallResult<()> {
    let manifest = read_dolphin_manifest(dir).await;
    let mut names: Vec<String> = game_data_entries().into_iter().map(str::to_owned).collect();
    names.extend(manifest.map(|m| m.entries).unwrap_or_default());
    names.push(DOLPHIN_MANIFEST_NAME.to_owned());
    names.push(OLD_DOLPHIN_DIR.to_owned());
    for name in &names {
        if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
            continue;
        }
        ppo_common::remove_tree::remove_tree_node(node_path::join(&[dir, name])).await?;
    }
    let left = entries(dir).await?;
    if left.is_some_and(|left| left.is_empty()) {
        let _ = fsx::rmdir(dir).await;
    }
    Ok(())
}
