//! The main module's endpoints and events (their contract is launcher/src/main/ipc.ts), apart from the window's
//! (`showOpenDialog`, `openInNewBrowserWindow`, `onDragStart`) and the app's life's
//! (`takeBrawlLinks`, `getAppBootstrapSync`), which the app has ([`LEFT_TO_THE_APP`]).
//! `clearTempFolder` is here too.
//!
//! The managers of other modules, the app and its dialogs are traits and closures of [`MainSetup`].

use crate::app_updater::{AppUpdater, ProgressInfo};
use crate::check_iso::{iso_game_data_reader, GameDataDolphin, IsoChecker};
use crate::drawing_info::{describe_display_session, describe_displays, describe_gpu_status, DisplayLike};
use crate::error::{MainError, MainResult};
use crate::gpu_driver_events::{driver_events_text, kernel_gpu_events_text, xorg_log_paths, xorg_log_text};
use crate::logs_archive::{
    dolphin_user_files, emissary_files, folder_files, local_fields, logs_archive_buffer, mac_crash_reports, write_logs_archive, ArchiveFile,
    ArchiveSource, BUG_REPORT_MAX_FILE_BYTES, MAX_ARCHIVED_FILE_BYTES,
};
use crate::netplay_networks::{list_netplay_networks, NetplayNetwork};
use crate::network_diagnostics::{get_network_diagnostics, NetworkEnv};
use crate::network_report::{network_report_text, NetworkDiagnostics, PartialNetworkDiagnostics, BUG_REPORT_NETWORK_TIMEOUT_MS};
use futures::future::BoxFuture;
use ppo_common::js;
use ppo_common::js_payload;
use ppo_common::js_value::JsValue;
use ppo_common::types::IsoValidity;
use ppo_core::Scope;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_ipc::{Empty, Events, IpcError, Registry, Success};
use serde::Serialize;
use crate::port_check::{check_manual_port, ManualPortStatus};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LOG: Scope = Scope::new("main/listeners");

// main/ipc.ts
pub const CHECK_VALID_ISO: &str = "checkValidIso";
pub const DOWNLOAD_LOGS: &str = "downloadLogs";
pub const SEND_BUG_REPORT: &str = "sendBugReport";
pub const CHECK_FOR_UPDATE: &str = "checkForUpdate";
pub const REQUIRED_LAUNCHER_UPDATE: &str = "requiredLauncherUpdate";
pub const INSTALL_UPDATE: &str = "installUpdate";
pub const CLEAR_TEMP_FOLDER: &str = "clearTempFolder";
pub const RUN_NETWORK_DIAGNOSTICS: &str = "runNetworkDiagnostics";
pub const LIST_NETPLAY_NETWORKS: &str = "listNetplayNetworks";
pub const CHECK_MANUAL_PORT: &str = "checkManualPort";
pub const LIST_SYSTEM_FONTS: &str = "listSystemFonts";
pub const LAUNCHER_UPDATE_FOUND_EVENT: &str = "launcherupdate_found";
pub const LAUNCHER_UPDATE_DOWNLOADING_EVENT: &str = "launcherupdate_download";
pub const LAUNCHER_UPDATE_READY_EVENT: &str = "launcherupdate_ready";
pub const LAUNCHER_UPDATE_FAILED_EVENT: &str = "launcherupdate_failed";

/// The endpoints of main/ipc.ts that are the app's, not registered here.
pub const LEFT_TO_THE_APP: [&str; 6] = ["showOpenDialog", "openInNewBrowserWindow", "onDragStart", "takeBrawlLinks", "getAppBootstrapSync", "openTestAccount"];

/// The Dolphin manager, as the logs zip and system.txt read it. A folder that cannot be told is an
/// error with the Dolphin manager's own message.
pub trait DolphinManagerForMain: GameDataDolphin {
    /// `getInstallation(launchType).userFolder`.
    fn user_folder(&self, launch_type: DolphinLaunchType) -> MainResult<String>;
    /// `new BrawlbackFiles(path.join(netplayFolder(), BRAWLBACK_FOLDER), "").user`.
    fn brawlback_user_folder(&self) -> MainResult<String>;
    /// `path.join(netplayFolder(), EMISSARY_FOLDER, "UserData")`, and with EMISSARY_PLAYBACK_FOLDER
    /// before "UserData" for `playback`.
    fn emissary_user_data(&self, playback: bool) -> MainResult<String>;
    /// `renderUserFolder()`.
    fn render_user_folder(&self) -> MainResult<String>;
    /// `getDolphinExecutablePath(launchType)`.
    fn dolphin_executable_path(&self, launch_type: DolphinLaunchType) -> String;
    /// `cachedDolphinVersion(launchType)`.
    fn cached_dolphin_version(&self, launch_type: DolphinLaunchType) -> Option<String>;
    /// `describeSdCard(getInstallation(NETPLAY).sdCardImage)`.
    fn describe_sd_card(&self) -> BoxFuture<'static, String>;
}

/// The settings system.txt names, and the update's version kept for the next start.
pub trait SettingsForMain: Send + Sync {
    /// `settings.hardwareAcceleration`.
    fn hardware_acceleration(&self) -> bool;
    /// `settings.interfaceZoom` (undefined: 100).
    fn interface_zoom(&self) -> Option<f64>;
    /// Whether `settings.isoPath` is set.
    fn iso_path_set(&self) -> bool;
    /// "Network for online games": `a.b.c.d/prefix`, "" for Automatic.
    fn netplay_network(&self) -> String;
    /// `String(settings.launchGameOnPlay)`.
    fn launch_game_on_play(&self) -> String;
    /// `updateSetting("pendingUpdateVersion", version)`.
    fn set_pending_update_version(&self, version: String) -> BoxFuture<'static, MainResult<()>>;
}

/// `{ description, launcherVersion, platform }` of a bug report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BugReportRequest {
    pub description: String,
    pub launcher_version: String,
    pub platform: String,
}

/// Makes the report's logs zip when the accounts manager asks for it.
pub type LogsZip = Box<dyn FnOnce() -> BoxFuture<'static, MainResult<Vec<u8>>> + Send>;

pub trait AccountsForMain: Send + Sync {
    /// `accountsManager.sendBugReport(uid, req, logs)`: the `AccountsResult<BugReportSent>` as the page gets it.
    fn send_bug_report(&self, uid: Option<String>, req: BugReportRequest, logs: LogsZip) -> BoxFuture<'static, Value>;

    /// The same with `uid` and `description` as the page sent them (passed on unchecked). By
    /// default the typed call: a uid that is no text is none, a description that is no text its
    /// `String` (the accounts manager is to take the values as they are).
    fn send_bug_report_values(&self, uid: JsValue, req: BugReportRequestValues, logs: LogsZip) -> BoxFuture<'static, Value> {
        let uid = match uid {
            JsValue::String(uid) => Some(uid),
            _ => None,
        };
        let req = BugReportRequest { description: js_payload::string_of(&req.description), launcher_version: req.launcher_version, platform: req.platform };
        self.send_bug_report(uid, req, logs)
    }
}

/// `{ description, launcherVersion, platform }` of a bug report, the description as the page sent it.
#[derive(Debug, Clone, PartialEq)]
pub struct BugReportRequestValues {
    pub description: JsValue,
    pub launcher_version: String,
    pub platform: String,
}

/// `dialog.showSaveDialog`'s options, as `downloadLogs` gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDialogOptions {
    pub default_path: String,
    /// `filters`: (name, extensions).
    pub filters: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveDialogResult {
    pub canceled: bool,
    pub file_path: Option<String>,
}

/// What the app, its dialogs, the shell, the screens and the OS and process give this file.
pub trait AppForMain: Send + Sync {
    /// `process.platform`.
    fn platform(&self) -> String;
    /// `process.arch`.
    fn arch(&self) -> String;
    /// `app.getVersion()`.
    fn version(&self) -> String;
    /// `app.isPackaged`.
    fn is_packaged(&self) -> bool;
    /// `app.getPath("userData")`.
    fn user_data(&self) -> String;
    /// `app.getPath("logs")` (macOS only).
    fn logs_path(&self) -> String;
    /// `app.getPath("downloads")`.
    fn downloads_path(&self) -> String;
    /// `os.tmpdir()`.
    fn temp_dir(&self) -> String;
    /// `os.homedir()`.
    fn home_dir(&self) -> String;
    /// `getAppBootstrap(flags).operatingSystem`.
    fn operating_system(&self) -> String;
    /// `new Date().toString()`.
    fn date_string(&self) -> String;
    /// The web view's name and version.
    fn webview_version(&self) -> String;
    /// `os.cpus()`: the first one's model and how many there are.
    fn cpus(&self) -> (Option<String>, usize);
    /// `os.totalmem()`.
    fn total_memory(&self) -> f64;
    /// `(await app.getGPUInfo("basic")).gpuDevice ?? null`, null where it cannot be told.
    fn gpu_device(&self) -> BoxFuture<'static, Value>;
    /// `{ ...app.getGPUFeatureStatus() }`, `None` where there is none.
    fn gpu_feature_status(&self) -> Option<Value>;
    /// `process.env[name]`.
    fn env(&self, name: &str) -> Option<String>;
    /// `app.commandLine.getSwitchValue(name)`.
    fn switch_value(&self, name: &str) -> String;
    /// `screen.getAllDisplays()` and the display of the first visible window; `None` when reading them fails.
    fn displays(&self) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)>;
    /// Linux: the CPU's clocks and limits, the power profile, charger and battery, the AMD GPUs' power caps
    /// ([`crate::power_info::linux_power_line`]). Windows: the CPU's clocks and limit, the charger, battery and
    /// battery saver (`windows_power_line`). `None` elsewhere.
    fn power_state(&self) -> Option<String>;
    /// Linux: what decides which graphics driver Dolphin gets ([`crate::drawing_info::linux_graphics_setup`]). `None` elsewhere.
    fn graphics_setup(&self) -> Option<String> {
        None
    }
    fn show_save_dialog(&self, options: SaveDialogOptions) -> BoxFuture<'static, MainResult<SaveDialogResult>>;
    /// `shell.showItemInFolder(path)`.
    fn show_item_in_folder(&self, path: &str);
}

pub struct MainSetup {
    pub dolphin_manager: Arc<dyn DolphinManagerForMain>,
    pub settings: Arc<dyn SettingsForMain>,
    pub accounts: Arc<dyn AccountsForMain>,
    pub app_updater: AppUpdater,
    pub app: Arc<dyn AppForMain>,
    pub iso_checker: Arc<IsoChecker>,
    /// The network a check asks: `NetworkEnv::default()`.
    pub network: Arc<NetworkEnv>,
}

/// The update engine's events as the endpoints hear them, after the AppUpdater's own listeners: the
/// engine calls these (README.md, "What the app must feed").
#[derive(Clone)]
pub struct UpdateEvents {
    events: Events,
    settings: Arc<dyn SettingsForMain>,
    app_updater: AppUpdater,
}

impl UpdateEvents {
    /// "update-available".
    pub fn update_available(&self, version: &str) {
        self.app_updater.on_update_available(version);
        self.events.emit(LAUNCHER_UPDATE_FOUND_EVENT, serde_json::json!({ "version": version }));
    }

    /// "update-not-available".
    pub fn update_not_available(&self) {
        self.app_updater.on_update_not_available();
    }

    /// "download-progress".
    pub fn download_progress(&self, progress: &ProgressInfo) {
        self.app_updater.on_download_progress(progress);
        if progress.total != 0.0 {
            self.events.emit(LAUNCHER_UPDATE_DOWNLOADING_EVENT, serde_json::json!({ "progressPercent": progress.percent }));
        }
    }

    /// "update-downloaded". Call inside the tokio runtime.
    pub fn update_downloaded(&self, version: &str) {
        self.app_updater.on_update_downloaded(version);
        self.events.emit(LAUNCHER_UPDATE_READY_EVENT, Empty {});
        // Installing needs pendingUpdateVersion (and the next start checks it), so it is written first.
        let (saved, app_updater, version) = (self.settings.set_pending_update_version(version.to_string()), self.app_updater.clone(), version.to_string());
        tokio::spawn(async move {
            match saved.await {
                Ok(()) => app_updater.install_when_idle(&version),
                Err(err) => LOG.error(err.stack()),
            }
        });
    }

    /// `ipc_launcherUpdateFailedEvent`: what [`crate::app_updater::UpdaterEnv::failed_event`] is.
    pub fn failed_event(events: Events) -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(move || events.emit(LAUNCHER_UPDATE_FAILED_EVENT, Empty {}))
    }
}

/// `{ path: isoPath, valid }`: the key is always there, its value undefined when the page gave none.
#[derive(Serialize)]
struct CheckedIso {
    #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
    path: Option<Value>,
    valid: IsoValidity,
}

#[derive(Serialize)]
struct InstallUpdateResult {
    success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn rejection(err: MainError) -> IpcError {
    IpcError::new(err.message)
}

/// `String(value)` of a JSON value.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::String(s) => s.clone(),
        Value::Number(n) => js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

/// Registers the module's endpoints; the answer is told the update engine's events.
pub fn setup(registry: &mut Registry, events: Events, deps: MainSetup) -> UpdateEvents {
    let deps = Arc::new(deps);

    // Every endpoint takes the bridge's value (handle_wire), any payload, and rejects with
    // the endpoint wrapper's BigInt error after the handler (js_payload::hashed).
    let d = deps.clone();
    registry.handle_wire(CHECK_VALID_ISO, move |raw: Value| {
        let d = d.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ path: isoPath })`
            let path = js_payload::destructure(&payload, "path")?;
            // Make sure we have a valid path
            if !js_payload::truthy(&path) {
                return js_payload::hashed(&payload, CheckedIso { path: Some(path.to_wire()), valid: IsoValidity::Unvalidated });
            }
            let valid = match &path {
                JsValue::String(iso_path) => {
                    let dolphin: Arc<dyn GameDataDolphin> = d.dolphin_manager.clone();
                    d.iso_checker.check_iso(iso_path, iso_game_data_reader(dolphin)).await
                }
                other => d.iso_checker.check_iso_not_text(&js_payload::string_of(other), &js_payload::received(other)),
            };
            js_payload::hashed(&payload, CheckedIso { path: Some(path.to_wire()), valid })
        }
    });

    let d = deps.clone();
    registry.handle_wire(DOWNLOAD_LOGS, move |raw: Value| {
        let d = d.clone();
        async move {
            let answer = download_logs(&d).await?;
            js_payload::hashed(&js_payload::of(&raw), answer)
        }
    });
    async fn download_logs(d: &Arc<MainSetup>) -> Result<Value, IpcError> {
        {
            // format(new Date(), "yyyy-MM-dd-HHmm")
            let [year, month, day, hours, minutes, _] = local_fields(js::date_now());
            let stamp = format!("{year:04}-{month:02}-{day:02}-{hours:02}{minutes:02}");
            let chosen = d
                .app
                .show_save_dialog(SaveDialogOptions {
                    default_path: node_path::join(&[&d.app.downloads_path(), &format!("brawl-online-logs-{stamp}.zip")]),
                    filters: vec![("Zip".to_string(), vec!["zip".to_string()])],
                })
                .await
                .map_err(rejection)?;
            let Some(file_path) = chosen.file_path.filter(|p| !chosen.canceled && !p.is_empty()) else {
                return Ok(serde_json::json!({ "path": null }));
            };
            write_logs_archive(&file_path, log_files(d).await, MAX_ARCHIVED_FILE_BYTES).await.map_err(rejection)?;
            d.app.show_item_in_folder(&file_path);
            Ok(serde_json::json!({ "path": file_path }))
        }
    }

    let d = deps.clone();
    registry.handle_wire(SEND_BUG_REPORT, move |raw: Value| {
        let d = d.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ uid, description })`: passed on as they came.
            let uid = js_payload::destructure(&payload, "uid")?;
            let description = js_payload::prop(&payload, "description");
            // Runs while the report's text is sent; the zip waits for it up to BUG_REPORT_NETWORK_TIMEOUT_MS.
            let network = tokio::spawn(bug_report_network_text(d.network.clone()));
            let req = BugReportRequestValues {
                description,
                launcher_version: format!("{}{}", d.app.version(), if d.app.is_packaged() { "" } else { " (development)" }),
                platform: format!("{} {}", d.app.operating_system(), d.app.arch()),
            };
            let for_logs = d.clone();
            let logs: LogsZip = Box::new(move || {
                Box::pin(async move {
                    let mut files = log_files(&for_logs).await;
                    let text = network.await.map_err(|err| MainError::new(err.to_string()))?;
                    files.push(ArchiveFile { name: "network.txt".to_string(), source: ArchiveSource::Text(text) });
                    logs_archive_buffer(files, BUG_REPORT_MAX_FILE_BYTES).await
                })
            });
            let sent = d.accounts.send_bug_report_values(uid, req, logs).await;
            if sent["ok"] != Value::Bool(true) {
                LOG.warn(format!("Bug report not sent: {}", js_string(&sent["error"]["message"])));
            } else if sent["value"]["logsSent"].as_bool() == Some(true) {
                LOG.info(format!("Bug report #{} sent with its logs", js_string(&sent["value"]["id"])));
            } else {
                let logs_error = sent["value"].get("logsError").map(js_string).unwrap_or_else(|| "undefined".to_string());
                LOG.warn(format!("Bug report #{} sent, its logs not: {logs_error}", js_string(&sent["value"]["id"])));
            }
            js_payload::hashed(&payload, sent)
        }
    });

    let d = deps.clone();
    registry.handle_wire(INSTALL_UPDATE, move |raw: Value| {
        let d = d.clone();
        async move {
            LOG.info("Installing update via quitAndInstall");
            let answer = match d.app_updater.quit_and_install().await {
                Ok(()) => InstallUpdateResult { success: true, error: None },
                Err(err) => {
                    LOG.error(format!("Failed to install update: {}", err.stack()));
                    InstallUpdateResult { success: false, error: Some(err.message) }
                }
            };
            js_payload::hashed(&js_payload::of(&raw), answer)
        }
    });

    let d = deps.clone();
    registry.handle_wire(CHECK_FOR_UPDATE, move |raw: Value| {
        let d = d.clone();
        async move {
            let update_available = d.app_updater.check_for_updates(true).await.map_err(rejection)?;
            js_payload::hashed(&js_payload::of(&raw), serde_json::json!({ "updateAvailable": update_available }))
        }
    });

    let d = deps.clone();
    registry.handle_wire(REQUIRED_LAUNCHER_UPDATE, move |raw: Value| {
        let d = d.clone();
        async move { js_payload::hashed(&js_payload::of(&raw), serde_json::json!({ "version": d.app_updater.required_update().await })) }
    });

    let d = deps.clone();
    registry.handle_wire(CLEAR_TEMP_FOLDER, move |raw: Value| {
        let d = d.clone();
        async move {
            if let Err(err) = clear_temp_folder(&d.app.user_data()) {
                LOG.error(err.stack());
                return Err(rejection(err));
            }
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });

    let d = deps.clone();
    registry.handle_wire(RUN_NETWORK_DIAGNOSTICS, move |raw: Value| {
        let d = d.clone();
        async move {
            let found = Arc::new(Mutex::new(PartialNetworkDiagnostics::default()));
            let result: NetworkDiagnostics = get_network_diagnostics(&d.network, found).await;
            js_payload::hashed(&js_payload::of(&raw), result)
        }
    });

    registry.handle_wire(LIST_NETPLAY_NETWORKS, move |raw: Value| async move {
        #[derive(Serialize)]
        struct Networks {
            networks: Vec<NetplayNetwork>,
        }
        js_payload::hashed(&js_payload::of(&raw), Networks { networks: list_netplay_networks() })
    });

    // "Manual Port Forward": whether the port is open from the outside.
    // One at a time: a second one at once would find the port in use by the first.
    let (network, settings, one_at_a_time) = (deps.network.clone(), deps.settings.clone(), Arc::new(tokio::sync::Mutex::new(())));
    registry.handle_wire(CHECK_MANUAL_PORT, move |raw: Value| {
        #[derive(Serialize)]
        struct Checked {
            status: ManualPortStatus,
        }
        let (network, settings, one_at_a_time) = (network.clone(), settings.clone(), one_at_a_time.clone());
        async move {
            let _turn = one_at_a_time.lock().await;
            let port = ppo_common::manual_port::normalize_manual_port(&raw).port;
            let status = check_manual_port(&network, port, &settings.netplay_network()).await;
            js_payload::hashed(&js_payload::of(&raw), Checked { status })
        }
    });

    // The installed fonts for the theme picker's Pick Your Own list; the first call reads them (off the runtime).
    registry.handle_wire(LIST_SYSTEM_FONTS, move |raw: Value| async move {
        #[derive(Serialize)]
        struct Fonts {
            families: Vec<String>,
        }
        let families = tokio::task::spawn_blocking(crate::system_fonts::system_font_families).await.unwrap_or_default();
        js_payload::hashed(&js_payload::of(&raw), Fonts { families })
    });

    UpdateEvents { events, settings: deps.settings.clone(), app_updater: deps.app_updater.clone() }
}

/// `clearTempFolder`: `<userData>/temp` emptied.
pub fn clear_temp_folder(user_data: &str) -> MainResult<()> {
    let tmp_dir = node_path::join(&[user_data, "temp"]);
    let node_error = |err: std::io::Error, call: &str| {
        let err = ppo_common::node_error::NodeError::from_io(&err, call, &tmp_dir);
        MainError { message: err.message, code: Some(err.code) }
    };
    // rm(tmpDir, { recursive: true, force: true }): libuv's calls (ppo-common's `node_fs::rm_blocking`)
    let options = ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
    if let Err(err) = ppo_common::node_fs::rm_blocking(std::path::Path::new(&tmp_dir), options) {
        return Err(MainError { message: err.message, code: Some(err.code) });
    }
    ppo_common::fs_stat::create_dir_all(&tmp_dir).map_err(|err| node_error(err, "mkdir"))
}

/// The network check for a bug report's network.txt; never fails.
async fn bug_report_network_text(network: Arc<NetworkEnv>) -> String {
    // What the check has found so far, written as it is if the timeout comes first.
    let found = Arc::new(Mutex::new(PartialNetworkDiagnostics::default()));
    let seen = found.clone();
    // (The check goes on when the wait for it is over.)
    let check = tokio::spawn(async move { get_network_diagnostics(&network, seen).await });
    match tokio::time::timeout(Duration::from_millis(BUG_REPORT_NETWORK_TIMEOUT_MS), check).await {
        Ok(Ok(result)) => network_report_text(Some(&PartialNetworkDiagnostics::from(result)), None),
        Ok(Err(err)) => network_report_text(None, Some(&err.to_string())),
        Err(_) => {
            let found = found.lock().unwrap().clone();
            network_report_text(Some(&found), None)
        }
    }
}

/// What a logs zip holds: system.txt, the launcher's logs, and the Dolphins' (netplay, playback, render) logs and config files.
pub async fn log_files(deps: &MainSetup) -> Vec<ArchiveFile> {
    let app = &deps.app;
    let platform = app.platform();
    let is_mac = platform == "darwin";
    let text = |name: &str, text: String| ArchiveFile { name: name.to_string(), source: ArchiveSource::Text(text) };
    // The app name is set before logging starts, so dev and packaged builds agree.
    let logs_folder = if is_mac { app.logs_path() } else { node_path::resolve(&[&app.user_data(), "logs"]) };
    let mut files = vec![text("system.txt", system_info(deps).await)];
    files.extend(folder_files(&logs_folder, "launcher"));
    // Whether the graphics driver reset (bug report #364: EmissaryRecomp closed on a lost Vulkan device).
    if platform == "win32" {
        files.push(text("gpu-driver-events.txt", driver_events_text().await));
        // The last update's installer log, also when the update came up on the new version (bug report
        // #448: an update that left the old Dolphin.exe in the bundle). None when there is none.
        files.push(ArchiveFile {
            name: "launcher/update.log".to_string(),
            source: ArchiveSource::Path(node_path::join(&[&app.temp_dir(), &crate::app_updater::installer_log_file()])),
        });
    }
    // And on Linux, which program's GPU work hung the GPU (bug report #412: Mesa closed Dolphin, "context is lost").
    if platform == "linux" {
        files.push(text("gpu-driver-events.txt", kernel_gpu_events_text().await));
        // NVIDIA's X11 driver logs to the X server's log (bug report #960).
        let paths = xorg_log_paths(&app.home_dir(), &app.env("DISPLAY").unwrap_or_default());
        if let Some(log) = xorg_log_text(&paths, std::fs::read_to_string("/proc/uptime").ok().as_deref()) {
            files.push(text("xorg-log.txt", log));
        }
    }
    // What macOS saw of a crash (bug report #366: Dolphin crashed at start, before its log).
    if is_mac {
        files.extend(mac_crash_reports(&node_path::join(&[&app.home_dir(), "Library", "Logs", "DiagnosticReports"]), "crash-reports", js::date_now()));
    }
    let dolphin = &deps.dolphin_manager;
    for (launch_type, zip_folder) in [(DolphinLaunchType::Netplay, "netplay-dolphin"), (DolphinLaunchType::Playback, "playback-dolphin")] {
        match dolphin.user_folder(launch_type) {
            Ok(user_folder) => files.extend(dolphin_user_files(&user_folder, zip_folder)),
            Err(err) => LOG.error(format!("Could not find the {} Dolphin's User folder:  {}", launch_type.as_str(), err.stack())),
        }
    }
    // Brawlback's Dolphin (Settings > Add-ons): its last two matches' logs (bug report #427: a match that never connected).
    match dolphin.brawlback_user_folder() {
        Ok(user) => files.extend(dolphin_user_files(&user, "brawlback-dolphin")),
        Err(err) => LOG.error(format!("Could not read Brawlback's Dolphin's logs:  {}", err.stack())),
    }
    // EmissaryRecomp (Settings > Add-ons): its last runs' logs and the crash dumps of the core in it;
    // then its replays and spectated games, whose core is the playback Dolphin's.
    let emissary = || -> MainResult<Vec<ArchiveFile>> {
        let mut found = emissary_files(
            &dolphin.emissary_user_data(false)?,
            &dolphin.user_folder(DolphinLaunchType::Netplay)?,
            "emissary-recomp",
            BUG_REPORT_MAX_FILE_BYTES,
        );
        found.extend(emissary_files(
            &dolphin.emissary_user_data(true)?,
            &dolphin.user_folder(DolphinLaunchType::Playback)?,
            "emissary-recomp-playback",
            BUG_REPORT_MAX_FILE_BYTES,
        ));
        Ok(found)
    };
    match emissary() {
        Ok(found) => files.extend(found),
        Err(err) => LOG.error(format!("Could not read EmissaryRecomp's logs:  {}", err.stack())),
    }
    // The render Dolphin (highlights and replays rendered to video) has a User folder of its own.
    match dolphin.render_user_folder() {
        Ok(user) => files.extend(dolphin_user_files(&user, "render-dolphin")),
        Err(err) => LOG.error(format!("Could not find the render Dolphin's User folder:  {}", err.stack())),
    }
    files
}

/// system.txt in the logs zip: versions, machine and the settings that change how Dolphin starts.
pub async fn system_info(deps: &MainSetup) -> String {
    let (app, settings, dolphin) = (&deps.app, &deps.settings, &deps.dolphin_manager);
    let (cpu_model, cpu_count) = app.cpus();
    let gpu = app.gpu_device().await;
    let dolphin_line = |launch_type: DolphinLaunchType| {
        format!(
            "{} ({})",
            dolphin.dolphin_executable_path(launch_type),
            dolphin.cached_dolphin_version(launch_type).unwrap_or_else(|| "version unknown".to_string())
        )
    };
    let mut lines: Vec<(&str, String)> = vec![
        ("Created", app.date_string()),
        ("Launcher", format!("{}{}", app.version(), if app.is_packaged() { "" } else { " (development)" })),
        ("Web view", app.webview_version()),
        ("OS", app.operating_system()),
        ("Arch", app.arch()),
        ("CPU", format!("{} ({} threads)", cpu_model.unwrap_or_else(|| "unknown".to_string()), cpu_count)),
        ("Memory", format!("{} GiB", js::number_to_string(js::math_round(app.total_memory() / 2f64.powi(30))))),
        ("GPU", ppo_dolphin_base::js::json_stringify_value(&gpu)),
        // How the window is drawn (bug report #626: a lagging window on Linux under Hyprland).
        ("Hardware acceleration", if settings.hardware_acceleration() { "on" } else { "off (Settings > Advanced)" }.to_string()),
        ("Chromium GPU status", describe_gpu_status(app.gpu_feature_status().as_ref())),
    ];
    // On Linux, Wayland or X11 (bug report #626).
    if app.platform() == "linux" {
        lines.push(("Display session", describe_display_session(&|name| app.env(name), &|name| app.switch_value(name))));
    }
    if let Some(graphics) = app.graphics_setup() {
        lines.push(("Graphics setup", graphics));
    }
    lines.push((
        "Displays",
        app.displays().map(|(all, own)| describe_displays(&all, own.as_ref())).unwrap_or_else(|| "unknown".to_string()),
    ));
    // What held the PC's clocks down (bug report #814: a ROG Ally on SteamOS ran the game at half speed).
    if let Some(power) = app.power_state() {
        lines.push(("Power", power));
    }
    lines.push(("Interface size", format!("{} %", js::number_to_string(settings.interface_zoom().unwrap_or(100.0)))));
    lines.push(("Netplay Dolphin", dolphin_line(DolphinLaunchType::Netplay)));
    lines.push(("Playback Dolphin", dolphin_line(DolphinLaunchType::Playback)));
    lines.push(("Disc image set", if settings.iso_path_set() { "yes" } else { "no" }.to_string()));
    lines.push(("Launch game on Play", settings.launch_game_on_play()));
    // P+'s card, the plugin written into it (bug report #230: one the game could not read to its end).
    lines.push(("SD card", dolphin.describe_sd_card().await));
    lines.into_iter().map(|(label, value)| format!("{label}: {value}\n")).collect()
}

/// `new Date(ms).toString()` with the zone's name given ("Central European Standard Time"), for
/// [`AppForMain::date_string`]: `Mon Dec 14 2026 10:11:12 GMT+0100 (Central European Standard Time)`.
pub fn js_date_string(ms: f64, zone_name: &str) -> String {
    use chrono::{Datelike, Local, Offset, TimeZone, Timelike};
    let Some(date) = Local.timestamp_millis_opt(ms.floor() as i64).single() else { return "Invalid Date".to_string() };
    let offset = date.offset().fix().local_minus_utc() / 60;
    let (sign, offset) = if offset < 0 { ('-', -offset) } else { ('+', offset) };
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!(
        "{} {} {:02} {:04} {:02}:{:02}:{:02} GMT{sign}{:02}{:02} ({zone_name})",
        DAYS[date.weekday().num_days_from_sunday() as usize],
        MONTHS[date.month0() as usize],
        date.day(),
        date.year(),
        date.hour(),
        date.minute(),
        date.second(),
        offset / 60,
        offset % 60
    )
}
