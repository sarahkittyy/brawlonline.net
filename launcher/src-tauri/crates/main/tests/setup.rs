//! The endpoints `setup` registers, run with stand-ins for the other modules' managers, the app and
//! the network (nothing here leaves the PC).

mod common;

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_core::Platform;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_base::DolphinResult;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_main::app_updater::{AppUpdater, EngineCheck, EngineConfig, ProgressInfo, UpdateEngine, UpdaterEnv, UpdaterLog, UpdaterSettings};
use ppo_main::check_iso::{GameDataDolphin, IsoChecker};
use ppo_main::drawing_info::DisplayLike;
use ppo_main::net::default_gateway::{GatewayError, Spawner};
use ppo_main::net::nat_api::NatTargets;
use ppo_main::network_diagnostics::NetworkEnv;
use ppo_main::setup::{
    clear_temp_folder, js_date_string, setup, system_info, AccountsForMain, AppForMain, BugReportRequest, DolphinManagerForMain, LogsZip, MainSetup,
    SaveDialogOptions, SaveDialogResult, SettingsForMain, UpdateEvents, LEFT_TO_THE_APP,
};
use ppo_main::{MainError, MainResult};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct FakeDolphin(String);

impl GameDataDolphin for FakeDolphin {
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>> {
        async { Ok(()) }.boxed()
    }
    fn dolphin_tool_path(&self) -> String {
        "dolphin-tool".to_string()
    }
}

impl DolphinManagerForMain for FakeDolphin {
    fn user_folder(&self, launch_type: DolphinLaunchType) -> MainResult<String> {
        Ok(format!("{}/{}/User", self.0, launch_type.as_str()))
    }
    fn brawlback_user_folder(&self) -> MainResult<String> {
        Err(MainError::new("no Brawlback"))
    }
    fn emissary_user_data(&self, playback: bool) -> MainResult<String> {
        Ok(format!("{}/emissary{}/UserData", self.0, if playback { "/playback" } else { "" }))
    }
    fn render_user_folder(&self) -> MainResult<String> {
        Ok(format!("{}/render/User", self.0))
    }
    fn dolphin_executable_path(&self, launch_type: DolphinLaunchType) -> String {
        format!("/dolphins/{}/Dolphin.exe", launch_type.as_str())
    }
    fn cached_dolphin_version(&self, launch_type: DolphinLaunchType) -> Option<String> {
        (launch_type == DolphinLaunchType::Netplay).then(|| "0.2.44".to_string())
    }
    fn describe_sd_card(&self) -> BoxFuture<'static, String> {
        async { "2 GB, plugin 0.2.44".to_string() }.boxed()
    }
}

#[derive(Default)]
struct FakeSettings {
    pending: Mutex<Option<String>>,
}

impl SettingsForMain for FakeSettings {
    fn hardware_acceleration(&self) -> bool {
        false
    }
    fn interface_zoom(&self) -> Option<f64> {
        None
    }
    fn netplay_network(&self) -> String {
        String::new()
    }
    fn iso_path_set(&self) -> bool {
        true
    }
    fn launch_game_on_play(&self) -> String {
        "true".to_string()
    }
    fn set_pending_update_version(&self, version: String) -> BoxFuture<'static, MainResult<()>> {
        *self.pending.lock().unwrap() = Some(version);
        async { Ok(()) }.boxed()
    }
}

impl UpdaterSettings for FakeSettings {
    fn auto_update_launcher(&self) -> bool {
        true
    }
    fn pending_update_version(&self) -> Option<String> {
        self.pending.lock().unwrap().clone()
    }
    fn clear_pending_update_version(&self) -> BoxFuture<'static, MainResult<()>> {
        *self.pending.lock().unwrap() = None;
        async { Ok(()) }.boxed()
    }
}

#[derive(Default)]
struct FakeEngine {
    calls: Mutex<Vec<String>>,
}

impl UpdateEngine for FakeEngine {
    fn configure(&self, _config: EngineConfig) {}
    fn has_install(&self) -> bool {
        true
    }
    fn check_for_updates(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        self.calls.lock().unwrap().push("check".to_string());
        async { Ok(Some(EngineCheck { is_update_available: true, download: None })) }.boxed()
    }
    fn check_for_updates_and_notify(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        self.calls.lock().unwrap().push("check and notify".to_string());
        async { Ok(Some(EngineCheck { is_update_available: true, download: None })) }.boxed()
    }
    fn quit_and_install(&self, is_silent: bool, is_force_run_after: bool) {
        self.calls.lock().unwrap().push(format!("quit {is_silent} {is_force_run_after}"));
    }
    fn close_connections(&self) -> BoxFuture<'static, Result<(), String>> {
        async { Ok(()) }.boxed()
    }
}

struct FakeAccounts {
    requests: Mutex<Vec<(Option<String>, BugReportRequest)>>,
    zips: Mutex<Vec<Vec<u8>>>,
}

impl AccountsForMain for FakeAccounts {
    fn send_bug_report(&self, uid: Option<String>, req: BugReportRequest, logs: LogsZip) -> BoxFuture<'static, Value> {
        self.requests.lock().unwrap().push((uid, req));
        let zip = logs();
        async move {
            match zip.await {
                Ok(bytes) => json!({ "ok": true, "value": { "id": 12, "logsSent": true, "bytes": bytes.len() } }),
                Err(err) => json!({ "ok": true, "value": { "id": 12, "logsSent": false, "logsError": err.message } }),
            }
        }
        .boxed()
    }
}

struct FakeApp {
    dir: String,
    platform: &'static str,
    save_as: Mutex<Option<String>>,
    dialogs: Mutex<Vec<SaveDialogOptions>>,
    shown: Mutex<Vec<String>>,
}

impl AppForMain for FakeApp {
    fn platform(&self) -> String {
        self.platform.to_string()
    }
    fn arch(&self) -> String {
        "x64".to_string()
    }
    fn version(&self) -> String {
        "0.2.46".to_string()
    }
    fn is_packaged(&self) -> bool {
        false
    }
    fn user_data(&self) -> String {
        format!("{}/userData", self.dir)
    }
    fn logs_path(&self) -> String {
        format!("{}/Library/Logs/Brawl Online", self.dir)
    }
    fn downloads_path(&self) -> String {
        format!("{}/Downloads", self.dir)
    }
    fn temp_dir(&self) -> String {
        format!("{}/tmp", self.dir)
    }
    fn home_dir(&self) -> String {
        self.dir.clone()
    }
    fn operating_system(&self) -> String {
        "Windows 11".to_string()
    }
    fn date_string(&self) -> String {
        "Mon Dec 14 2026 10:11:12 GMT+0100 (Central European Standard Time)".to_string()
    }
    fn webview_version(&self) -> String {
        "WebView2 131.0".to_string()
    }
    fn cpus(&self) -> (Option<String>, usize) {
        (Some("AMD Ryzen 7 5800X 8-Core Processor".to_string()), 16)
    }
    fn total_memory(&self) -> f64 {
        34_276_925_440.0
    }
    fn gpu_device(&self) -> BoxFuture<'static, Value> {
        async { json!([{ "active": true, "vendorId": 4318, "deviceId": 9988 }]) }.boxed()
    }
    fn gpu_feature_status(&self) -> Option<Value> {
        Some(json!({ "webgl": "enabled", "gpu_compositing": "enabled", "Vulkan": "disabled_off" }))
    }
    fn env(&self, name: &str) -> Option<String> {
        (name == "XDG_SESSION_TYPE").then(|| "wayland".to_string())
    }
    fn switch_value(&self, _name: &str) -> String {
        String::new()
    }
    fn displays(&self) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)> {
        let display = DisplayLike { id: 1.0, width: 2560.0, height: 1440.0, scale_factor: 1.25, display_frequency: Some(143.9) };
        Some((vec![display.clone()], Some(display)))
    }
    fn power_state(&self) -> Option<String> {
        (self.platform == "linux").then(|| "CPU limit 1600 of 4900 MHz; platform profile low-power".to_string())
    }
    fn show_save_dialog(&self, options: SaveDialogOptions) -> BoxFuture<'static, MainResult<SaveDialogResult>> {
        self.dialogs.lock().unwrap().push(options);
        let chosen = self.save_as.lock().unwrap().clone();
        async move { Ok(SaveDialogResult { canceled: chosen.is_none(), file_path: chosen }) }.boxed()
    }
    fn show_item_in_folder(&self, path: &str) {
        self.shown.lock().unwrap().push(path.to_string());
    }
}

struct NoGateway;

impl Spawner for NoGateway {
    fn spawn(&self, _cmds: Vec<String>, _input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async { Err(GatewayError("no program".to_string())) })
    }
}

/// A network where no name resolves and no program runs: the check fails at once, on this PC alone.
fn no_network() -> NetworkEnv {
    NetworkEnv {
        matchmaking: ("mm.test".to_string(), 1),
        stun_servers: [("stun-a.test".to_string(), 1), ("stun-b.test".to_string(), 1)],
        lookup: Arc::new(|_| Box::pin(async { Err(std::io::Error::other("ENOTFOUND")) })),
        nat_targets: NatTargets { ssdp: "127.0.0.1:9".parse().unwrap(), pmp_client_port: 0, pmp_server_port: 9 },
        platform: Platform::Linux,
        spawner: Arc::new(NoGateway),
        addresses: Arc::new(Vec::new),
        count_hops: Arc::new(|_| panic!("no address to trace")),
    }
}

struct Rig {
    _scratch: common::Scratch,
    dir: String,
    registry: Registry,
    recorded: Arc<RecordedEvents>,
    update_events: UpdateEvents,
    engine: Arc<FakeEngine>,
    settings: Arc<FakeSettings>,
    accounts: Arc<FakeAccounts>,
    app: Arc<FakeApp>,
    deps_for_text: MainSetup,
}

fn rig(platform: &'static str) -> Rig {
    let scratch = common::Scratch::new("main-setup-");
    let dir = scratch.0.to_string_lossy().replace('\\', "/");
    let recorded = RecordedEvents::new();
    let events = Events::new(recorded.clone());
    let engine = Arc::new(FakeEngine::default());
    let settings = Arc::new(FakeSettings::default());
    let accounts = Arc::new(FakeAccounts { requests: Mutex::new(Vec::new()), zips: Mutex::new(Vec::new()) });
    let app = Arc::new(FakeApp { dir: dir.clone(), platform, save_as: Mutex::new(None), dialogs: Mutex::new(Vec::new()), shown: Mutex::new(Vec::new()) });
    let quiet: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_| ());
    let env = UpdaterEnv {
        platform: "linux".to_string(),
        is_packaged: false,
        version: "0.2.46".to_string(),
        exec_path: "/opt/launcher".to_string(),
        state_dir: format!("{dir}/userData"),
        temp_dir: format!("{dir}/tmp"),
        updates_url: "https://example.test/updates".to_string(),
        updates_url_overridden: false,
        now: Arc::new(ppo_common::js::date_now),
        log: UpdaterLog { debug: quiet.clone(), info: quiet.clone(), warn: quiet.clone(), error: quiet },
        failed_event: UpdateEvents::failed_event(events.clone()),
    };
    let app_updater = AppUpdater::new(engine.clone(), settings.clone(), env);
    let deps = || MainSetup {
        dolphin_manager: Arc::new(FakeDolphin(dir.clone())),
        settings: settings.clone(),
        accounts: accounts.clone(),
        app_updater: app_updater.clone(),
        app: app.clone(),
        iso_checker: Arc::new(IsoChecker::new(format!("{dir}/userData"), events.clone())),
        network: Arc::new(no_network()),
    };
    let mut registry = Registry::new();
    let update_events = setup(&mut registry, events.clone(), deps());
    let deps_for_text = deps();
    Rig { _scratch: scratch, dir, registry, recorded, update_events, engine, settings, accounts, app, deps_for_text }
}

async fn invoke(rig: &Rig, channel: &str, payload: Value) -> Result<Value, String> {
    rig.registry.invoke(channel, payload).expect("a handler").await.map_err(|err| err.js_string())
}

async fn flush() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn the_modules_endpoints_are_registered_and_the_apps_are_left() {
    let rig = rig("win32");
    let mut channels = rig.registry.channels();
    channels.sort();
    assert_eq!(
        channels,
        [
            "checkForUpdate",
            "checkManualPort",
            "checkValidIso",
            "clearTempFolder",
            "downloadLogs",
            "installUpdate",
            "listNetplayNetworks",
            "listSystemFonts",
            "requiredLauncherUpdate",
            "runNetworkDiagnostics",
            "sendBugReport"
        ]
    );
    for channel in LEFT_TO_THE_APP {
        assert!(!rig.registry.has(channel) && !rig.registry.has_sync(channel) && !rig.registry.has_send(channel), "{channel}");
    }
}

#[tokio::test]
async fn system_txt_has_its_lines_in_order() {
    let text = system_info(&rig("linux").deps_for_text).await;
    assert_eq!(
        text,
        "Created: Mon Dec 14 2026 10:11:12 GMT+0100 (Central European Standard Time)\n\
         Launcher: 0.2.46 (development)\n\
         Web view: WebView2 131.0\n\
         OS: Windows 11\n\
         Arch: x64\n\
         CPU: AMD Ryzen 7 5800X 8-Core Processor (16 threads)\n\
         Memory: 32 GiB\n\
         GPU: [{\"active\":true,\"vendorId\":4318,\"deviceId\":9988}]\n\
         Hardware acceleration: off (Settings > Advanced)\n\
         Chromium GPU status: gpu_compositing enabled, Vulkan disabled_off, webgl enabled\n\
         Display session: session wayland, desktop -, WAYLAND_DISPLAY unset, DISPLAY unset, --ozone-platform -, --ozone-platform-hint -, \
         ELECTRON_OZONE_PLATFORM_HINT -\n\
         Displays: 2560x1440 at 1.25x 144 Hz (the window's)\n\
         Power: CPU limit 1600 of 4900 MHz; platform profile low-power\n\
         Interface size: 100 %\n\
         Netplay Dolphin: /dolphins/netplay/Dolphin.exe (0.2.44)\n\
         Playback Dolphin: /dolphins/playback/Dolphin.exe (version unknown)\n\
         Disc image set: yes\n\
         Launch game on Play: true\n\
         SD card: 2 GB, plugin 0.2.44\n"
    );
    // Only Linux has the session's line.
    let windows = system_info(&rig("win32").deps_for_text).await;
    assert!(!windows.contains("Display session") && !windows.contains("Power:"));
}

#[test]
fn a_dates_text_is_javascripts() {
    let text = js_date_string(1_797_239_472_000.0, "Some Zone Time");
    let script = "process.stdout.write(new Date(Number(process.argv[1])).toString().replace(/\\(.*\\)/, '(Some Zone Time)'))";
    let Some(node) = common::node_eval(script, &["1797239472000"]) else { return };
    assert_eq!(text, node);
}

#[tokio::test]
async fn an_update_is_told_to_the_page_kept_for_the_next_start_and_installed_once_idle() {
    let rig = rig("win32");
    rig.update_events.update_available("0.2.47");
    rig.update_events.download_progress(&ProgressInfo { total: 0.0, transferred: 0.0, percent: 0.0 });
    rig.update_events.download_progress(&ProgressInfo { total: 200.0, transferred: 25.0, percent: 12.5 });
    rig.update_events.update_downloaded("0.2.47");
    flush().await;
    ppo_common::assert_json_eq!(
        rig.recorded.take(),
        vec![
            ("launcherupdate_found".to_string(), json!({ "version": "0.2.47" })),
            ("launcherupdate_download".to_string(), json!({ "progressPercent": 12.5 })),
            ("launcherupdate_ready".to_string(), json!({})),
        ]
    );
    assert_eq!(rig.settings.pending.lock().unwrap().as_deref(), Some("0.2.47"));
    // Auto updates are on and nothing runs: installed at once, not silently, the new launcher started after.
    assert_eq!(*rig.engine.calls.lock().unwrap(), ["quit false true"]);
    assert_eq!(invoke(&rig, "requiredLauncherUpdate", json!({})).await, Ok(json!({ "version": "0.2.47" })));
    UpdateEvents::failed_event(Events::new(rig.recorded.clone()))();
    ppo_common::assert_json_eq!(rig.recorded.take(), vec![("launcherupdate_failed".to_string(), json!({}))]);
}

#[tokio::test]
async fn the_update_endpoints_answer() {
    let rig = rig("win32");
    assert_eq!(invoke(&rig, "installUpdate", json!({})).await, Ok(json!({ "success": false, "error": "No update has been downloaded." })));
    *rig.settings.pending.lock().unwrap() = Some("0.2.47".to_string());
    assert_eq!(invoke(&rig, "installUpdate", json!({})).await, Ok(json!({ "success": true })));
    assert_eq!(*rig.engine.calls.lock().unwrap(), ["quit false true"]);
    // The header's button asks with the notification.
    assert_eq!(invoke(&rig, "checkForUpdate", json!({})).await, Ok(json!({ "updateAvailable": true })));
    assert_eq!(rig.engine.calls.lock().unwrap()[1], "check and notify");
    // No version was offered, and that check is recent.
    assert_eq!(invoke(&rig, "requiredLauncherUpdate", json!({})).await, Ok(json!({ "version": null })));
}

#[tokio::test]
async fn the_temporary_folder_is_emptied() {
    let rig = rig("win32");
    let temp = std::path::PathBuf::from(format!("{}/userData/temp", rig.dir));
    std::fs::create_dir_all(temp.join("sub")).unwrap();
    std::fs::write(temp.join("sub").join("a.bin"), b"x").unwrap();
    assert_eq!(invoke(&rig, "clearTempFolder", json!({})).await, Ok(json!({ "success": true })));
    assert!(temp.is_dir());
    assert_eq!(std::fs::read_dir(&temp).unwrap().count(), 0);
    // One that is not there is made.
    std::fs::remove_dir(&temp).unwrap();
    clear_temp_folder(&format!("{}/userData", rig.dir)).unwrap();
    assert!(temp.is_dir());
}

#[tokio::test]
async fn no_disc_image_is_not_checked() {
    let rig = rig("win32");
    assert_eq!(invoke(&rig, "checkValidIso", json!({ "path": "" })).await, Ok(json!({ "path": "", "valid": "UNVALIDATED" })));
    // The answer is `{ path: isoPath, valid }` with the path as it came: no path is a `path`
    // that is undefined (the bridge's tag keeps the key), null stays null.
    ppo_common::assert_json_eq!(invoke(&rig, "checkValidIso", json!({})).await.unwrap(), json!({ "path": { "$ppo": "undefined" }, "valid": "UNVALIDATED" }));
    ppo_common::assert_json_eq!(invoke(&rig, "checkValidIso", json!({ "path": null })).await.unwrap(), json!({ "path": null, "valid": "UNVALIDATED" }));
}

#[tokio::test]
async fn the_pcs_networks_and_a_failed_check_are_answered() {
    let rig = rig("win32");
    let networks = invoke(&rig, "listNetplayNetworks", json!({})).await.unwrap();
    assert!(networks["networks"].is_array());
    assert_eq!(
        invoke(&rig, "runNetworkDiagnostics", json!({})).await,
        Ok(json!({ "address": "", "cgnat": "FAILED", "natType": "FAILED", "portMapping": { "upnp": "FAILED", "natpmp": "FAILED" } }))
    );
}

#[tokio::test]
async fn the_logs_are_saved_where_the_player_chose_and_shown() {
    let rig = rig("linux");
    std::fs::create_dir_all(format!("{}/userData/logs", rig.dir)).unwrap();
    std::fs::write(format!("{}/userData/logs/main.log", rig.dir), b"a line\n").unwrap();
    std::fs::create_dir_all(format!("{}/netplay/User/Logs", rig.dir)).unwrap();
    std::fs::write(format!("{}/netplay/User/Logs/dolphin.log", rig.dir), b"dolphin\n").unwrap();
    // Cancelled.
    assert_eq!(invoke(&rig, "downloadLogs", json!({})).await, Ok(json!({ "path": null })));
    let asked = rig.app.dialogs.lock().unwrap()[0].clone();
    assert_eq!(asked.filters, vec![("Zip".to_string(), vec!["zip".to_string()])]);
    let name = asked.default_path.replace('\\', "/");
    let name = name.strip_prefix(&format!("{}/Downloads/brawl-online-logs-", rig.dir)).expect("in Downloads");
    // yyyy-MM-dd-HHmm.zip
    assert_eq!(name.len(), "2026-12-14-1011.zip".len(), "{name}");
    assert!(name.ends_with(".zip") && name.as_bytes()[10] == b'-');
    // Chosen.
    let dest = format!("{}/chosen.zip", rig.dir);
    *rig.app.save_as.lock().unwrap() = Some(dest.clone());
    assert_eq!(invoke(&rig, "downloadLogs", json!({})).await, Ok(json!({ "path": dest })));
    assert_eq!(*rig.app.shown.lock().unwrap(), [dest.clone()]);
    let zip = std::fs::read(&dest).unwrap();
    let has = |name: &str| zip.windows(name.len()).any(|w| w == name.as_bytes());
    assert!(has("system.txt") && has("launcher/main.log") && has("gpu-driver-events.txt") && has("netplay-dolphin/Logs/dolphin.log"));
    assert!(!has("launcher/update.log") && !has("network.txt"));
}

#[tokio::test]
async fn a_bug_report_goes_out_with_the_logs_and_the_network_check() {
    let rig = rig("linux");
    let sent = invoke(&rig, "sendBugReport", json!({ "uid": null, "description": "it froze" })).await.unwrap();
    ppo_common::assert_json_eq!(sent["ok"], json!(true));
    ppo_common::assert_json_eq!(sent["value"]["logsSent"], json!(true), "{sent}");
    assert!(sent["value"]["bytes"].as_u64().unwrap() > 200);
    assert_eq!(
        *rig.accounts.requests.lock().unwrap(),
        [(None, BugReportRequest { description: "it froze".to_string(), launcher_version: "0.2.46 (development)".to_string(), platform: "Windows 11 x64".to_string() })]
    );
    assert!(rig.accounts.zips.lock().unwrap().is_empty());
}
