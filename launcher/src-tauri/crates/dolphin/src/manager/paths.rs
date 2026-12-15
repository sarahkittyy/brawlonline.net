//! Folders, installations, the set-up and the version checks (manager.ts `netplayUserFolder` ..
//! `installDolphin`, `ensureNetplayUserFolder`, `_withProgress`, the version cache,
//! `_assertBrawlOnlineDolphin`, `_otherReleaseBundledDolphin`, `_launcherInstallFolder`,
//! `_gameFilesInInstallFolder`, `_assertNotMoving`).

use super::{deferred, error_text, DolphinManager, ManagerResult, LOG};
use ppo_common::node_path;
use ppo_common::product::DOLPHIN_ONLINE_DIR;
use ppo_dolphin_base::brawl_online_build::{
    is_brawl_online_dolphin_version, is_older_release_dolphin, not_brawl_online_dolphin_message, older_release_dolphin_message,
};
use ppo_dolphin_base::dolphin_tool::dolphin_tool_next_to;
use ppo_dolphin_base::setup_progress::{run_with_progress, OnProgress, ProgressEvents};
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase, DolphinTypeValue};
use ppo_dolphin_install::bundled_dolphin::{
    bundled_dolphin_source, is_other_release_dolphin, other_release_dolphin_message, BundledDolphinSourceCtx, DOLPHIN_MANIFEST_NAME,
};
use ppo_dolphin_install::disk_space::as_disk_space_error;
use ppo_dolphin_install::fetch_latest_version::fetch_latest_version;
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::move_game_files::is_in_install_folder;
use ppo_dolphin_install::paths::{default_dolphin_executable, default_user_template, launch_type_folder, launcher_install_folder, netplay_folder, DolphinPathEnv};
use ppo_dolphin_install::InstallError;
use std::future::Future;
use std::sync::Arc;

impl DolphinManager {
    /// The netplay User folder (its `Config` has the controller settings).
    pub fn netplay_user_folder(&self) -> String {
        self.get_installation(DolphinLaunchType::Netplay).user_folder().to_owned()
    }

    /// The netplay User folder's online folder (`user.json`, the room hand-off files).
    pub fn netplay_online_dir(&self) -> String {
        node_path::join(&[self.get_installation(DolphinLaunchType::Netplay).user_folder(), DOLPHIN_ONLINE_DIR])
    }

    /// The netplay folder: the bundled Dolphin, its User folder, P+'s files (paths.ts).
    pub fn netplay_folder(&self) -> String {
        netplay_folder(&self.user_data(), self.0.settings.get().settings.game_files_folder.as_deref())
    }

    /// `_pathEnv()`, given to `f` (its values are borrowed).
    pub(crate) fn with_path_env<T>(&self, f: impl FnOnce(&DolphinPathEnv<'_>) -> T) -> T {
        let host = self.0.host.clone();
        let env = move |name: &str| host.env(name);
        let cwd = self.0.app.paths.cwd.to_string_lossy().into_owned();
        let netplay_folder = self.netplay_folder();
        f(&DolphinPathEnv {
            env: &env,
            is_development: !self.0.app.packaged,
            dev_repo_root: &cwd,
            netplay_folder: &netplay_folder,
            platform: None,
        })
    }

    /// The configured executable, or the default for this machine.
    pub fn get_dolphin_executable_path(&self, launch_type: DolphinLaunchType) -> String {
        self.0
            .settings
            .get_dolphin_path(launch_type)
            .unwrap_or_else(|| self.with_path_env(|env| default_dolphin_executable(launch_type, env)))
    }

    /// DolphinTool: the bundled Dolphin's, also when Settings name another Dolphin. Another build's
    /// folder may have none (bug report #158: a mod's own Dolphin, so adding a game failed with
    /// "spawn ...DolphinTool.exe ENOENT"), or one without our commands (gamedata, sdhash).
    pub fn dolphin_tool_path(&self) -> String {
        dolphin_tool_next_to(&self.with_path_env(|env| default_dolphin_executable(DolphinLaunchType::Netplay, env)))
    }

    /// `getDolphinExecutablePath(type)` where `None` is a `dolphinType` the page sent that is neither
    /// (setup.ts passes it on): Settings' `getDolphinPath` answers nothing for it (its switch has no
    /// case), so it is the default executable, whatever Settings name.
    pub fn get_dolphin_executable_path_of(&self, launch_type: Option<DolphinLaunchType>) -> String {
        match launch_type {
            Some(launch_type) => self.get_dolphin_executable_path(launch_type),
            None => self.with_path_env(|env| default_dolphin_executable(DolphinLaunchType::Playback, env)),
        }
    }

    /// `getInstallation(type)` where `None` is a `dolphinType` that is neither: not netplay, so no
    /// template and `<userData>/playback` (`launchTypeFolder` answers "playback" for any other type),
    /// with the default executable (see [`Self::get_dolphin_executable_path_of`]).
    pub fn get_installation_of(&self, launch_type: Option<DolphinLaunchType>) -> LocalDolphinInstallation {
        let Some(launch_type) = launch_type else {
            let exe_path = self.get_dolphin_executable_path_of(None);
            let portable = std::path::Path::new(&node_path::join(&[&node_path::dirname(&exe_path), "portable.txt"])).exists();
            let data_folder = node_path::join(&[&self.user_data(), launch_type_folder(DolphinLaunchType::Playback)]);
            return LocalDolphinInstallation::new(DolphinLaunchType::Playback, &exe_path, &data_folder, None, portable)
                .with_default_root_slp_path(self.0.settings.defaults().settings.root_slp_path.clone());
        };
        self.get_installation(launch_type)
    }

    pub fn get_installation(&self, launch_type: DolphinLaunchType) -> LocalDolphinInstallation {
        let exe_path = self.get_dolphin_executable_path(launch_type);
        let portable = std::path::Path::new(&node_path::join(&[&node_path::dirname(&exe_path), "portable.txt"])).exists();
        // Only the netplay User folder is seeded with P+'s files (2 GB SD card). Playback has
        // nothing to play until our replay format exists, so it gets a plain User folder.
        let template = if launch_type == DolphinLaunchType::Netplay { self.with_path_env(default_user_template) } else { None };
        let data_folder = if launch_type == DolphinLaunchType::Netplay {
            self.netplay_folder()
        } else {
            node_path::join(&[&self.user_data(), launch_type_folder(launch_type)])
        };
        LocalDolphinInstallation::new(launch_type, &exe_path, &data_folder, template.as_deref(), portable)
            .with_default_root_slp_path(self.0.settings.defaults().settings.root_slp_path.clone())
    }

    /// Slippi downloads or updates its Dolphin here. We check the configured build
    /// and prepare its User folder; the update channel hook is a stub for now.
    pub async fn install_dolphin(&self, dolphin_type: DolphinLaunchType) -> ManagerResult<()> {
        self.install_dolphin_of(dolphin_type.into()).await
    }

    /// `installDolphin(dolphinType)` with the `dolphinType` the page sent, whatever it is (setup.ts
    /// passes it on): a value that is neither Dolphin is set up as `getInstallation` takes it (the
    /// playback folder, the default executable), and the events carry the value.
    pub async fn install_dolphin_of(&self, dolphin_type: DolphinTypeValue) -> ManagerResult<()> {
        if let Some(hook) = self.hooks().install_dolphin {
            return hook(dolphin_type).await;
        }
        let known = dolphin_type.known();
        let use_beta = false;
        // (fetch_latest_version logs its own failure as the original's catch does.)
        let update = match known {
            Some(t) => fetch_latest_version(t, use_beta).await,
            None => {
                // fetch_latest_version.ts's one line, with the value as the page sent it.
                const FETCH_LOG: ppo_core::Scope = ppo_core::Scope::new("dolphin/fetchLatestVersion");
                FETCH_LOG.debug(format!(
                    "Dolphin update channel not configured (type={}, beta={use_beta}); skipping",
                    dolphin_type.js_string()
                ));
                None
            }
        };
        if let Some(update) = update {
            LOG.info(format!("Dolphin {} is available, but installing updates is not implemented yet", update.version));
        }

        if self.game_files_in_install_folder() && self.move_game_files_out_of_install_folder().await {
            // The move installs both Dolphins again in the new folder.
            return Ok(());
        }

        let dolphin_install = self.get_installation_of(known);
        let result: ManagerResult<()> = async {
            self.install_bundled_dolphin().await?;
            if dolphin_type == DolphinLaunchType::Netplay {
                self.ensure_netplay_user_folder().await?;
                // Switched to a mod (the logo's menu): only what a mod needs of P+'s files; P+'s card when it is switched back
                // (the page asks for this set-up again then), or when something of Project+'s own needs it. The same after the
                // player removed Project+ (Settings > Mod Versions): it comes back when something plays it (Play, a replay).
                if self.switched_to_mod() || self.project_plus_removed().await {
                    self.ensure_mod_boot_files(&dolphin_install).await?;
                } else {
                    self.ensure_project_plus_files(&dolphin_install).await?;
                }
            }
            dolphin_install.validate(&|| ()).await
        }
        .await;
        if let Err(err) = result {
            LOG.error(error_text(&err));
            // Still mark it as ready so Play shows the real error (missing executable) when pressed.
            self.on_complete(dolphin_type.clone(), None);
            return Err(as_disk_space_error(err, &self.netplay_folder(), "Dolphin's set-up", None, None).await);
        }

        if let Some(iso_path) = self.0.settings.get().settings.iso_path.filter(|iso| !iso.is_empty()) {
            let game_dir = node_path::dirname(&iso_path);
            dolphin_install.add_game_path(&game_dir).await?;
            if dolphin_type == DolphinLaunchType::Netplay {
                dolphin_install.set_default_iso(&iso_path).await?;
            }
        }

        // Ready as soon as the build is found. `--version` can take many seconds (our build
        // initialises Qt first), so report the version when it arrives, cached per executable.
        let exe_path = self.get_dolphin_executable_path_of(known);
        let cached = self.state().version_cache.get(&exe_path).cloned();
        self.on_complete(dolphin_type.clone(), cached);
        let weak = self.weak();
        let exe = exe_path.clone();
        let install = dolphin_install.clone();
        let new_probe = deferred(async move {
            let version = install.get_dolphin_version().await;
            if let Some(manager) = DolphinManager::from_weak(&weak) {
                let mut state = manager.state();
                state.version_probes.remove(&exe);
                if let Some(version) = version.as_ref().filter(|v| !v.is_empty()) {
                    state.version_cache.insert(exe.clone(), version.clone());
                }
            }
            version
        });
        let (probe, start) = {
            let mut state = self.state();
            if state.version_cache.contains_key(&exe_path) {
                (None, None)
            } else {
                // The netplay and playback set-ups share the executable, and its one `--version` run.
                match state.version_probes.get(&exe_path) {
                    Some(probe) => (Some(probe.clone()), None),
                    None => {
                        state.version_probes.insert(exe_path.clone(), new_probe.promise.clone());
                        (Some(new_probe.promise.clone()), Some(new_probe))
                    }
                }
            }
        };
        // (Started once it is kept, with the lock let go.)
        if let Some(start) = start {
            start.start();
        }
        if let Some(probe) = probe {
            let weak = self.weak();
            // `void probe.then(...)`
            tokio::spawn(async move {
                let version = probe.await;
                let Some(manager) = DolphinManager::from_weak(&weak) else {
                    return;
                };
                manager.on_complete(dolphin_type.clone(), version.clone());
                if dolphin_type == DolphinLaunchType::Netplay {
                    manager.other_release_bundled_dolphin(version.as_deref()).await;
                }
            });
        }
        Ok(())
    }

    /// The netplay User folder, seeded from the development template the first time (2 GB, with the
    /// Play button's progress). Start-up's theme extraction waits for the same seed.
    pub async fn ensure_netplay_user_folder(&self) -> ManagerResult<()> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let weak = self.weak();
        let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
        installation
            .ensure_user_folder(Some(Arc::new(move |current, total| {
                let Some(manager) = DolphinManager::from_weak(&weak) else {
                    return;
                };
                if !started.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    manager.on_start(DolphinLaunchType::Netplay);
                }
                manager.on_progress(DolphinLaunchType::Netplay, current as f64, total as f64, Some(DolphinSetupPhase::CopyUserFolder));
            })))
            .await
    }

    /// A step shown on the Play button from its first progress report until it ends (see runWithProgress).
    pub(crate) async fn with_progress<T, F, Fut>(&self, dolphin_type: DolphinLaunchType, phase: DolphinSetupPhase, step: F) -> T
    where
        F: FnOnce(OnProgress) -> Fut,
        Fut: Future<Output = T>,
    {
        let (start, progress, complete) = (self.clone(), self.clone(), self.clone());
        run_with_progress(
            step,
            ProgressEvents {
                start: Box::new(move || start.on_start(dolphin_type)),
                progress: Box::new(move |current, total| progress.on_progress(dolphin_type, current, total, Some(phase))),
                complete: Box::new(move || complete.on_complete(dolphin_type, complete.cached_version(dolphin_type))),
            },
        )
        .await
    }

    /// The version `--version` printed for this Dolphin, once it has (`None` before).
    pub fn cached_dolphin_version(&self, dolphin_type: DolphinLaunchType) -> Option<String> {
        self.cached_version(dolphin_type)
    }

    pub(crate) fn cached_version(&self, dolphin_type: DolphinLaunchType) -> Option<String> {
        let exe = self.get_dolphin_executable_path(dolphin_type);
        self.state().version_cache.get(&exe).cloned()
    }

    /// Refuses a Dolphin Settings name that is not Brawl Online's (Project+'s own, Slippi's, a mod's):
    /// it boots the game and our online menus, but never answers their requests, so nothing connects
    /// (bug report #15; the card "Brawl Online accepts the P+ netplay build off the website without
    /// errors"). The bundled build is ours, but a game does not start on one of another release than
    /// the launcher (_otherReleaseBundledDolphin, bug report #448). A version `--version` could not
    /// give is not judged. `for_game`: `{ forGame = true }`.
    pub(crate) async fn assert_brawl_online_dolphin(&self, dolphin_type: DolphinLaunchType, for_game: bool) -> ManagerResult<()> {
        let exe_path = self.get_dolphin_executable_path(dolphin_type);
        let launcher_version = self.0.app.version.clone();
        if self.0.settings.get_dolphin_path(dolphin_type).is_none() {
            // The bundled build: the version the set-up's `--version` printed, once it has. Replays
            // still play on it (no server) and its settings open; online games cannot start.
            if dolphin_type != DolphinLaunchType::Netplay || !for_game {
                return Ok(());
            }
            let (cached, probe) = {
                let state = self.state();
                (state.version_cache.get(&exe_path).cloned(), state.version_probes.get(&exe_path).cloned())
            };
            let version = match cached {
                Some(version) => Some(version),
                None => match probe {
                    Some(probe) => probe.await,
                    None => None,
                },
            };
            if let Some(stale) = self.other_release_bundled_dolphin(version.as_deref()).await {
                return Err(InstallError::new(stale));
            }
            return Ok(());
        }
        let mut version = self.state().version_cache.get(&exe_path).cloned();
        if version.is_none() {
            version = self.get_installation(dolphin_type).get_dolphin_version().await;
            if let Some(version) = version.as_ref().filter(|v| !v.is_empty()) {
                self.state().version_cache.insert(exe_path.clone(), version.clone());
            }
        }
        if let Some(found) = version.as_deref().filter(|v| !v.is_empty()) {
            if !is_brawl_online_dolphin_version(Some(found)) {
                LOG.warn(format!("Not starting {exe_path}: not Brawl Online's Dolphin (version: {found})"));
                return Err(InstallError::new(not_brawl_online_dolphin_message(&exe_path, found)));
            }
        }
        // Ours, but an old copy the server turns away (bug report #643). Replays and its settings still open.
        if dolphin_type == DolphinLaunchType::Netplay && for_game && is_older_release_dolphin(version.as_deref(), &launcher_version) {
            let version = version.unwrap_or_default();
            LOG.warn(format!("Not starting {exe_path}: version {version} is older than the launcher's {launcher_version}"));
            return Err(InstallError::new(older_release_dolphin_message(&exe_path, &version, &launcher_version)));
        }
        Ok(())
    }

    /// `bundledDolphinSource({ env: process.env, isPackaged: app.isPackaged, resourcesPath: process.resourcesPath })`.
    pub(crate) fn bundled_dolphin_source(&self) -> Option<String> {
        let host = self.0.host.clone();
        let env = move |name: &str| host.env(name);
        let resources = self.0.app.paths.resources.to_string_lossy().into_owned();
        bundled_dolphin_source(&BundledDolphinSourceCtx { env: &env, is_packaged: self.0.app.packaged, resources_path: &resources })
    }

    /// `process.env.PPO_BUNDLED_DOLPHIN?.trim()` is set to more than white space.
    pub(crate) fn bundle_given_by_hand(&self) -> bool {
        self.env("PPO_BUNDLED_DOLPHIN").is_some_and(|value| !ppo_common::js::trim(&value).is_empty())
    }

    /// Whether the installed bundled Dolphin (its `--version`) is another release than the launcher
    /// (bug report #448: an update left the old Dolphin.exe beside the new dolphin.json): the reason
    /// Play gives, else `None`. The install's dolphin.json goes, so the next start copies the bundle
    /// again (once the player installed the launcher over it, the bundle is whole, but the copy has
    /// the manifest of that version and may have the old executable's size).
    pub(crate) async fn other_release_bundled_dolphin(&self, version: Option<&str>) -> Option<String> {
        let source = self.bundled_dolphin_source();
        // A bundle given by hand (PPO_BUNDLED_DOLPHIN) may be any version; development installs none,
        // and a Dolphin set in Settings > Dolphin is not the bundle's.
        let source = match source {
            Some(source)
                if self.0.app.packaged
                    && !self.bundle_given_by_hand()
                    && self.0.settings.get_dolphin_path(DolphinLaunchType::Netplay).is_none() =>
            {
                source
            }
            _ => return None,
        };
        let launcher_version = self.0.app.version.clone();
        let version = version.filter(|v| !v.is_empty())?;
        if !is_other_release_dolphin(Some(version), &launcher_version) {
            return None;
        }
        let log_it = {
            let mut state = self.state();
            !std::mem::replace(&mut state.other_release_logged, true)
        };
        if log_it {
            LOG.warn(format!(
                "The installed Dolphin prints version {version}, not the launcher's {launcher_version}: \
                 the launcher's update left an old Dolphin in {source}; installing it again on the next start"
            ));
        }
        let manifest = node_path::join(&[&self.netplay_folder(), DOLPHIN_MANIFEST_NAME]);
        if let Err(err) = ppo_common::node_fs::rm(&manifest, ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() }).await {
            LOG.warn(format!("Could not remove the installed Dolphin's {DOLPHIN_MANIFEST_NAME}: Error: {}", err.message));
        }
        Some(other_release_dolphin_message(&source, version, &launcher_version))
    }

    /// The folder every launcher update deletes or replaces (paths.ts launcherInstallFolder).
    pub(crate) fn launcher_install_folder(&self) -> Option<String> {
        launcher_install_folder(
            self.0.app.platform,
            self.0.app.packaged,
            &self.0.app.paths.exe.to_string_lossy(),
        )
    }

    pub(crate) fn game_files_in_install_folder(&self) -> bool {
        match self.0.settings.get().settings.game_files_folder {
            Some(folder) => is_in_install_folder(&folder, self.launcher_install_folder().as_deref()),
            None => false,
        }
    }

    pub(crate) fn assert_not_moving(&self) -> ManagerResult<()> {
        if self.state().moving_game_files {
            return Err(InstallError::new("The game files are being moved. Try again when the move is done."));
        }
        Ok(())
    }
}
