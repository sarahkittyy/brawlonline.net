//! The bundled Dolphin's install and repair.

use ppo_common::fs_stat::PathStat as _;
use super::{deferred, DolphinManager, ManagerResult, Promise, LOG};
use futures::FutureExt;
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase};
use ppo_dolphin_install::bundled_dolphin::{install_bundled_dolphin, BundledAction, InstallBundledDolphin};
use ppo_dolphin_install::InstallError;

impl DolphinManager {
    /// Installs the Dolphin build bundled with the launcher into `<userData>/netplay` when it is
    /// missing or older (after a launcher update). Shared by the netplay and playback set-up, which
    /// run at the same time on start-up. Progress is reported like Slippi's Dolphin download.
    pub(crate) fn install_bundled_dolphin(&self) -> Promise<Result<(), InstallError>> {
        let Some(source) = self.bundled_dolphin_source() else {
            // Development: the build next to the repository, nothing to install.
            self.state().bundled_install_done = true;
            return futures::future::ready(Ok(())).boxed().shared();
        };
        // A finished install whose executable has gone since (bug report #91: the disk filled up and
        // things were deleted) is done again, instead of Play failing until the launcher restarts.
        let exe = self.get_dolphin_executable_path(DolphinLaunchType::Netplay);
        let exe_exists = std::path::Path::new(&exe).fs_exists();
        let dest_dir = self.netplay_folder();
        // A packaged launcher's own bundle carries its version; a bundle given by hand may not.
        let launcher_version = (self.0.app.packaged && !self.bundle_given_by_hand()).then(|| self.0.app.version.clone());

        let weak = self.weak();
        let exe_installed = exe.clone();
        let task = deferred(async move {
            let exe = exe_installed;
            let started = std::sync::atomic::AtomicBool::new(false);
            let progress_of = weak.clone();
            let mut on_progress = move |current: f64, total: f64| {
                let Some(manager) = DolphinManager::from_weak(&progress_of) else {
                    return;
                };
                if !started.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    manager.state().bundled_install_shown = true;
                    manager.on_start(DolphinLaunchType::Netplay);
                }
                manager.on_progress(DolphinLaunchType::Netplay, current, total, Some(DolphinSetupPhase::InstallDolphin));
            };
            // Once per launcher update: kept in the warn-level main.log a bug report sends.
            let log = |message: String| LOG.warn(message);
            let result = install_bundled_dolphin(InstallBundledDolphin {
                launcher_version: launcher_version.as_deref(),
                on_progress: Some(&mut on_progress),
                log: Some(&log),
                ..InstallBundledDolphin::new(&source, &dest_dir)
            })
            .await;
            let manager = DolphinManager::from_weak(&weak);
            match result {
                Ok(result) => {
                    LOG.info(format!("Bundled Dolphin {}: {}", result.manifest.version, result.action.as_str()));
                    if let Some(manager) = manager {
                        let mut state = manager.state();
                        if result.action == BundledAction::Installed {
                            // A new copy prints its own version (_otherReleaseBundledDolphin judges it).
                            state.version_cache.remove(&exe);
                        }
                        state.bundled_install_done = true;
                    }
                    Ok(())
                }
                Err(err) => {
                    if let Some(manager) = manager {
                        let mut state = manager.state();
                        state.bundled_install = None;
                        state.bundled_install_failed = true;
                    }
                    Err(err)
                }
            }
        });

        let (promise, start) = {
            let mut state = self.state();
            if state.bundled_install.is_some() && state.bundled_install_done && !exe_exists {
                LOG.warn(format!("{} has gone since the bundled Dolphin was installed: installing it again", exe));
                state.bundled_install = None;
            }
            match state.bundled_install.clone() {
                Some(running) => (running, None),
                None => {
                    state.bundled_install_done = false;
                    state.bundled_install = Some(task.promise.clone());
                    (task.promise.clone(), Some(task))
                }
            }
        };
        if let Some(task) = start {
            task.start();
        }
        promise
    }

    /// Waits for the bundled Dolphin's install, starting it if it has not started. The theme
    /// extraction runs DolphinTool from the install folder, and the install cannot replace a running
    /// DolphinTool on Windows. Never throws: a failed install is reported by the Dolphin set-up.
    ///
    /// After a failed install this starts another one, with no set-up around it to tell the page that
    /// it ended: Play then stayed on "Installing Dolphin 0%" until the launcher was closed (bug report
    /// #1001). So this ends what the page shows, except while the first set-up may still go on.
    pub async fn bundled_dolphin_ready(&self) {
        if let Some(hook) = self.hooks().bundled_dolphin_ready {
            return hook().await;
        }
        let failed_before = self.state().bundled_install_failed;
        let failed = self.install_bundled_dolphin().await.is_err();
        let shown = std::mem::take(&mut self.state().bundled_install_shown);
        if shown && (failed || failed_before) {
            self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        }
    }

    /// Start-up's install of the bundled Dolphin removes the old build before it copies the new one,
    /// so one that stopped half-way (a file in use) leaves no executable; a finished one can lose it
    /// later. Play then installs it again, with the set-up progress, instead of failing until the
    /// launcher restarts. An install that failed with the executable still there (a bundle short of
    /// files, bug report #111) is tried again too, so Play shows its error rather than starting a
    /// Dolphin that cannot start a match.
    pub(crate) async fn repair_bundled_dolphin(&self) -> ManagerResult<()> {
        let done = self.state().bundled_install_done;
        if done && ppo_common::file_exists::file_exists(self.get_dolphin_executable_path(DolphinLaunchType::Netplay)).await {
            return Ok(());
        }
        let result = self.install_bundled_dolphin().await;
        self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        result
    }
}
