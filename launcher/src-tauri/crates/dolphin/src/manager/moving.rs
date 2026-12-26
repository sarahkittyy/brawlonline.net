//! The game files and the Brawl Online folder: their moves, and the checks and question they ask.

use super::{deferred, error_message, error_text, settings_error, DolphinManager, ManagerResult, MessageBoxOptions, LOG};
use ppo_common::file_exists::file_exists;
use ppo_common::fs_stat::PathStat as _;
use ppo_common::is_subdirectory::is_subdirectory;
use ppo_common::node_path;
use ppo_common::product::PRODUCT_NAME;
use ppo_common::remove_tree::remove_tree_node as remove_tree;
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase};
use ppo_dolphin_install::disk_space::{disk_place, free_disk_bytes_now};
use ppo_dolphin_install::main_folder::{
    choose_main_folder, first_start_main_folder, is_own_replay_folder, same_path, try_rebase_settings, FirstStart, FolderMove, RebaseSettingsInput,
    MAIN_FOLDER_GAME_FILES, MAIN_FOLDER_REPLAYS,
};
use ppo_dolphin_install::move_game_files::{
    check_game_files_target, choose_game_files_target, game_files_move_error, is_in_install_folder, move_entries, move_game_files,
    remove_game_files, GameFilesTarget, GameFilesTargetKind, MoveEntries, MoveGameFiles,
};
use ppo_dolphin_install::paths::default_netplay_folder;
use ppo_dolphin_install::InstallResult;
use ppo_settings::types::SettingUpdate;
use serde::Serialize;

/// `GameFilesMoveResult["action"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GameFilesMoveAction {
    Moved,
    Adopted,
    Cancelled,
}

/// `GameFilesMoveResult`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFilesMoveResult {
    pub action: GameFilesMoveAction,
    /// The netplay folder now in use.
    pub folder: String,
    /// The old folder, when some of its files could not be deleted.
    pub left_behind: Option<String>,
}

/// `MainFolderMoveResult["gameFiles"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MainFolderGameFiles {
    Moved,
    Adopted,
    Same,
}

/// `MainFolderMoveResult["replays"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MainFolderReplays {
    Moved,
    Kept,
    Failed,
}

/// A Brawl Online folder move (`moveMainFolder` gives `None` when cancelled). `game_files`: moved, the copy there
/// taken, or already there. `replays`: moved, kept (a folder the player chose, or already there) or failed
/// to move (`replays_error`: they stay where they were). `left_behind`: old folders some of whose
/// files could not be deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainFolderMoveResult {
    pub folder: String,
    pub game_files: MainFolderGameFiles,
    pub replays: MainFolderReplays,
    pub replays_error: Option<String>,
    pub left_behind: Vec<String>,
}

/// Sets `movingGameFiles` back when the move ends, also when the caller
/// gives up on it.
struct MovingFlag(DolphinManager);

impl Drop for MovingFlag {
    fn drop(&mut self) {
        self.0.state().moving_game_files = false;
    }
}

/// Whether `file` is inside the folder `root` (not `root` itself).
#[allow(dead_code)]
pub(crate) fn is_inside(root: &str, file: &str) -> bool {
    let rel = node_path::relative(&node_path::resolve(&[root]), &node_path::resolve(&[file]));
    !rel.is_empty() && !rel.starts_with("..") && !node_path::is_absolute(&rel)
}

/// A file's identity on its drive (hard links of one file share it); `None` when there is no file.
/// `${dev}:${ino}` of Node's `stat` (on Windows the volume's serial number and the file's index).
#[allow(dead_code)]
pub(crate) async fn file_id(file: &str) -> Option<String> {
    let file = file.to_owned();
    tokio::task::spawn_blocking(move || file_id_now(&file)).await.ok().flatten()
}

#[cfg(windows)]
fn file_id_now(file: &str) -> Option<String> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    // (libuv opens it so for its stat: attributes only, shared every way, folders too.)
    let handle = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(file)
        .ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle() as _, &mut info) } == 0 {
        return None;
    }
    let ino = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    (ino != 0).then(|| format!("{}:{}", info.dwVolumeSerialNumber, ino))
}

#[cfg(unix)]
fn file_id_now(file: &str) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(file).ok()?;
    (meta.ino() != 0).then(|| format!("{}:{}", meta.dev(), meta.ino()))
}

/// `stat(file)`'s `size` and `nlink` (the names the file has); `None` when there is no file.
pub(crate) async fn size_and_links(file: &str) -> Option<(u64, u64)> {
    let file = file.to_owned();
    tokio::task::spawn_blocking(move || size_and_links_now(&file)).await.ok().flatten()
}

#[cfg(windows)]
fn size_and_links_now(file: &str) -> Option<(u64, u64)> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let handle = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(file)
        .ok()?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(handle.as_raw_handle() as _, &mut info) } == 0 {
        return None;
    }
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    Some((size, u64::from(info.nNumberOfLinks)))
}

#[cfg(unix)]
fn size_and_links_now(file: &str) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.size(), meta.nlink()))
}

/// `readdir(dir).catch(() => [])`: the names in `dir` in the system's order.
async fn read_names(dir: &str) -> Vec<String> {
    let dir = dir.to_owned();
    tokio::task::spawn_blocking(move || {
        std::fs::read_dir(&dir)
            .map(|entries| entries.filter_map(|entry| entry.ok()).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// `rmdir(dir).catch(() => undefined)`.
async fn rmdir_quietly(dir: &str) {
    let _ = ppo_common::node_fs::rmdir_path(dir).await;
}

/// Moving back to `<userData>/netplay`: files left there (the launcher's own) are replaced.
async fn default_game_files_target(default_folder: &str, current: &str) -> InstallResult<GameFilesTarget> {
    if node_path::relative(default_folder, current).is_empty() {
        return Err(game_files_move_error(format!("The game files are already in {default_folder}.")));
    }
    if file_exists(node_path::join(&[default_folder, "User"])).await {
        return Ok(GameFilesTarget { folder: default_folder.to_owned(), kind: GameFilesTargetKind::Adopt });
    }
    remove_game_files(default_folder).await?;
    Ok(GameFilesTarget { folder: default_folder.to_owned(), kind: GameFilesTargetKind::Move })
}

impl DolphinManager {
    async fn confirm_adopt_game_files(&self, folder: &str, current: &str) -> bool {
        // On the launcher's window even when it is not focused, never a free-floating box over a game.
        let options = MessageBoxOptions {
            kind: "question".to_owned(),
            buttons: vec!["Use these files".to_owned(), "Cancel".to_owned()],
            default_id: 0,
            cancel_id: 1,
            title: None,
            message: format!("{folder} already has game files."),
            detail: format!("Use them? The game files in {current} are deleted."),
            on_window: true,
        };
        self.0.host.show_message_box(options).await == 0
    }

    /// Sets `movingGameFiles`, or refuses when a move runs.
    fn start_moving(&self) -> ManagerResult<MovingFlag> {
        let mut state = self.state();
        if state.moving_game_files {
            return Err(game_files_move_error("The game files are already being moved."));
        }
        state.moving_game_files = true;
        Ok(MovingFlag(self.clone()))
    }

    /// Settings > Dolphin's game files folder: moves the netplay folder to the folder the player
    /// picked (`None`: back to `<userData>/netplay`), see ppo-dolphin-install's move_game_files, with the Play button
    /// showing the progress. A folder that already holds game files (a copy the player made) is used
    /// as it is once the player agrees. The old files are deleted afterwards and the bundled Dolphin
    /// is installed into the new folder.
    pub async fn move_game_files(&self, picked: Option<&str>) -> ManagerResult<GameFilesMoveResult> {
        let _moving = self.start_moving()?;
        self.move_game_files_now(picked).await
    }

    async fn move_game_files_now(&self, picked: Option<&str>) -> ManagerResult<GameFilesMoveResult> {
        self.assert_can_move_game_files()?;
        let from = self.netplay_folder();
        let default_folder = default_netplay_folder(&self.user_data());
        let target = match picked {
            None => default_game_files_target(&default_folder, &from).await?,
            Some(picked) => choose_game_files_target(picked, &from, PRODUCT_NAME, self.launcher_install_folder().as_deref()).await?,
        };
        if target.kind == GameFilesTargetKind::Adopt && !self.confirm_adopt_game_files(&target.folder, &from).await {
            return Ok(GameFilesMoveResult { action: GameFilesMoveAction::Cancelled, folder: from, left_behind: None });
        }
        // The bundled Dolphin's install must not write into the old folder while it is moved.
        self.bundled_dolphin_ready().await;

        self.on_start(DolphinLaunchType::Netplay);
        if let Err(err) = self.relocate_game_files(&from, &target).await {
            self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
            return Err(err);
        }
        let left_behind = self.finish_game_files_move(&from).await;
        let action = if target.kind == GameFilesTargetKind::Move { GameFilesMoveAction::Moved } else { GameFilesMoveAction::Adopted };
        Ok(GameFilesMoveResult { action, folder: target.folder, left_behind })
    }

    fn assert_can_move_game_files(&self) -> ManagerResult<()> {
        let state = self.state();
        if state.netplay_dolphin_instance.is_some() || state.playback_count() > 0 {
            return Err(game_files_move_error("Close Dolphin first."));
        }
        if state.project_plus_install.is_some() || state.mod_boot_install.is_some() {
            return Err(game_files_move_error("Wait for the Project+ download to finish first."));
        }
        Ok(())
    }

    /// Moves the game files from `from` into `target` (or takes the ones there) and points the
    /// settings at them: the game files folder, and paths that were inside the old folder (Dolphin's
    /// own replay folder is in its User folder). The old folder's files are still there.
    async fn relocate_game_files(&self, from: &str, target: &GameFilesTarget) -> ManagerResult<()> {
        if target.kind == GameFilesTargetKind::Move {
            let weak = self.weak();
            let mut on_progress = move |current: u64, total: u64| {
                if let Some(manager) = DolphinManager::from_weak(&weak) {
                    manager.on_progress(DolphinLaunchType::Netplay, current as f64, total as f64, Some(DolphinSetupPhase::MoveGameFiles));
                }
                Ok(())
            };
            let log = |message: String| LOG.info(message);
            move_game_files(MoveGameFiles {
                on_progress: Some(&mut on_progress),
                log: Some(&log),
                ..MoveGameFiles::new(from, &target.folder)
            })
            .await?;
        } else {
            LOG.info(format!("Using the game files already in {}; deleting the ones in {from}", target.folder));
        }
        let default_folder = default_netplay_folder(&self.user_data());
        let is_default = node_path::relative(&target.folder, &default_folder).is_empty();
        self.0
            .settings
            .update_setting("gameFilesFolder", if is_default { None } else { Some(target.folder.clone()) })
            .await
            .map_err(settings_error)?;
        self.rebase_paths(FolderMove { from: from.to_owned(), to: target.folder.clone() }).await?;

        // An executable set to the old folder is gone, and one set to the new folder is the default now.
        let settings = self.0.settings.get().settings;
        let in_moved_folder =
            |p: &Option<String>| p.as_deref().is_some_and(|p| [from, target.folder.as_str()].iter().any(|dir| is_subdirectory(dir, p)));
        if in_moved_folder(&settings.netplay_dolphin_path) {
            self.0.settings.update_setting("netplayDolphinPath", Option::<String>::None).await.map_err(settings_error)?;
        }
        if in_moved_folder(&settings.playback_dolphin_path) {
            self.0.settings.update_setting("playbackDolphinPath", Option::<String>::None).await.map_err(settings_error)?;
        }
        Ok(())
    }

    /// Deletes the old game files and installs the bundled Dolphin into the new folder. The old folder when some files stayed.
    async fn finish_game_files_move(&self, from: &str) -> Option<String> {
        let mut left_behind = None;
        if let Err(err) = remove_game_files(from).await {
            left_behind = Some(from.to_owned());
            LOG.warn(format!("Could not delete the old game files in {from}: {}", error_message(&err)));
        }

        self.state().bundled_install = None;
        for dolphin_type in [DolphinLaunchType::Netplay, DolphinLaunchType::Playback] {
            let install = self.install_dolphin_boxed(dolphin_type);
            crate::instance::start_now(async move {
                if let Err(err) = install.await {
                    LOG.error(error_text(&err));
                }
            });
        }
        left_behind
    }

    /// `installDolphin` as a boxed future: the set-up can move the game files (out of the install
    /// folder), and a move starts the set-up again.
    fn install_dolphin_boxed(&self, dolphin_type: DolphinLaunchType) -> futures::future::BoxFuture<'static, ManagerResult<()>> {
        let manager = self.clone();
        Box::pin(async move { manager.install_dolphin(dolphin_type).await })
    }

    /// Points the settings and the replay database (setReplayPathRebaser) at `move.to` for what was in `move.from`.
    async fn rebase_paths(&self, folder_move: FolderMove) -> ManagerResult<()> {
        let updates = {
            let settings = self.0.settings.get().settings;
            // (A manual clip that is null or has no text path fails with a TypeError:
            // the move fails there, or the replays stay where they were.)
            try_rebase_settings(RebaseSettingsInput::from(&settings), std::slice::from_ref(&folder_move))?
        };
        if !updates.is_empty() {
            let keys: Vec<&str> = updates.iter().map(|u| u.key.as_str()).collect();
            LOG.info(format!("Settings with paths in {} now point to {}: {}", folder_move.from, folder_move.to, keys.join(", ")));
            self.0.settings.update_settings(updates).await.map_err(settings_error)?;
        }
        let rebaser = self.state().replay_path_rebaser.clone();
        if let Some(rebaser) = rebaser {
            if let Err(err) = rebaser(folder_move).await {
                LOG.warn(format!("Could not update the replay database: {}", error_message(&err)));
            }
        }
        Ok(())
    }

    /// The replay database's paths (ppo-replays): rows of files in a moved folder get its new path.
    pub fn set_replay_path_rebaser(&self, rebase: super::ReplayPathRebaserFn) {
        self.state().replay_path_rebaser = Some(rebase);
    }

    /// Settings > Dolphin's Brawl Online folder (main_folder): moves the game files into
    /// `<folder>/Game Files` and the launcher's own replay folder (with its Highlights clips and
    /// Spectated games; a replay folder the player chose stays) into `<folder>/Replays`, then
    /// remembers the folder. Everything is checked before anything moves. When the replays fail to
    /// move after the game files did, they stay where they were (`replays_error`).
    pub async fn move_main_folder(&self, picked: &str) -> ManagerResult<Option<MainFolderMoveResult>> {
        self.move_main_folder_value(Ok(picked.to_owned())).await
    }

    /// `moveMainFolder(picked)` given whatever the page sent: `Err` is what Node's path functions throw for a value
    /// that is no text, thrown where chooseMainFolder meets it (after the checks that come before).
    pub async fn move_main_folder_value(&self, picked: ManagerResult<String>) -> ManagerResult<Option<MainFolderMoveResult>> {
        let _moving = self.start_moving()?;
        self.move_main_folder_now(picked).await
    }

    async fn move_main_folder_now(&self, picked: ManagerResult<String>) -> ManagerResult<Option<MainFolderMoveResult>> {
        self.assert_can_move_game_files()?;
        if self.state().rendering() {
            return Err(game_files_move_error("Wait for the videos being rendered to finish first."));
        }
        let settings = self.0.settings.get().settings;
        let old_main_folder = settings.main_folder.clone();
        let install_folder = self.launcher_install_folder();
        let root = choose_main_folder(&picked?, PRODUCT_NAME).await?;
        if is_in_install_folder(&root, install_folder.as_deref()) {
            return Err(game_files_move_error(format!(
                "{root} is inside the launcher's install folder ({}), which every launcher update deletes. Choose a folder outside it.",
                install_folder.as_deref().unwrap_or("null")
            )));
        }

        let game_from = self.netplay_folder();
        let game_to = node_path::join(&[&root, MAIN_FOLDER_GAME_FILES]);
        let mut game_target: Option<GameFilesTarget> = None;
        if !same_path(&game_from, &game_to) {
            game_target = check_game_files_target(&game_to, &game_from, install_folder.as_deref()).await?;
            if game_target.is_none() {
                return Err(game_files_move_error(format!("{game_to} already exists and is not empty.")));
            }
        }

        let replays_from = settings.root_slp_path.clone();
        let replays_to = node_path::join(&[&root, MAIN_FOLDER_REPLAYS]);
        let mut replays_move: Option<FolderMove> = None;
        let default_root_slp_path = self.0.settings.defaults().settings.root_slp_path.clone();
        if is_own_replay_folder(&replays_from, &default_root_slp_path, old_main_folder.as_deref()) && !same_path(&replays_from, &replays_to) {
            if same_path(&replays_from, &root) || is_subdirectory(&replays_from, &root) {
                return Err(game_files_move_error(format!("Choose a folder outside {replays_from}: your replays are there.")));
            }
            if !read_names(&replays_to).await.is_empty() {
                return Err(game_files_move_error(format!("{replays_to} already exists and is not empty.")));
            }
            replays_move = Some(FolderMove { from: replays_from.clone(), to: replays_to.clone() });
        }

        if game_target.is_none() && replays_move.is_none() {
            if old_main_folder.as_deref().is_some_and(|old| same_path(old, &root)) {
                return Err(game_files_move_error(format!("Everything is already in {root}.")));
            }
            self.0.settings.update_setting("mainFolder", &root).await.map_err(settings_error)?;
            return Ok(Some(MainFolderMoveResult {
                folder: root,
                game_files: MainFolderGameFiles::Same,
                replays: MainFolderReplays::Kept,
                replays_error: None,
                left_behind: Vec::new(),
            }));
        }
        if let Some(target) = &game_target {
            if target.kind == GameFilesTargetKind::Adopt && !self.confirm_adopt_game_files(&target.folder, &game_from).await {
                return Ok(None);
            }
        }
        LOG.info(format!(
            "Moving to the Brawl Online folder {root}: game files {}, replays {}",
            if game_target.is_some() { format!("from {game_from}") } else { "already there".to_owned() },
            if replays_move.is_some() { format!("from {replays_from}") } else { format!("stay in {replays_from}") },
        ));
        // The bundled Dolphin's install must not write into the old folder while it is moved.
        self.bundled_dolphin_ready().await;

        self.on_start(DolphinLaunchType::Netplay);
        if let Some(target) = &game_target {
            if let Err(err) = self.relocate_game_files(&game_from, target).await {
                self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
                return Err(err);
            }
        }

        let mut left_behind: Vec<String> = Vec::new();
        let mut replays_error: Option<String> = None;
        if let Some(replays_move) = &replays_move {
            if let Err(err) = self.move_replays(replays_move, &mut left_behind).await {
                let message = error_message(&err);
                LOG.warn(format!("The replays stay in {}: {message}", replays_move.from));
                replays_error = Some(message);
            }
        }

        if game_target.is_some() {
            if let Some(left) = self.finish_game_files_move(&game_from).await {
                left_behind.push(left);
            }
        } else {
            self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        }
        if game_target.is_none() {
            if let Some(replays_error) = &replays_error {
                return Err(game_files_move_error(format!("The replays could not be moved: {replays_error}")));
            }
        }
        self.0.settings.update_setting("mainFolder", &root).await.map_err(settings_error)?;
        // The old Brawl Online folder, if nothing is left in it.
        if let Some(old) = old_main_folder.as_deref() {
            if !same_path(old, &root) {
                rmdir_quietly(old).await;
            }
        }
        Ok(Some(MainFolderMoveResult {
            folder: root,
            game_files: match &game_target {
                None => MainFolderGameFiles::Same,
                Some(target) if target.kind == GameFilesTargetKind::Move => MainFolderGameFiles::Moved,
                Some(_) => MainFolderGameFiles::Adopted,
            },
            replays: match (&replays_move, &replays_error) {
                (None, _) => MainFolderReplays::Kept,
                (Some(_), Some(_)) => MainFolderReplays::Failed,
                (Some(_), None) => MainFolderReplays::Moved,
            },
            replays_error,
            left_behind,
        }))
    }

    /// The `try` around the replays' move in `_moveMainFolder`: what it throws leaves them where they were.
    async fn move_replays(&self, replays_move: &FolderMove, left_behind: &mut Vec<String>) -> ManagerResult<()> {
        let names = read_names(&replays_move.from).await;
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let weak = self.weak();
        let mut on_progress = move |current: u64, total: u64| {
            if let Some(manager) = DolphinManager::from_weak(&weak) {
                manager.on_progress(DolphinLaunchType::Netplay, current as f64, total as f64, Some(DolphinSetupPhase::MoveGameFiles));
            }
            Ok(())
        };
        let log = |message: String| LOG.info(message);
        let moved = move_entries(MoveEntries {
            on_progress: Some(&mut on_progress),
            log: Some(&log),
            ..MoveEntries::new(&replays_move.from, &replays_move.to, &names)
        })
        .await?;
        // (The database first: the replay browser reads the new folder as soon as it is the setting.)
        self.rebase_paths(replays_move.clone()).await?;
        self.0.settings.update_setting("rootSlpPath", &replays_move.to).await.map_err(settings_error)?;
        LOG.info(format!("Replays moved from {} to {}", replays_move.from, replays_move.to));
        let removed: Result<(), ppo_common::node_error::NodeError> = async {
            for name in &moved.copied {
                remove_tree(node_path::join(&[&replays_move.from, name])).await?;
            }
            rmdir_quietly(&replays_move.from).await;
            Ok(())
        }
        .await;
        if let Err(err) = removed {
            left_behind.push(replays_move.from.clone());
            // (`${err}` of an Error: its name and message.)
            LOG.warn(format!("Could not delete the old replays in {}: Error: {}", replays_move.from, err.message));
        }
        Ok(())
    }

    /// A new install whose launcher the player put on another drive starts with its Brawl Online folder
    /// there (main_folder's `first_start_main_folder`, bug report #1075), not on the profile's drive.
    /// Before anything reads the folders. Replays already in the default folder stay there.
    pub fn choose_first_start_folder(&self) {
        let user_data = self.user_data();
        let settings = self.0.settings.get().settings;
        if self.0.app.platform != ppo_core::Platform::Windows
            || !self.0.settings.fresh_install()
            || settings.main_folder.is_some()
            || settings.game_files_folder.is_some()
            || std::path::Path::new(&node_path::join(&[&default_netplay_folder(&user_data), "User"])).fs_exists()
        {
            return;
        }
        let Some(folder) = first_start_main_folder(&FirstStart {
            install_folder: self.launcher_install_folder().as_deref(),
            user_data: &user_data,
            drive_of: &|dir| disk_place(dir, ppo_core::Platform::Windows),
            free_bytes: &free_disk_bytes_now,
        }) else {
            return;
        };
        self.use_first_start_folder(&folder);
    }

    fn use_first_start_folder(&self, folder: &str) {
        let replays = self.0.settings.get().settings.root_slp_path;
        let mut updates = vec![
            SettingUpdate::new("mainFolder", folder),
            SettingUpdate::new("gameFilesFolder", node_path::join(&[folder, MAIN_FOLDER_GAME_FILES])),
        ];
        let has_replays = std::fs::read_dir(&replays).is_ok_and(|mut entries| entries.next().is_some());
        if !has_replays {
            updates.push(SettingUpdate::new("rootSlpPath", node_path::join(&[folder, MAIN_FOLDER_REPLAYS])));
        }
        LOG.warn(format!("New install on another drive than the profile's: the Brawl Online folder is {folder}"));
        // (In use at once; the Settings file is saved behind it.)
        drop(self.0.settings.update_settings(updates));
    }

    /// Game files moved into the launcher's install folder (before Settings refused it) are deleted
    /// by every launcher update: the User folder with the player's Dolphin settings, hotkeys,
    /// controller settings and custom textures, and the SD card (LUCA#19, bug report #42 and
    /// 2026-10-19: the launcher in `D:\Emulation\...\Brawl Online`, the game files moved to its
    /// `netplay` folder for the second SSD's space). At start-up they are moved next to the install
    /// folder, on the same drive (`<parent>\Brawl Online Game Files`), else to `<userData>/netplay`
    /// (or `<userData>/game-files` when that already has game files of its own). True if they were
    /// moved; when no move works they stay where they are for this run.
    pub(crate) async fn move_game_files_out_of_install_folder(&self) -> bool {
        let running = self.state().install_folder_rescue.clone();
        if let Some(running) = running {
            return running.await;
        }
        let weak = self.weak();
        let task = deferred(async move {
            let Some(manager) = DolphinManager::from_weak(&weak) else {
                return false;
            };
            let moved = manager.rescue_game_files().await;
            manager.state().install_folder_rescue = None;
            moved
        });
        let running = {
            let mut state = self.state();
            let running = state.install_folder_rescue.clone();
            if running.is_none() {
                state.install_folder_rescue = Some(task.promise.clone());
            }
            running
        };
        if let Some(running) = running {
            return running.await;
        }
        let promise = task.promise.clone();
        task.start();
        promise.await
    }

    async fn rescue_game_files(&self) -> bool {
        let install_folder = self.launcher_install_folder();
        let user_data = self.user_data();
        let fallback = if file_exists(node_path::join(&[&default_netplay_folder(&user_data), "User"])).await {
            Some(node_path::join(&[&user_data, "game-files"]))
        } else {
            None
        };
        let mut targets: Vec<Option<String>> = Vec::new();
        if let Some(install) = &install_folder {
            targets.push(Some(node_path::join(&[&node_path::dirname(install), &format!("{PRODUCT_NAME} Game Files")])));
        }
        targets.push(fallback);
        for picked in targets {
            LOG.warn(format!(
                "The game files ({}) are inside the launcher's install folder ({}), which every update deletes: moving them to {}",
                self.netplay_folder(),
                install_folder.as_deref().unwrap_or("null"),
                picked.clone().unwrap_or_else(|| default_netplay_folder(&user_data)),
            ));
            match self.move_game_files(picked.as_deref()).await {
                Ok(result) => return result.action != GameFilesMoveAction::Cancelled,
                Err(err) => LOG.error(format!("Could not move the game files out of the install folder: {}", error_text(&err))),
            }
        }
        false
    }
}
