//! The share of Project+'s files the set-up gets, and the release helpers it stands on (reached by
//! `install_dolphin` and `configure_dolphin`).

use ppo_common::fs_stat::PathStat as _;
use super::{deferred, DolphinManager, Inner, ManagerResult, Promise, LOG};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_dolphin_install::pplus_card_update::BeforeCardWrite;
use ppo_dolphin_install::InstallResult;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Weak;
use ppo_common::node_path;
use ppo_common::online_games::{online_game, PPLUS_ONLINE_GAME};
use ppo_common::test_mode::{read_test_mode, TestModeOptions};
use ppo_dolphin_base::crash_log::{is_abnormal_exit, slow_disc_ms, try_keep_crash_log, SLOW_DISC_MS};
use ppo_dolphin_base::types::{DolphinLaunchType, DolphinSetupPhase};
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::pplus_boot_files::{install_project_plus_boot_files, missing_project_plus_boot_files, InstallProjectPlusBootFiles};
use ppo_dolphin_install::pplus_card_update::UpdateReleases;
use ppo_dolphin_install::pplus_release::{
    clear_project_plus_removed, ensure_netplay_save, install_project_plus_files, missing_project_plus_files, pplus_release,
    project_plus_removed, InstallProjectPlusFiles, PPlusPhase, PPlusProgress, PPlusRelease, PPlusTarget, NETPLAY_SAVE_DIR,
};
use ppo_dolphin_install::pplus_versions::{PPlusVersions, PPlusVersionsOptions};
use ppo_dolphin_install::InstallError;
use std::sync::Arc;

/// `PPLUS_PHASES`: a release step's phase as the Play button names it.
fn pplus_phase(phase: PPlusPhase) -> DolphinSetupPhase {
    match phase {
        PPlusPhase::Download => DolphinSetupPhase::DownloadProjectPlus,
        PPlusPhase::Verify => DolphinSetupPhase::VerifyProjectPlus,
        PPlusPhase::Extract => DolphinSetupPhase::ExtractProjectPlus,
        PPlusPhase::Update => DolphinSetupPhase::UpdateProjectPlus,
    }
}

/// `beforeCardUpdate: (card, paths, update) => this.pplusVersions().keepReplacedFiles(card, paths, update)`.
fn keep_replaced_files<'b>(
    weak: &Weak<Inner>,
    card: &'b str,
    paths: &'b [String],
    update: &'b UpdateReleases,
) -> BoxFuture<'b, InstallResult<()>> {
    let manager = DolphinManager::from_weak(weak);
    async move {
        let Some(manager) = manager else {
            return Ok(());
        };
        manager.pplus_versions()?.keep_replaced_files(card, paths, Some((&update.from, &update.to))).await.map(|_| ())
    }
    .boxed()
}

impl DolphinManager {
    /// `readTestMode(process.env, app.isPackaged)`.
    pub(crate) fn test_mode(&self) -> ManagerResult<TestModeOptions> {
        let host = self.0.host.clone();
        read_test_mode(&move |name: &str| host.env(name), self.0.app.packaged).map_err(|err| InstallError::new(err.message))
    }

    /// The Project+ release Play uses (a test may pin another).
    pub(crate) fn pplus_release(&self) -> ManagerResult<PPlusRelease> {
        Ok(match self.test_mode()?.pplus_release {
            Some(test) => PPlusRelease { version: test.version, url: test.url, size: test.size as u64, sha256: test.sha256, unpacked_size: None },
            None => pplus_release().clone(),
        })
    }

    /// Older Project+ releases for replays (pplus_versions), in `<netplay>/pplus-versions`. The
    /// launcher's own release is the pinned one (or the test mode's).
    pub fn pplus_versions(&self) -> ManagerResult<PPlusVersions> {
        let root = node_path::join(&[&self.netplay_folder(), "pplus-versions"]);
        let test = self.test_mode()?;
        let current_release = match &test.pplus_release {
            Some(release) => release.version.clone(),
            None => pplus_release().version.clone(),
        };
        let cards = node_path::join(&[&root, "cards"]);
        let url = if test.active { self.env("PPO_PPLUS_VERSIONS_URL").map(|url| ppo_common::js::trim(&url).to_owned()) } else { None };
        let fetch = self.hooks().pplus_versions_fetch;
        let mut state = self.state();
        let fresh = match &state.pplus_version_store {
            Some(store) => store.card_dir("") != cards,
            None => true,
        };
        if fresh {
            state.pplus_version_store = Some(PPlusVersions::new(PPlusVersionsOptions {
                base_url: url.filter(|url| !url.is_empty()),
                fetch,
                log: Some(Arc::new(|message: String| LOG.info(message))),
                ..PPlusVersionsOptions::new(root, current_release)
            }));
        }
        Ok(state.pplus_version_store.clone().expect("set above"))
    }

    /// The client is switched to a mod of Project+ (Settings `onlineGame`, the logo's menu).
    pub(crate) fn switched_to_mod(&self) -> bool {
        online_game(Some(&self.0.settings.get().settings.online_game)).id != PPLUS_ONLINE_GAME
    }

    /// The player removed Project+ (removeProjectPlus) and nothing has played it since.
    pub async fn project_plus_removed(&self) -> bool {
        project_plus_removed(&project_plus_store_folder(&self.netplay_folder())).await
    }

    /// Downloads P+'s files from P+'s official release (pinned, sha256-checked) into the netplay
    /// User folder when they are missing, and puts the Brawl save template into the User folder
    /// (`<User>/NetplaySave`). Nothing is downloaded when they are in place (also when a development User
    /// template provided them and the Dolphin build has its own save template).
    pub(crate) async fn ensure_project_plus_files(&self, installation: &LocalDolphinInstallation) -> ManagerResult<()> {
        let running = self.state().project_plus_install.clone();
        if let Some(running) = running {
            return running.await;
        }
        // Switched back to Project+ while a mod's share of its files came down: that finishes first (both write the
        // launcher files, the save template and the marker).
        let before: Option<Promise<Result<(), InstallError>>> = self.state().mod_boot_install.clone();
        let store_dir = project_plus_store_folder(&self.netplay_folder());
        let mut target = PPlusTarget::new(installation.user_folder(), store_dir.clone(), node_path::join(&[&store_dir, "downloads"]));
        // The release before the update keeps its files for its replays: no download for them later.
        let weak = self.weak();
        let before_card_update: Arc<BeforeCardWrite<'static>> =
            Arc::new(move |card: &str, paths: &[String], update: &UpdateReleases| keep_replaced_files(&weak, card, paths, update));
        target.before_card_update = Some(before_card_update);
        let release = self.pplus_release()?;
        let sys_folder = installation.sys_folder();
        let user_folder = installation.user_folder().to_owned();
        let weak = self.weak();
        let task = deferred(async move {
            let started = AtomicBool::new(false);
            let result: ManagerResult<()> = async {
                if let Some(before) = before {
                    let _ = before.await;
                }
                let mut missing = missing_project_plus_files(&target, Some(&release)).await;
                // A development build may carry its own template in Sys (Dolphin falls back to it).
                if missing.iter().any(|m| m == NETPLAY_SAVE_DIR)
                    && std::path::Path::new(&node_path::join(&[&sys_folder, NETPLAY_SAVE_DIR])).fs_exists()
                {
                    missing.retain(|m| m != NETPLAY_SAVE_DIR);
                }
                if !missing.is_empty() {
                    // The button changes with the first progress report (end_shown_setup ends it).
                    let progress_of = weak.clone();
                    let mut on_progress = |progress: PPlusProgress| {
                        let Some(manager) = DolphinManager::from_weak(&progress_of) else {
                            return;
                        };
                        if !started.swap(true, Ordering::SeqCst) {
                            manager.on_start(DolphinLaunchType::Netplay);
                        }
                        manager.on_progress(
                            DolphinLaunchType::Netplay,
                            progress.current as f64,
                            progress.total as f64,
                            Some(pplus_phase(progress.phase)),
                        );
                    };
                    let log = |message: String| LOG.info(message);
                    install_project_plus_files(InstallProjectPlusFiles {
                        release: Some(&release),
                        on_progress: Some(&mut on_progress),
                        log: Some(&log),
                        ..InstallProjectPlusFiles::new(&target)
                    })
                    .await?;
                }
                ensure_netplay_save(&store_dir, &user_folder).await?;
                // Got again after the player removed it: start-up keeps it up to date again.
                clear_project_plus_removed(&store_dir).await?;
                Ok(())
            }
            .await;
            if let Some(manager) = DolphinManager::from_weak(&weak) {
                manager.state().project_plus_install = None;
                manager.end_shown_setup(&started);
            }
            result
        });
        // (No wait since the field was read: nothing else can have set it.)
        let promise = task.promise.clone();
        self.state().project_plus_install = Some(promise.clone());
        task.start();
        promise.await
    }

    /// Switched to a mod (docs/design/pplus-mods.md §8): of Project+'s release only what a mod needs, its launcher
    /// files (Cobalt boots from P+'s Netplay Launcher) and the Brawl save template, about 17 MB read out of its zip
    /// (pplus_boot_files), not its 2 GB card. The mod itself comes from Other Games' catalog (the page asks).
    pub(crate) async fn ensure_mod_boot_files(&self, installation: &LocalDolphinInstallation) -> ManagerResult<()> {
        let running = self.state().mod_boot_install.clone();
        if let Some(running) = running {
            return running.await;
        }
        let store_dir = project_plus_store_folder(&self.netplay_folder());
        let target = PPlusTarget::new(installation.user_folder(), store_dir.clone(), node_path::join(&[&store_dir, "downloads"]));
        let release = self.pplus_release()?;
        let user_folder = installation.user_folder().to_owned();
        let weak = self.weak();
        let task = deferred(async move {
            let started = AtomicBool::new(false);
            let result: ManagerResult<()> = async {
                if !missing_project_plus_boot_files(&target, Some(&release)).await.is_empty() {
                    let progress_of = weak.clone();
                    let mut on_progress = |current: u64, total: u64| {
                        let Some(manager) = DolphinManager::from_weak(&progress_of) else {
                            return;
                        };
                        if !started.swap(true, Ordering::SeqCst) {
                            manager.on_start(DolphinLaunchType::Netplay);
                        }
                        manager.on_progress(DolphinLaunchType::Netplay, current as f64, total as f64, Some(DolphinSetupPhase::DownloadGameFiles));
                    };
                    let log = |message: String| LOG.info(message);
                    install_project_plus_boot_files(InstallProjectPlusBootFiles {
                        release: Some(&release),
                        on_progress: Some(&mut on_progress),
                        log: Some(&log),
                        ..InstallProjectPlusBootFiles::new(&target)
                    })
                    .await?;
                }
                ensure_netplay_save(&store_dir, &user_folder).await?;
                Ok(())
            }
            .await;
            if let Some(manager) = DolphinManager::from_weak(&weak) {
                manager.state().mod_boot_install = None;
                manager.end_shown_setup(&started);
            }
            result
        });
        let promise = task.promise.clone();
        self.state().mod_boot_install = Some(promise.clone());
        task.start();
        promise.await
    }

    /// Ends the set-up the Play button shows once a share of Project+'s files that showed one is through, in place or
    /// failed. Whatever asked for the files: a replay played after Project+ was removed got them again and left the
    /// button at "Extracting Project+ 100%", with Play refused, until the next start (bug report #1094).
    fn end_shown_setup(&self, started: &AtomicBool) {
        if started.load(Ordering::SeqCst) {
            self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        }
    }

    /// Whether the run that just ended waited long for the disc image's drive (its log says so): the
    /// player saw a black or frozen game (bug report #974), whatever the exit code.
    pub(crate) async fn had_slow_disc(&self, user_folder: &str) -> bool {
        let took = slow_disc_ms(&node_path::join(&[user_folder, "Logs"])).await;
        if took < SLOW_DISC_MS {
            return false;
        }
        LOG.warn(format!("The game waited {:.1} s in all for slow reads of the disc image: its drive is asleep, busy or failing", took as f64 / 1000.0));
        true
    }

    /// After a run that ended abnormally, keeps its log out of Dolphin's two-run rotation (crash_log).
    pub(crate) async fn keep_crash_log(&self, user_folder: &str, exit_code: Option<i64>, signal: Option<&str>) {
        if !is_abnormal_exit(exit_code, signal) {
            return;
        }
        match try_keep_crash_log(&node_path::join(&[user_folder, "Logs"]), None).await {
            Ok(Some(kept)) => LOG.warn(format!("Kept the crashed run's log as {kept}")),
            Ok(None) => {}
            Err(err) => LOG.error(format!("Could not keep the crashed run's log. {}", super::error_text(&InstallError::from(err)))),
        }
    }
}
