//! The launcher's own update. When the feed is asked, a failed or stalled
//! download tried again, the launch gate, the install by itself once nothing runs, and what the
//! start says of the update before.
//!
//! electron-updater's `autoUpdater` is the [`UpdateEngine`] trait here: this file drives it and is
//! told its events ([`AppUpdater::on_update_available`] and the others).

use crate::error::{MainError, MainResult};
use crate::node_stat::mtime_date_ms;
use futures::future::{BoxFuture, Shared};
use ppo_common::js;
use ppo_common::launcher_update::{get_launcher_update_mode, LauncherUpdateMode};
use ppo_common::product::PRODUCT_NAME;
use ppo_dolphin_base::node_path;
use regex::Regex;
use serde::Serialize;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateStatus {
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateState {
    pub status: UpdateStatus,
    pub version: String,
}

const INSTALL_UPDATE_TIMEOUT_MS: f64 = 5000.0; // 5 seconds
/// How often a running launcher asks the feed again, so a release reaches a launcher left open.
pub const UPDATE_CHECK_INTERVAL_MS: f64 = 5.0 * 60.0 * 1000.0; // 5 minutes
/// How long after the window opens the launcher checks by itself when nothing has checked yet. The
/// page checks as it starts (initialize_app); a page that never starts (0.2.56's black window, which
/// threw before React mounted) made the first check wait for UPDATE_CHECK_INTERVAL_MS, so a player who
/// closed the black window sooner never got the release that fixed it.
pub const START_CHECK_FALLBACK_MS: f64 = 30.0 * 1000.0; // 30 seconds
/// A check older than this is redone before Dolphin starts, so a release out since the last one counts.
const LAUNCH_CHECK_MAX_AGE_MS: f64 = 60.0 * 1000.0; // 1 minute
/// How long a start waits for that check; past it (offline, feed down) Dolphin starts on what is known.
const LAUNCH_CHECK_TIMEOUT_MS: f64 = 5000.0; // 5 seconds
/// How often a downloaded update looks again whether the launcher is free to restart (installWhenIdle).
pub const INSTALL_IDLE_POLL_MS: f64 = 15.0 * 1000.0; // 15 seconds
/// A download that has received nothing for this long is cancelled and started again (bug report #119).
pub const DOWNLOAD_STALL_MS: f64 = 60.0 * 1000.0; // 1 minute
/// A download that gets less than this in DOWNLOAD_STALL_MS is started again too (about 17 KB/s, at which
/// the 105 MB installer takes over 100 minutes; bug report #385).
pub const DOWNLOAD_MIN_BYTES_PER_STALL_WINDOW: f64 = 1024.0 * 1024.0;
/// The session electron-updater downloads in (electron-updater's getNetSession: the same partition).
pub const UPDATER_SESSION_PARTITION: &str = "electron-updater";
/// How long after each failed download it is tried again; past the last, the bar offers the manual download.
pub const DOWNLOAD_RETRY_DELAYS_MS: [f64; 3] = [5.0 * 1000.0, 30.0 * 1000.0, 2.0 * 60.0 * 1000.0];

/// The Windows installer's log of the update it ran last (installer.nsh UPDATE_LOG), in %TEMP%: each
/// step of the installer, its elevated copy and the old version's uninstaller. A launcher that comes
/// back on the old version copies it into main.log (bug report #280).
pub fn installer_log_file() -> String {
    format!("{PRODUCT_NAME} update.log")
}
/// The folder of the running launcher, for the Windows installer of its update (installer.nsh UPDATE_DIR_ENV).
pub const UPDATE_DIR_ENV: &str = "BRAWL_ONLINE_UPDATE_DIR";
/// Written in the launcher's data folder just before the installer is run (Install update, the
/// install by itself, the install on quit): the version it installs. A start on another version
/// than pendingUpdateVersion is a failed update only if this names it (bug report #434).
pub const INSTALL_STARTED_FILE: &str = "launcher-update-installing";
/// At most this much of its end goes into main.log (a launcher that would not close logs about 4000: #357).
const INSTALLER_LOG_MAX_CHARS: usize = 8000;

/// What the installer's log in `dir` (`os.tmpdir()`) says, for main.log.
pub fn describe_installer_log(dir: &str) -> String {
    let file = node_path::join(&[dir, &installer_log_file()]);
    let read = || -> Option<String> {
        let written = ppo_dolphin_base::js::to_iso_string(mtime_date_ms(&ppo_common::fs_stat::metadata(&file).ok()?) as i64);
        // readFileSync(file, "latin1")
        let text: String = std::fs::read(&file).ok()?.into_iter().map(char::from).collect();
        let text = js::trim_end(&text);
        let count = text.chars().count();
        let shown = if count > INSTALLER_LOG_MAX_CHARS {
            format!("...{}", text.chars().skip(count - INSTALLER_LOG_MAX_CHARS).collect::<String>())
        } else {
            text.to_string()
        };
        Some(format!("The installer's log ({file}, written {written}):\n{shown}"))
    };
    // The installers up to 0.1.137 write none (it is the new version's installer that writes it).
    read().unwrap_or_else(|| format!("The installer left no log ({file}): it did not start, or it is from before the log"))
}

/// electron-updater's lines on how it ran the installer: main.log keeps only warn and above.
fn is_install_line(message: &str) -> bool {
    static INSTALL_LINE: OnceLock<Regex> = OnceLock::new();
    INSTALL_LINE.get_or_init(|| Regex::new("^(Install|Executing|Cannot run installer|isAdminRightsRequired)").expect("a pattern")).is_match(message)
}

pub type LogLine = Arc<dyn Fn(&str) + Send + Sync>;

/// electron-log's levels, as this file writes them.
#[derive(Clone)]
pub struct UpdaterLog {
    pub debug: LogLine,
    pub info: LogLine,
    pub warn: LogLine,
    pub error: LogLine,
}

impl UpdaterLog {
    /// `autoUpdater.logger`: the engine's own lines, those about running the installer at warn.
    pub fn engine_info(&self, message: &str) {
        if is_install_line(message) {
            (self.warn)(message)
        } else {
            (self.info)(message)
        }
    }
}

/// `ProgressInfo` of electron-updater's "download-progress".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressInfo {
    pub total: f64,
    pub transferred: f64,
    pub percent: f64,
}

/// The download a check hands out: its promise (the same one for every check that joins it, told
/// apart by `id`) and its cancellation token.
#[derive(Clone)]
pub struct EngineDownload {
    pub id: u64,
    pub promise: Shared<BoxFuture<'static, Result<(), String>>>,
    pub cancel: Arc<dyn Fn() + Send + Sync>,
}

/// What a check resolves with (`UpdateCheckResult`).
#[derive(Clone)]
pub struct EngineCheck {
    pub is_update_available: bool,
    pub download: Option<EngineDownload>,
}

/// How the constructor sets electron-updater up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    pub auto_install_on_app_quit: bool,
    pub auto_download: bool,
    pub disable_web_installer: bool,
    pub disable_differential_download: bool,
    /// `setFeedURL({ provider: "generic", url })`.
    pub feed_url: String,
    pub force_dev_update_config: bool,
}

/// electron-updater's `autoUpdater`, as this file uses it.
pub trait UpdateEngine: Send + Sync {
    fn configure(&self, config: EngineConfig);
    /// Whether the engine installs through `install()` (not on macOS, where Squirrel.Mac installs).
    /// The engine calls [`AppUpdater::mark_install_started`] first thing in it.
    fn has_install(&self) -> bool;
    /// `checkForUpdates()`: `None` when the updater is not active.
    fn check_for_updates(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>>;
    /// `checkForUpdatesAndNotify()`: with the system notification once downloaded.
    fn check_for_updates_and_notify(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>>;
    fn quit_and_install(&self, is_silent: bool, is_force_run_after: bool);
    /// Called by the watcher of download `download_id` once it has reacted to the download's end
    /// (watchDownload's `.then`/`.catch`): the engine then logs the rejections of that download that
    /// nobody handles (`checkForUpdatesAndNotify`'s `void downloadPromise.then(...)`), as Node reports
    /// an unhandled rejection after the reactions queued with it and the log's error handler
    /// (electron-log's `errorHandler.startCatching()`) logs it.
    fn report_unhandled_rejections(&self, _download_id: u64) {}
    /// `session.fromPartition("electron-updater", { cache: false }).closeAllConnections()`.
    fn close_connections(&self) -> BoxFuture<'static, Result<(), String>>;
}

/// What electron-updater's `doInstall` is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallOptions {
    pub is_silent: bool,
    pub is_force_run_after: bool,
    /// `downloadedFileInfo.isAdminRightsRequired` of the feed's file.
    pub is_admin_rights_required: bool,
}

/// The step that replaces the program: electron-updater's `doInstall` per platform, which an
/// [`UpdateEngine`] ends its `install()` with (after [`AppUpdater::mark_install_started`]). What
/// it does on Windows, macOS and Linux is written out in README.md ("The install step").
/// `installer_path` is the downloaded file in the updater's `pending` folder; the answer is
/// `doInstall`'s (true: the installer was started, the app may quit).
pub trait Installer: Send + Sync {
    fn install(&self, installer_path: &str, options: InstallOptions) -> MainResult<bool>;
}

/// The SettingsManager, as this file uses it.
pub trait UpdaterSettings: Send + Sync {
    /// `get().settings.autoUpdateLauncher`.
    fn auto_update_launcher(&self) -> bool;
    /// `get().pendingUpdateVersion`.
    fn pending_update_version(&self) -> Option<String>;
    /// `updateSetting("pendingUpdateVersion", undefined)`.
    fn clear_pending_update_version(&self) -> BoxFuture<'static, MainResult<()>>;
}

/// The app and the process, as this file reads them.
#[derive(Clone)]
pub struct UpdaterEnv {
    /// `process.platform`.
    pub platform: String,
    /// `app.isPackaged`.
    pub is_packaged: bool,
    /// `app.getVersion()`.
    pub version: String,
    /// `process.execPath`.
    pub exec_path: String,
    /// Where INSTALL_STARTED_FILE goes (`app.getPath("userData")`).
    pub state_dir: String,
    /// `os.tmpdir()`.
    pub temp_dir: String,
    /// `resolveServiceUrls().launcherUpdates`.
    pub updates_url: String,
    /// Whether `PPO_UPDATES_URL` is set (to more than nothing).
    pub updates_url_overridden: bool,
    /// `Date.now`.
    pub now: Arc<dyn Fn() -> f64 + Send + Sync>,
    pub log: UpdaterLog,
    /// `ipc_launcherUpdateFailedEvent.main.trigger({})`.
    pub failed_event: Arc<dyn Fn() + Send + Sync>,
}

struct Watched {
    id: u64,
    cancel: Arc<dyn Fn() + Send + Sync>,
    stalled: bool,
    announced: bool,
    /// When the check that started the download returned (Date.now()), for main.log's line once it is done.
    started_at: f64,
    /// The start of the current DOWNLOAD_STALL_MS window and the bytes it began at.
    window_at: f64,
    window_bytes: f64,
}

#[derive(Default)]
struct State {
    update_state: Option<UpdateState>,
    /// The newer version the feed last offered, until the feed offers none.
    available_version: Option<String>,
    last_check_at: f64,
    check_timer: Option<JoinHandle<()>>,
    install_timer: Option<JoinHandle<()>>,
    /// Set once the launcher installed (or tried to install) a downloaded update by itself.
    auto_install_started: bool,
    /// The download the engine is running, from the check that started it (later checks join it).
    download: Option<Arc<Mutex<Watched>>>,
    stall_timer: Option<JoinHandle<()>>,
    retry_timer: Option<JoinHandle<()>>,
    /// Failed downloads in a row, each tried again after DOWNLOAD_RETRY_DELAYS_MS.
    download_failures: usize,
    /// The version whose download was last logged as done (the periodic checks find it again every time).
    logged_downloaded: Option<String>,
}

type BusyCheck = Arc<dyn Fn() -> bool + Send + Sync>;

struct Inner {
    engine: Arc<dyn UpdateEngine>,
    settings: Arc<dyn UpdaterSettings>,
    env: UpdaterEnv,
    mode: LauncherUpdateMode,
    install_started_file: String,
    marks_installs: bool,
    /// True while the launcher must not restart (DolphinManager.isBusy: a Dolphin open, an install).
    is_busy: Mutex<BusyCheck>,
    state: Mutex<State>,
}

/// Thrown when Dolphin is asked to start while a newer launcher is out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherUpdateRequiredError {
    pub version: String,
}

impl LauncherUpdateRequiredError {
    pub const NAME: &'static str = "LauncherUpdateRequiredError";

    pub fn message(&self) -> String {
        format!("Version {} of the launcher is out. Update before starting Dolphin.", self.version)
    }
}

#[derive(Clone)]
pub struct AppUpdater(Arc<Inner>);

impl AppUpdater {
    /// Sets the engine up as electron-updater is set up for the launcher. On a packaged
    /// Windows launcher it also puts UPDATE_DIR_ENV into this process's environment.
    pub fn new(engine: Arc<dyn UpdateEngine>, settings: Arc<dyn UpdaterSettings>, env: UpdaterEnv) -> Self {
        // "download" on macOS while the build cannot update itself (MAC_SELF_UPDATE in @common/product).
        let mode = get_launcher_update_mode(&env.platform);
        let mut config = EngineConfig {
            auto_install_on_app_quit: settings.auto_update_launcher(),
            auto_download: true,
            // electron-builder prints a (harmless) warning when updating on Windows otherwise.
            disable_web_installer: true,
            // Differential downloads off: electron-builder issue 9181 (Windows NSIS updates).
            disable_differential_download: true,
            feed_url: env.updates_url.clone(),
            // electron-updater skips an unpackaged launcher (development, the harness); one that is pointed at
            // a feed with PPO_UPDATES_URL checks it, so the update bar and the launch gate can be tried.
            force_dev_update_config: !env.is_packaged && env.updates_url_overridden,
        };
        if mode == LauncherUpdateMode::Download {
            // Squirrel.Mac would reject the update (signature mismatch), so it is only found, never
            // downloaded; the update bar links the website's download instead.
            config.auto_download = false;
            config.auto_install_on_app_quit = false;
        }
        engine.configure(config);

        // The Windows installer updates the folder the registry names (where the launcher was installed),
        // so a launcher folder the player copied or moved somewhere else ran its update into the old
        // folder and came back from there every time (bug report #359). The installer it starts inherits
        // this, and updates the folder of the launcher that runs instead (installer.nsh UPDATE_DIR_ENV).
        if env.platform == "win32" && env.is_packaged {
            std::env::set_var(UPDATE_DIR_ENV, node_path::dirname(&env.exec_path));
        }

        let marks_installs = engine.has_install();
        let install_started_file = node_path::join(&[&env.state_dir, INSTALL_STARTED_FILE]);
        Self(Arc::new(Inner {
            engine,
            settings,
            env,
            mode,
            install_started_file,
            marks_installs,
            is_busy: Mutex::new(Arc::new(|| false)),
            state: Mutex::new(State::default()),
        }))
    }

    pub fn mode(&self) -> LauncherUpdateMode {
        self.0.mode
    }

    fn log(&self) -> &UpdaterLog {
        &self.0.env.log
    }

    fn now(&self) -> f64 {
        (self.0.env.now)()
    }

    // electron-updater's events.

    /// "update-available".
    pub fn on_update_available(&self, version: &str) {
        self.0.state.lock().unwrap().available_version = Some(version.to_string());
    }

    /// "update-not-available".
    pub fn on_update_not_available(&self) {
        self.0.state.lock().unwrap().available_version = None;
    }

    /// "update-downloaded".
    pub fn on_update_downloaded(&self, version: &str) {
        {
            let mut state = self.0.state.lock().unwrap();
            if state.logged_downloaded.as_deref() == Some(version) {
                return;
            }
            state.logged_downloaded = Some(version.to_string());
        }
        (self.log().warn)(&format!("Launcher update {version} downloaded"));
    }

    /// Asks the feed for a newer version (the engine then downloads it in "install" mode).
    /// `notify` adds the system notification once it is downloaded: for the start and the header's
    /// button, not the periodic checks, which find the same download again each time.
    pub async fn check_for_updates(&self, notify: bool) -> MainResult<bool> {
        self.0.state.lock().unwrap().last_check_at = self.now();
        // In "download" mode nothing is downloaded, so there is nothing to notify about.
        let result = if notify && self.0.mode == LauncherUpdateMode::Install {
            self.0.engine.check_for_updates_and_notify().await?
        } else {
            self.0.engine.check_for_updates().await?
        };
        let Some(result) = result else { return Ok(false) };
        // A check while a download runs gets that download's promise again, already watched.
        if let Some(download) = result.download {
            let watched = self.0.state.lock().unwrap().download.as_ref().map(|d| d.lock().unwrap().id);
            if watched != Some(download.id) {
                self.watch_download(download);
            }
        }
        Ok(result.is_update_available)
    }

    /// Restarts the download when it stalls (DOWNLOAD_STALL_MS) and tries a failed one again
    /// (DOWNLOAD_RETRY_DELAYS_MS) before the bar offers the website's download (#119).
    fn watch_download(&self, engine_download: EngineDownload) {
        let download = Arc::new(Mutex::new(Watched {
            id: engine_download.id,
            cancel: engine_download.cancel,
            stalled: false,
            announced: false,
            started_at: self.now(),
            window_at: 0.0,
            window_bytes: 0.0,
        }));
        self.0.state.lock().unwrap().download = Some(download.clone());
        let this = self.clone();
        let id = engine_download.id;
        tokio::spawn(async move {
            let outcome = engine_download.promise.await;
            {
                let mut state = this.0.state.lock().unwrap();
                if state.download.as_ref().is_some_and(|current| Arc::ptr_eq(current, &download)) {
                    state.download = None;
                    if let Some(timer) = state.stall_timer.take() {
                        timer.abort();
                    }
                }
                if outcome.is_ok() {
                    state.download_failures = 0;
                }
            }
            if let Err(message) = outcome {
                this.on_download_error(&download, &message);
            }
            this.0.engine.report_unhandled_rejections(id);
        });
    }

    /// "download-progress".
    pub fn on_download_progress(&self, progress: &ProgressInfo) {
        let Some(download) = self.0.state.lock().unwrap().download.clone() else { return };
        let now = self.now();
        let version = self.0.state.lock().unwrap().available_version.clone().unwrap_or_default();
        let mut lines: Vec<String> = Vec::new();
        let mut restart = false;
        {
            let mut watched = download.lock().unwrap();
            if watched.stalled {
                return;
            }
            if !watched.announced {
                // Logged at the first data, so the periodic checks finding a finished download again log nothing.
                watched.announced = true;
                watched.window_at = now;
                watched.window_bytes = progress.transferred;
                lines.push(format!("Launcher update {version} downloading ({} bytes)", js::number_to_string(progress.total)));
            } else if progress.transferred < progress.total && now - watched.window_at >= DOWNLOAD_STALL_MS {
                let received = progress.transferred - watched.window_bytes;
                if received < DOWNLOAD_MIN_BYTES_PER_STALL_WINDOW {
                    lines.push(format!(
                        "Launcher update download received {} KB in {} s at {}%: starting it again",
                        js::number_to_string(js::math_round(received / 1024.0)),
                        js::number_to_string(js::math_round((now - watched.window_at) / 1000.0)),
                        js::number_to_string(progress.percent.floor())
                    ));
                    restart = true;
                } else {
                    watched.window_at = now;
                    watched.window_bytes = progress.transferred;
                }
            }
            if !restart && progress.transferred >= progress.total {
                // How long it took, for the next report of a slow update.
                let seconds = ((now - watched.started_at) / 1000.0).max(0.1);
                lines.push(format!(
                    "Launcher update download received all of it in {} s ({} MB/s)",
                    js::to_fixed(seconds, 1),
                    js::to_fixed(progress.total / 1e6 / seconds, 1)
                ));
            }
        }
        for line in &lines {
            (self.log().warn)(line);
        }
        if restart {
            self.restart_download(&download);
            return;
        }
        self.clear_stall_timer();
        // Watched from the first data to the last: on macOS Squirrel.Mac then installs the downloaded zip
        // (no progress events), which is not a stall.
        if progress.transferred < progress.total {
            let (this, percent) = (self.clone(), progress.percent);
            let timer = tokio::spawn(async move {
                tokio::time::sleep(js::timeout_duration(DOWNLOAD_STALL_MS)).await;
                this.0.state.lock().unwrap().stall_timer = None;
                (this.log().warn)(&format!(
                    "Launcher update download received nothing for {} s at {}%: starting it again",
                    js::number_to_string(DOWNLOAD_STALL_MS / 1000.0),
                    js::number_to_string(percent.floor())
                ));
                this.restart_download(&download);
            });
            self.0.state.lock().unwrap().stall_timer = Some(timer);
        }
    }

    /// Cancels a stalled or crawling download: on_download_error then tries it again.
    fn restart_download(&self, download: &Arc<Mutex<Watched>>) {
        self.clear_stall_timer();
        let cancel = {
            let mut watched = download.lock().unwrap();
            watched.stalled = true;
            watched.cancel.clone()
        };
        cancel();
    }

    fn clear_stall_timer(&self) {
        if let Some(timer) = self.0.state.lock().unwrap().stall_timer.take() {
            timer.abort();
        }
    }

    fn on_download_error(&self, download: &Arc<Mutex<Watched>>, message: &str) {
        let reason = if download.lock().unwrap().stalled { "stalled" } else { message };
        let mut state = self.0.state.lock().unwrap();
        if state.download_failures < DOWNLOAD_RETRY_DELAYS_MS.len() {
            let delay = DOWNLOAD_RETRY_DELAYS_MS[state.download_failures];
            state.download_failures += 1;
            (self.log().warn)(&format!(
                "Launcher update download failed ({reason}): trying again in {} s",
                js::number_to_string(delay / 1000.0)
            ));
            if state.retry_timer.is_none() {
                let this = self.clone();
                state.retry_timer = Some(tokio::spawn(async move {
                    tokio::time::sleep(js::timeout_duration(delay)).await;
                    this.0.state.lock().unwrap().retry_timer = None;
                    // On new connections: the retry would go down the connection the failed one used,
                    // which can be what crawled (a new launcher's got the same file in 2 s, bug report #385).
                    if let Err(err) = this.0.engine.close_connections().await {
                        (this.log().warn)(&format!("Closing the update download's connections failed: {err}"));
                    }
                    let _ = this.check_for_updates(false).await;
                }));
            }
            return;
        }
        (self.log().error)(&format!("Launcher update download failed {} times in a row ({reason})", state.download_failures + 1));
        // The next periodic check starts over with its own retries.
        state.download_failures = 0;
        drop(state);
        // The bar then offers the website's download.
        (self.0.env.failed_event)();
    }

    /// Checks the feed every UPDATE_CHECK_INTERVAL_MS while the launcher runs.
    pub fn start_periodic_checks(&self) {
        let mut state = self.0.state.lock().unwrap();
        if state.check_timer.is_some() {
            return;
        }
        let this = self.clone();
        state.check_timer = Some(tokio::spawn(async move {
            // The start's check, when the page has made none (START_CHECK_FALLBACK_MS).
            tokio::time::sleep(js::timeout_duration(START_CHECK_FALLBACK_MS)).await;
            if this.0.state.lock().unwrap().last_check_at == 0.0 {
                (this.log().warn)(&format!(
                    "No launcher update check in the {} s since the window opened (the page did not make its own): checking now",
                    js::number_to_string(START_CHECK_FALLBACK_MS / 1000.0)
                ));
                let this = this.clone();
                tokio::spawn(async move {
                    let _ = this.check_for_updates(true).await;
                });
            }
            tokio::time::sleep(js::timeout_duration(UPDATE_CHECK_INTERVAL_MS - START_CHECK_FALLBACK_MS)).await;
            loop {
                // A failed check (offline) is logged by the engine's "error" event.
                let check = this.clone();
                tokio::spawn(async move {
                    let _ = check.check_for_updates(false).await;
                });
                tokio::time::sleep(js::timeout_duration(UPDATE_CHECK_INTERVAL_MS)).await;
            }
        }));
    }

    /// The newer launcher version that is out, if any; checks again first when the last check is old.
    pub async fn required_update(&self) -> Option<String> {
        let last_check_at = self.0.state.lock().unwrap().last_check_at;
        if self.now() - last_check_at > LAUNCH_CHECK_MAX_AGE_MS {
            let this = self.clone();
            // (The check goes on when the wait for it is over.)
            let check = tokio::spawn(async move {
                let _ = this.check_for_updates(false).await;
            });
            let _ = tokio::time::timeout(js::timeout_duration(LAUNCH_CHECK_TIMEOUT_MS), check).await;
        }
        self.0.state.lock().unwrap().available_version.clone()
    }

    /// An error while a newer launcher is out (DolphinManager's launch gate).
    pub async fn assert_up_to_date(&self) -> Result<(), LauncherUpdateRequiredError> {
        match self.required_update().await {
            // if (version): "" counts as none.
            Some(version) if !version.is_empty() => Err(LauncherUpdateRequiredError { version }),
            _ => Ok(()),
        }
    }

    /// What install_when_idle waits for: true while the launcher must not quit (a Dolphin is open...).
    pub fn set_busy_check(&self, is_busy: impl Fn() -> bool + Send + Sync + 'static) {
        *self.0.is_busy.lock().unwrap() = Arc::new(is_busy);
    }

    /// The update is downloaded (pendingUpdateVersion written): with auto updates on, it installs and
    /// restarts the launcher by itself once nothing is running (no Dolphin open, no install or move),
    /// looking again every INSTALL_IDLE_POLL_MS until then (bug reports #116 and #117). Install
    /// update in the bar and the install on quit stay as they were.
    pub fn install_when_idle(&self, version: &str) {
        {
            let state = self.0.state.lock().unwrap();
            if self.0.mode != LauncherUpdateMode::Install || state.auto_install_started || state.install_timer.is_some() {
                return;
            }
            // Installing this version failed last time (verify_pending_update): trying again at every start
            // could restart the launcher over and over, so the bar's Install update is left to the player.
            if state.update_state.as_ref().is_some_and(|s| s.status == UpdateStatus::Failed && s.version == version) {
                drop(state);
                (self.log().warn)(&format!("Launcher update {version} failed to install last time: not installing it by itself"));
                return;
            }
        }
        self.install_attempt(version.to_string());
    }

    fn install_attempt(&self, version: String) {
        self.0.state.lock().unwrap().install_timer = None;
        if !self.0.settings.auto_update_launcher() {
            return;
        }
        let is_busy = self.0.is_busy.lock().unwrap().clone();
        if is_busy() {
            let this = self.clone();
            let timer = tokio::spawn(async move {
                tokio::time::sleep(js::timeout_duration(INSTALL_IDLE_POLL_MS)).await;
                this.install_attempt(version);
            });
            self.0.state.lock().unwrap().install_timer = Some(timer);
            return;
        }
        self.0.state.lock().unwrap().auto_install_started = true;
        // The installer shows an "Updating" banner and starts the new launcher (quitAndInstall(false,
        // true)); a launcher opened meanwhile is closed again (installer.nsh, bug report #219).
        (self.log().warn)(&format!("Launcher update {version} downloaded and nothing is running: installing it and restarting"));
        if let Err(err) = self.install_update() {
            // Not tried again by itself: the bar's Install update (and Download manually) remain.
            (self.log().error)(&format!("Installing launcher update {version} by itself failed: {}", err.stack()));
        }
    }

    /// Writes INSTALL_STARTED_FILE (the version downloaded); never fails, as the engine calls it in its install.
    pub fn mark_install_started(&self) {
        let version = self.0.settings.pending_update_version().or_else(|| self.0.state.lock().unwrap().logged_downloaded.clone());
        if let Err(err) = std::fs::write(&self.0.install_started_file, version.unwrap_or_default()) {
            let err = ppo_common::node_error::NodeError::from_io(&err, "open", &self.0.install_started_file);
            (self.log().warn)(&format!("Could not write {}: Error: {}", self.0.install_started_file, err));
        }
    }

    /// The version INSTALL_STARTED_FILE names (removing it), or `None` when no install was started.
    fn take_install_started(&self) -> Option<String> {
        let bytes = std::fs::read(&self.0.install_started_file).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let version = js::trim(&text).to_string();
        // rmSync(..., { force: true }): a file that is gone is no error (libuv's calls, ppo-common's `node_fs::rm_sync`).
        let options = ppo_common::node_fs::RmOptions { force: true, ..Default::default() };
        if let Err(err) = ppo_common::node_fs::rm_sync(std::path::Path::new(&self.0.install_started_file), options) {
            (self.log().warn)(&format!("Could not remove {}: Error: {}", self.0.install_started_file, err));
        }
        Some(version)
    }

    pub async fn verify_pending_update(&self) -> MainResult<()> {
        let current_version = self.0.env.version.clone();
        let pending_version = self.0.settings.pending_update_version();
        let install_started = self.take_install_started();

        let Some(pending_version) = pending_version.filter(|v| !v.is_empty()) else { return Ok(()) };

        if current_version == pending_version {
            (self.log().info)(&format!("Auto-update succeeded: version {current_version}"));
            self.0.state.lock().unwrap().update_state = Some(UpdateState { status: UpdateStatus::Succeeded, version: current_version });
        } else if self.0.marks_installs && install_started.is_none() {
            // Downloaded, then the launcher closed (or was ended) before installing it: nothing failed. The
            // start's check finds the download again, and Install update (or the install by itself) runs it.
            (self.log().warn)(&format!(
                "Launcher update {pending_version} was downloaded but not installed before the launcher closed: running {current_version} ({})",
                self.0.env.exec_path
            ));
        } else {
            // Where it runs from tells a launcher opened during the update (the install folder) from an
            // old copy somewhere else (bug report #219).
            (self.log().error)(&format!(
                "Auto-update FAILED: expected {pending_version}, running {current_version} ({}). Update file may have been missing, corrupted, or the installer was interrupted.",
                self.0.env.exec_path
            ));
            if self.0.env.platform == "win32" {
                (self.log().warn)(&describe_installer_log(&self.0.env.temp_dir));
            }
            self.0.state.lock().unwrap().update_state = Some(UpdateState { status: UpdateStatus::Failed, version: pending_version });
        }

        self.0.settings.clear_pending_update_version().await
    }

    pub fn get_update_state(&self) -> Option<UpdateState> {
        self.0.state.lock().unwrap().update_state.clone()
    }

    /// `_installUpdate()`.
    fn install_update(&self) -> MainResult<()> {
        if self.0.settings.pending_update_version().filter(|v| !v.is_empty()).is_none() {
            return Err(MainError::new("No update has been downloaded."));
        }
        self.0.engine.quit_and_install(false, true);
        Ok(())
    }

    /// The restart should happen at once. No timer of INSTALL_UPDATE_TIMEOUT_MS is raced against
    /// it: it could never win, as the install has settled by then.
    pub async fn quit_and_install(&self) -> MainResult<()> {
        let _ = INSTALL_UPDATE_TIMEOUT_MS;
        self.install_update()
    }

    /// Ends the timers (for a launcher that closes).
    pub fn stop(&self) {
        let mut state = self.0.state.lock().unwrap();
        for timer in [state.check_timer.take(), state.install_timer.take(), state.stall_timer.take(), state.retry_timer.take()].into_iter().flatten() {
            timer.abort();
        }
    }
}
