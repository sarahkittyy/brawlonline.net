//! tests/golden/payload.json (the recorded answers of the module's endpoints): the endpoints given
//! payloads of every odd shape, with stand-ins for the accounts manager, the app updater, the
//! network check and the dialogs. checkValidIso, sendBugReport and clearTempFolder: the same answer
//! as the bridge sends it or the rejection's text, the accounts manager's calls, whether the
//! temporary folder is there after, and the log lines. The others (their work is the app updater's,
//! the dialog's or the network's, all stand-ins on both sides): whether they answered, and the
//! rejection's text.
//!
//! (A test binary of its own: it captures the log, sets TZ and the working folder.)
#![cfg(windows)]

mod common;

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::js_payload::without_zone_names;
use ppo_common::js_value::JsValue;
use ppo_core::Platform;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_base::DolphinResult;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_main::app_updater::{AppUpdater, EngineCheck, EngineConfig, UpdateEngine, UpdaterEnv, UpdaterLog, UpdaterSettings};
use ppo_main::check_iso::{GameDataDolphin, IsoChecker};
use ppo_main::drawing_info::DisplayLike;
use ppo_main::net::default_gateway::{GatewayError, Spawner};
use ppo_main::net::nat_api::NatTargets;
use ppo_main::network_diagnostics::NetworkEnv;
use ppo_main::setup::{
    setup, AccountsForMain, AppForMain, BugReportRequest, BugReportRequestValues, DolphinManagerForMain, LogsZip, MainSetup, SaveDialogOptions,
    SaveDialogResult, SettingsForMain, UpdateEvents,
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
    fn cached_dolphin_version(&self, _launch_type: DolphinLaunchType) -> Option<String> {
        None
    }
    fn describe_sd_card(&self) -> BoxFuture<'static, String> {
        async { "none".to_string() }.boxed()
    }
}

struct FakeSettings;

impl SettingsForMain for FakeSettings {
    fn hardware_acceleration(&self) -> bool {
        true
    }
    fn interface_zoom(&self) -> Option<f64> {
        None
    }
    fn netplay_network(&self) -> String {
        String::new()
    }
    fn iso_path_set(&self) -> bool {
        false
    }
    fn launch_game_on_play(&self) -> String {
        "true".to_string()
    }
    fn set_pending_update_version(&self, _version: String) -> BoxFuture<'static, MainResult<()>> {
        async { Ok(()) }.boxed()
    }
}

impl UpdaterSettings for FakeSettings {
    fn auto_update_launcher(&self) -> bool {
        false
    }
    fn pending_update_version(&self) -> Option<String> {
        None
    }
    fn clear_pending_update_version(&self) -> BoxFuture<'static, MainResult<()>> {
        async { Ok(()) }.boxed()
    }
}

struct FakeEngine;

impl UpdateEngine for FakeEngine {
    fn configure(&self, _config: EngineConfig) {}
    fn has_install(&self) -> bool {
        true
    }
    fn check_for_updates(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        async { Ok(None) }.boxed()
    }
    fn check_for_updates_and_notify(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        async { Ok(None) }.boxed()
    }
    fn quit_and_install(&self, _is_silent: bool, _is_force_run_after: bool) {}
    fn close_connections(&self) -> BoxFuture<'static, Result<(), String>> {
        async { Ok(()) }.boxed()
    }
}

/// The golden's accountsManager: records the call as the values came, answers sent with the logs.
struct FakeAccounts(Mutex<Vec<Value>>);

impl AccountsForMain for FakeAccounts {
    fn send_bug_report(&self, _uid: Option<String>, _req: BugReportRequest, _logs: LogsZip) -> BoxFuture<'static, Value> {
        unreachable!("setup calls send_bug_report_values")
    }
    fn send_bug_report_values(&self, uid: JsValue, req: BugReportRequestValues, _logs: LogsZip) -> BoxFuture<'static, Value> {
        self.0.lock().unwrap().push(json!([
            "sendBugReport",
            uid.to_wire(),
            { "description": req.description.to_wire(), "launcherVersion": req.launcher_version, "platform": req.platform }
        ]));
        async { json!({ "ok": true, "value": { "id": 12, "logsSent": true } }) }.boxed()
    }
}

struct FakeApp(String);

impl AppForMain for FakeApp {
    fn platform(&self) -> String {
        "win32".to_string()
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
        format!("{}\\userData", self.0)
    }
    fn logs_path(&self) -> String {
        format!("{}\\logs", self.0)
    }
    fn downloads_path(&self) -> String {
        format!("{}\\downloads", self.0)
    }
    fn temp_dir(&self) -> String {
        format!("{}\\temp", self.0)
    }
    fn home_dir(&self) -> String {
        self.0.clone()
    }
    fn operating_system(&self) -> String {
        "Windows 11".to_string()
    }
    fn date_string(&self) -> String {
        "Mon Dec 14 2026 10:11:12 GMT+0100 (Central European Standard Time)".to_string()
    }
    fn webview_version(&self) -> String {
        "WebView2".to_string()
    }
    fn cpus(&self) -> (Option<String>, usize) {
        (None, 1)
    }
    fn total_memory(&self) -> f64 {
        0.0
    }
    fn gpu_device(&self) -> BoxFuture<'static, Value> {
        async { json!([]) }.boxed()
    }
    fn gpu_feature_status(&self) -> Option<Value> {
        None
    }
    fn env(&self, _name: &str) -> Option<String> {
        None
    }
    fn switch_value(&self, _name: &str) -> String {
        String::new()
    }
    fn displays(&self) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)> {
        None
    }
    fn power_state(&self) -> Option<String> {
        None
    }
    fn show_save_dialog(&self, _options: SaveDialogOptions) -> BoxFuture<'static, MainResult<SaveDialogResult>> {
        // The golden's dialog is cancelled.
        async { Ok(SaveDialogResult { canceled: true, file_path: None }) }.boxed()
    }
    fn show_item_in_folder(&self, _path: &str) {}
}

struct NoGateway;

impl Spawner for NoGateway {
    fn spawn(&self, _cmds: Vec<String>, _input: Option<String>) -> BoxFuture<'_, Result<String, GatewayError>> {
        Box::pin(async { Err(GatewayError("no program".to_string())) })
    }
}

fn no_network() -> NetworkEnv {
    NetworkEnv {
        matchmaking: ("mm.test".to_string(), 1),
        stun_servers: [("stun-a.test".to_string(), 1), ("stun-b.test".to_string(), 1)],
        lookup: Arc::new(|_| Box::pin(async { Err(std::io::Error::other("ENOTFOUND")) })),
        nat_targets: NatTargets { ssdp: "127.0.0.1:9".parse().unwrap(), pmp_client_port: 0, pmp_server_port: 9 },
        platform: Platform::Windows,
        spawner: Arc::new(NoGateway),
        addresses: Arc::new(Vec::new),
        count_hops: Arc::new(|_| panic!("no address to trace")),
    }
}

/// Numbers as doubles (the golden's 5 and the endpoints' 5.0 are one value).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

const ANSWER_ONLY: [&str; 6] = ["downloadLogs", "installUpdate", "checkForUpdate", "requiredLauncherUpdate", "runNetworkDiagnostics", "listNetplayNetworks"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload() {
    let g: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    std::env::set_var("TZ", g["zone"].as_str().unwrap());
    // The golden ran in the launcher folder: a relative path is stat'ed there.
    std::env::set_current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")).unwrap();
    // That folder is `<launcher>` in the golden file (recorded in a worktree; CI's is another).
    let launcher = serde_json::to_string(&format!("{}\\", std::env::current_dir().unwrap().display())).unwrap();
    let launcher = launcher[1..launcher.len() - 1].to_owned();
    let captured = ppo_core::log::capture();
    let scratch = common::Scratch::new("main-payload-");
    let dir = scratch.0.to_string_lossy().into_owned();
    let escaped = serde_json::to_string(&dir).unwrap();
    let escaped = escaped[1..escaped.len() - 1].to_owned();

    let recorded = RecordedEvents::new();
    let events = Events::new(recorded.clone());
    let settings = Arc::new(FakeSettings);
    let accounts = Arc::new(FakeAccounts(Mutex::new(Vec::new())));
    let quiet: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(|_| ());
    let env = UpdaterEnv {
        platform: "win32".to_string(),
        is_packaged: false,
        version: "0.2.46".to_string(),
        exec_path: format!("{dir}\\launcher.exe"),
        state_dir: format!("{dir}\\userData"),
        temp_dir: format!("{dir}\\temp"),
        updates_url: "https://example.test/updates".to_string(),
        updates_url_overridden: false,
        now: Arc::new(ppo_common::js::date_now),
        log: UpdaterLog { debug: quiet.clone(), info: quiet.clone(), warn: quiet.clone(), error: quiet },
        failed_event: UpdateEvents::failed_event(events.clone()),
    };
    let mut registry = Registry::new();
    setup(
        &mut registry,
        events.clone(),
        MainSetup {
            dolphin_manager: Arc::new(FakeDolphin(dir.clone())),
            settings: settings.clone(),
            accounts: accounts.clone(),
            app_updater: AppUpdater::new(Arc::new(FakeEngine), settings, env),
            app: Arc::new(FakeApp(dir.clone())),
            iso_checker: Arc::new(IsoChecker::new(format!("{dir}\\userData"), events)),
            network: Arc::new(no_network()),
        },
    );
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    captured.take();
    recorded.take();
    let temp = std::path::PathBuf::from(format!("{dir}\\userData\\temp"));

    let steps = g["steps"].as_array().unwrap();
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let _ = std::fs::remove_dir_all(&temp);
        let payload: Value = serde_json::from_str(&step["payload"].to_string().replace("<dir>", &escaped)).unwrap();
        let answer = registry.invoke(channel, payload).expect("a handler").await;
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let log: Vec<String> =
            captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).filter(|l| !l.starts_with("error (ipc)")).collect();
        let asked = std::mem::take(&mut *accounts.0.lock().unwrap());
        let (got, want) = if ANSWER_ONLY.contains(&channel) {
            let mut got = json!({ "answered": answer.is_ok() });
            if let Err(err) = &answer {
                got["error"] = json!(err.js_string());
            }
            let mut want = json!({});
            for key in ["answered", "error"] {
                if let Some(v) = step.get(key) {
                    want[key] = v.clone();
                }
            }
            (got, want)
        } else {
            let mut got = match answer {
                Ok(answer) => json!({ "result": answer }),
                Err(err) => json!({ "error": err.js_string() }),
            };
            got["asked"] = json!(asked);
            got["temp"] = json!(temp.is_dir());
            got["log"] = json!(log);
            let mut want = json!({});
            for key in ["result", "error", "asked", "temp", "log"] {
                if let Some(v) = step.get(key) {
                    want[key] = v.clone();
                }
            }
            (got, want)
        };
        let got = without_zone_names(&norm(got).to_string().replace(&escaped, "<dir>").replace(&launcher, "<launcher>\\\\"));
        let want = without_zone_names(&norm(want).to_string());
        if got != want {
            wrong.push(format!("step {i} {channel} {}:\n   got: {got}\n  want: {want}", step["name"]));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} differ: {}\n{}",
        wrong.len(),
        steps.len(),
        wrong.iter().filter_map(|w| w.lines().next()).collect::<Vec<_>>().join(" | "),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}
