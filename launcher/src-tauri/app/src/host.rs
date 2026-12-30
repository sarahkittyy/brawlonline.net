//! Where a call from the page goes: to the endpoint's handler. And (the modules below) what the
//! crates' setups ask of the app.

pub mod art;
pub mod dolphin_host;
pub mod hand_over;
pub mod message_box;
pub mod notification;
pub mod process;
pub mod ready;
pub mod save_dialog;
pub mod services;
pub mod shell_ops;
pub mod system;
pub mod try_services;

use crate::env::AppEnv;
use ppo_ipc::{IpcError, Registry};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager, State};

pub struct Host {
    pub env: AppEnv,
    registry: Registry,
    app: OnceLock<AppHandle>,
    /// The web pages open in windows of their own (browser_windows.rs).
    pub browser_windows: crate::browser_windows::BrowserWindows,
    /// Where on the disk the files dropped on the page are (dropped_files.rs).
    pub dropped_files: crate::dropped_files::DroppedFiles,
    /// The `brawlonline://` links that arrived, until the page takes them (links.rs).
    pub links: Arc<crate::links::PendingLinks>,
    /// What a quit waits for (shutdown.rs).
    pub shutdown: crate::shutdown::Shutdown,
    /// What the crates' setups ask of the app (host/services.rs).
    pub services: Arc<services::HostServices>,
    /// The watch of a running start (life.rs `watch_starts`), from the moment the app is ready.
    pub start_watch: OnceLock<ppo_main::start_watch::StartWatch>,
    /// The modules (install_modules.rs), once they are set up.
    modules: OnceLock<Arc<crate::install_modules::Modules>>,
}

/// Why a replay opened from outside could not be played and shown, as its caller logs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOpenError {
    /// An `Error`: its text is `Error: <message>` (its stack's first line).
    Error(String),
    /// A plain text (the wait for the main window's).
    Thrown(String),
}

impl ReplayOpenError {
    /// The error line, as main.log writes an error.
    pub fn as_logged(&self) -> String {
        match self {
            ReplayOpenError::Error(stack) => ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(stack.clone())]),
            ReplayOpenError::Thrown(text) => text.clone(),
        }
    }

    /// The line for a failure nobody waited on: `Unhandled rejection` and the Error (one made of
    /// the text's JSON when it is a plain text).
    pub fn as_unhandled_rejection(&self) -> String {
        let stack = match self {
            ReplayOpenError::Error(stack) => stack.clone(),
            ReplayOpenError::Thrown(text) => format!("Error: {}", serde_json::Value::String(text.clone())),
        };
        ppo_platform::log::format_text(&[ppo_platform::log::Arg::text("Unhandled rejection"), ppo_platform::log::Arg::Error(stack)])
    }
}

/// The settings the window itself needs (src/settings/types.ts AppSettings `settings`), as the
/// settings module has them now.
#[derive(Debug, Clone)]
pub struct AppSettings {
    /// `interfaceZoom`, as stored (any JSON value: interface_zoom.rs snaps it to a level).
    pub interface_zoom: Value,
    /// `hardwareAcceleration` (Settings > Advanced).
    pub hardware_acceleration: bool,
    /// The root `rendererStorageMoved` (legacy_storage.rs), as JavaScript tests it (truthy).
    pub renderer_storage_moved: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { interface_zoom: Value::Null, hardware_acceleration: true, renderer_storage_moved: false }
    }
}

impl AppSettings {
    fn from_stored(stored: &Value) -> Self {
        let settings = &stored["settings"];
        Self {
            interface_zoom: settings["interfaceZoom"].clone(),
            hardware_acceleration: settings["hardwareAcceleration"].as_bool().unwrap_or(true),
            renderer_storage_moved: truthy(&stored["rendererStorageMoved"]),
        }
    }
}

/// JavaScript's truthiness of a stored value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// The log of the endpoints' failures: the "ipc" scope.
const IPC_LOG: ppo_core::Scope = ppo_core::Scope::new("ipc");

/// The error line of what an endpoint's handler threw (ppo-platform's): an object or array as
/// Node's util.inspect writes it ("{ code: 'SQLITE_MISMATCH' }"), an Error as its stack's first
/// line, any other value as its text.
fn endpoint_error_line(err: &IpcError) -> String {
    ppo_platform::log::ipc_rejection_line(err)
}

/// Channels the page's bridge itself calls (launcher/src/tauri/bridge): they are not endpoints of
/// the launcher's, and are always answered here.
fn is_bridge_channel(channel: &str) -> bool {
    channel.starts_with("ppo:")
}

/// Whether a link's address is one for a browser or a mail program, and not a file's or another program's.
fn is_web_link(url: &str) -> bool {
    tauri::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "mailto"))
}

impl Host {
    pub fn new(env: AppEnv, registry: Registry, links: Arc<crate::links::PendingLinks>, services: Arc<services::HostServices>) -> Self {
        Self {
            env,
            registry,
            app: OnceLock::new(),
            browser_windows: Default::default(),
            dropped_files: Default::default(),
            links,
            shutdown: crate::shutdown::Shutdown::new(),
            services,
            start_watch: OnceLock::new(),
            modules: OnceLock::new(),
        }
    }

    /// The modules this process set up (install_modules.rs).
    pub fn set_modules(&self, modules: Arc<crate::install_modules::Modules>) {
        let _ = self.modules.set(modules);
    }

    /// The modules, once they are set up.
    pub fn modules(&self) -> Option<&Arc<crate::install_modules::Modules>> {
        self.modules.get()
    }

    /// Once the app exists.
    pub fn start(self: &Arc<Self>, app: AppHandle) {
        self.services.set_app(app.clone(), self);
        let _ = self.app.set(app);
    }

    /// An event for the page (a renderer endpoint's `trigger`): every window of the launcher's gets it.
    pub fn deliver(&self, channel: &str, args: &[Value]) {
        let Some(app) = self.app.get() else { return };
        crate::window::on_page_event(channel, args);
        // The arguments go in as JSON text that the page parses (JSON.parse), not as a JavaScript
        // literal that it compiles: V8 parses JSON about 2.5 times faster than the same object as
        // code (a 105 KB list of 250 live games: 0.84 ms against 2.17 ms per event), and a
        // "__proto__" key stays an own property, as in a structured clone.
        let args = serde_json::to_string(args).expect("JSON values serialize");
        let script = format!(
            "(window.__TAURI_INTERNALS__||{{}}).ppoIpc&&window.__TAURI_INTERNALS__.ppoIpc.deliver({},JSON.parse({}))",
            Value::String(channel.to_string()),
            Value::String(args)
        );
        for (label, window) in app.webview_windows() {
            if crate::window::is_page(&label) {
                if let Err(err) = window.eval(&script) {
                    log::warn!("{channel} did not reach window {label}: {err}");
                }
            }
        }
    }

    pub async fn invoke(&self, channel: &str, payload: Value) -> Result<Value, String> {
        // (electron-log's channel is not an endpoint: its answer goes back as it is.)
        let endpoint = channel != ppo_platform::log::renderer::CHANNEL;
        // Among the calls waiting that a start getting nowhere lists, until it is answered.
        let _waiting = self.start_watch.get().map(|watch| watch.call(channel));
        match self.registry.invoke(channel, payload) {
            // (A slow one is named in main.log: hang_watch::watch_call.)
            Some(answer) => match ppo_main::hang_watch::watch_call(|line| IPC_LOG.warn(line), channel, ppo_main::hang_watch::SLOW_CALL_MS, answer).await {
                Ok(value) => Ok(json!({ "native": endpoint, "value": value })),
                Err(err) => {
                    // Every endpoint's failure is logged on the "ipc" scope before the page gets it.
                    if endpoint && !is_bridge_channel(channel) {
                        IPC_LOG.error(endpoint_error_line(&err));
                    }
                    Err(err.js_string())
                }
            },
            None => Err(IpcError::new(format!("No handler registered for '{channel}'")).js_string()),
        }
    }

    pub fn send(&self, channel: &str, args: Vec<Value>) {
        if self.registry.has_send(channel) {
            self.registry.send(channel, args);
        }
    }

    /// The settings module's `getAppSettingsSync`, for the window's own use. The defaults when
    /// it cannot be read.
    pub async fn app_settings(&self) -> AppSettings {
        match self.send_sync("getAppSettingsSync", Vec::new()).await {
            Ok(stored) => AppSettings::from_stored(&stored),
            Err(err) => {
                log::warn!("The settings could not be read for the window: {err}");
                AppSettings::default()
            }
        }
    }

    /// Changes one setting through the settings module's `updateSettings` endpoint.
    pub async fn update_setting(&self, key: &str, value: Value) {
        let payload = json!({ "updates": [{ "key": key, "value": value }] });
        if let Err(err) = self.invoke("updateSettings", payload).await {
            log::warn!("The setting {key} could not be changed: {err}");
        }
    }

    /// A link that would open a window, in the player's browser. Only what a browser or a mail program opens
    /// ([`is_web_link`]): the page may hold another site's (the P+ Dojo's), whose links are that site's to choose.
    pub fn open_link(&self, url: &str) {
        if !is_web_link(url) {
            log::warn!("A link that is not a web address was not opened: {url}");
            return;
        }
        if let Err(err) = open::that_detached(url) {
            log::warn!("{url} could not be opened: {err}");
        }
    }

    /// Plays a replay file (File > Open; a file opened with the
    /// launcher from the system) and has the page show its stats.
    /// The playing is the Dolphin manager's (install_modules.rs `play_replay`).
    pub async fn open_replay_file(&self, file: &str) -> Result<(), ReplayOpenError> {
        let Some(modules) = self.modules() else { return Ok(()) };
        let playing = crate::install_modules::play_replay(modules, file)
            .await
            .map_err(|err| ReplayOpenError::Error(format!("{}: {}", err.name(), err.message)))?;
        // Show the stats page
        crate::menu::wait_for_main_window().await.map_err(|text| ReplayOpenError::Thrown(text.to_string()))?;
        let Some(app) = self.app.get() else { return Ok(()) };
        if crate::window::main_window(app).is_some() {
            // `play`: it was not played here (its release's files or its mod are missing): the page plays it, asking first.
            let payload = if playing { json!({ "filePath": file }) } else { json!({ "filePath": file, "play": true }) };
            self.deliver("replays_showStatsPage", &[payload]);
        }
        Ok(())
    }

    /// The bridge's `sendSync`: the page waits for this.
    pub async fn send_sync(&self, channel: &str, args: Vec<Value>) -> Result<Value, String> {
        // The bridge's own question, which takes an argument and waits (dropped_files.rs).
        if channel == crate::dropped_files::CHANNEL {
            return Ok(json!(self.dropped_files.path_for(&args).await));
        }
        match self.registry.invoke_sync(channel) {
            Some(answer) => answer.map_err(|err| err.js_string()),
            None => Err(format!("No listener for '{channel}'")),
        }
    }
}

#[tauri::command]
pub async fn ipc_invoke(host: State<'_, Arc<Host>>, channel: String, payload: Value) -> Result<Value, String> {
    host.invoke(&channel, payload).await
}

#[tauri::command]
pub fn ipc_send(host: State<'_, Arc<Host>>, channel: String, args: Vec<Value>) {
    host.send(&channel, args);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_web_or_mail_address_opens_from_a_link() {
        for url in ["https://dragdown.wiki/wiki/PPlus", "http://example.com", "HTTPS://discord.gg/x", "mailto:a@example.com"] {
            assert!(is_web_link(url), "{url}");
        }
        for url in ["file:///C:/Windows/System32/calc.exe", "ms-settings:", "brawlonline://room/create", "C:\\a.exe", "javascript:1", ""] {
            assert!(!is_web_link(url), "{url}");
        }
    }

    /// The "(ipc)" line of an endpoint's rejection in main.log (the lines of ppo-platform's
    /// recorded ipc_rejection.json).
    #[test]
    fn rejection_lines_are_main_logs() {
        // The replay database worker's error: a plain object (the end-to-end run of 2026-12-15).
        let worker = IpcError::thrown_value("[object Object]", json!({ "code": "SQLITE_MISMATCH" }));
        assert_eq!(endpoint_error_line(&worker), "{ code: 'SQLITE_MISMATCH' }");
        assert_eq!(endpoint_error_line(&IpcError::thrown_value("a,b", json!(["a", "b"]))), "[ 'a', 'b' ]");
        // A thrown string or number: its text.
        assert_eq!(endpoint_error_line(&IpcError::named("", "just text")), "just text");
        // An Error: its stack's first line.
        assert_eq!(endpoint_error_line(&IpcError::new("No such replay")), "Error: No such replay");
        assert_eq!(endpoint_error_line(&IpcError::named("TypeError", "x is not a function")), "TypeError: x is not a function");
    }
}