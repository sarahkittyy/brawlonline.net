//! Where a call from the page goes: to the endpoint's Rust handler, or to the old main process.
//! And (the modules below) what the crates' setups ask of the app: PORT_NOTES.md, "Host services
//! (22a)".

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

use crate::env::{AppEnv, Backend};
use crate::sidecar::{Sidecar, StartLine, Told};
use ppo_ipc::{IpcError, Registry};
use serde_json::{json, Value};
use std::sync::{Arc, OnceLock};
use tauri::{AppHandle, Manager, State};

pub struct Host {
    pub env: AppEnv,
    registry: Registry,
    sidecar: OnceLock<Arc<Sidecar>>,
    app: OnceLock<AppHandle>,
    /// The web pages open in windows of their own (browser_windows.rs).
    pub browser_windows: crate::browser_windows::BrowserWindows,
    /// Where on the disk the files dropped on the page are (dropped_files.rs).
    pub dropped_files: crate::dropped_files::DroppedFiles,
    /// The `brawlonline://` links that arrived, until the page takes them (links.rs).
    pub links: Arc<crate::links::PendingLinks>,
    /// What a quit waits for (shutdown.rs).
    pub shutdown: crate::shutdown::Shutdown,
    /// Lines main.ts logs once its modules are installed, for the old main process to write there.
    start_lines: std::sync::Mutex<Vec<StartLine>>,
    /// What the crates' setups ask of the app (host/services.rs).
    pub services: Arc<services::HostServices>,
    /// The modules, when this process set them up (`PPO_BACKEND=rust`: install_modules.rs).
    modules: OnceLock<Arc<crate::install_modules::Modules>>,
}

/// Why main.ts `playReplayAndShowStats` failed, as its caller logs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplayOpenError {
    /// An `Error`: its text is `Error: <message>` (its stack's first line).
    Error(String),
    /// A text that was thrown as it is (`waitForMainWindow`'s).
    Thrown(String),
}

impl ReplayOpenError {
    /// `log.error(err)`.
    pub fn as_logged(&self) -> String {
        match self {
            ReplayOpenError::Error(stack) => ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(stack.clone())]),
            ReplayOpenError::Thrown(text) => text.clone(),
        }
    }

    /// electron-log's line for a promise nobody caught: `Unhandled rejection` and the Error (one
    /// made of the thrown value's JSON when it is not an Error).
    pub fn as_unhandled_rejection(&self) -> String {
        let stack = match self {
            ReplayOpenError::Error(stack) => stack.clone(),
            ReplayOpenError::Thrown(text) => format!("Error: {}", serde_json::Value::String(text.clone())),
        };
        ppo_platform::log::format_text(&[ppo_platform::log::Arg::text("Unhandled rejection"), ppo_platform::log::Arg::Error(stack)])
    }
}

/// The settings the window itself needs (settings/types.ts AppSettings `settings`), as the settings
/// module has them now.
// TODO(port): from ppo-settings, when that crate is switched; until then asked of the old main process.
#[derive(Debug, Clone)]
pub struct AppSettings {
    /// `interfaceZoom`, as stored (any JSON value: interface_zoom.rs snaps it to a level).
    pub interface_zoom: Value,
    /// `hardwareAcceleration` (Settings > Advanced).
    pub hardware_acceleration: bool,
    /// The root `rendererStorageMoved` (main/app_scheme.ts), as JavaScript tests it (truthy).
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

/// utils/ipc.ts's log: `electronLog.scope("ipc")`.
const IPC_LOG: ppo_core::Scope = ppo_core::Scope::new("ipc");

/// `log.error(err)` of what an endpoint's handler threw (ppo-platform's, proved against
/// utils/ipc.ts in Electron): an object or array as electron-log's util.inspect writes it
/// ("{ code: 'SQLITE_MISMATCH' }"), an Error as its stack's first line (a Rust error has no
/// JavaScript stack), any other value as its text.
fn endpoint_error_line(err: &IpcError) -> String {
    ppo_platform::log::ipc_rejection_line(err)
}

/// Channels the page's bridge itself calls (launcher/src/tauri/bridge): they are not endpoints of
/// the launcher's, and are always answered here.
fn is_bridge_channel(channel: &str) -> bool {
    channel.starts_with("ppo:")
}

impl Host {
    pub fn new(env: AppEnv, registry: Registry, links: Arc<crate::links::PendingLinks>, start_lines: Vec<StartLine>, services: Arc<services::HostServices>) -> Self {
        Self {
            env,
            registry,
            sidecar: OnceLock::new(),
            app: OnceLock::new(),
            browser_windows: Default::default(),
            dropped_files: Default::default(),
            links,
            shutdown: crate::shutdown::Shutdown::new(),
            start_lines: std::sync::Mutex::new(start_lines),
            services,
            modules: OnceLock::new(),
        }
    }

    /// The modules this process set up (install_modules.rs).
    pub fn set_modules(&self, modules: Arc<crate::install_modules::Modules>) {
        let _ = self.modules.set(modules);
    }

    /// The modules, when this process answers the page itself (`PPO_BACKEND=rust`).
    pub fn modules(&self) -> Option<&Arc<crate::install_modules::Modules>> {
        self.modules.get()
    }

    /// Once the app exists: starts the old main process (unless `PPO_BACKEND=rust`), which from
    /// then on gets this process's log lines for main.log.
    pub fn start(self: &Arc<Self>, app: AppHandle, app_log: &crate::applog::AppLog) {
        self.services.set_app(app.clone(), self);
        let _ = self.app.set(app);
        if self.env.backend == Backend::Rust {
            return;
        }
        let this = self.clone();
        let start_lines = std::mem::take(&mut *self.start_lines.lock().unwrap());
        let sidecar = Sidecar::start(&self.env, start_lines, move |told| match told {
            Told::Event(channel, args) => this.deliver(&channel, &args),
            Told::Quitting { for_update } => {
                if let Some(app) = this.app.get() {
                    crate::quit_with_the_main_process(app, &this, for_update);
                }
            }
        });
        let for_log = sidecar.clone();
        app_log.forward_to(move |line| for_log.log_line(line.level.name(), line.scope, &line.text));
        let _ = self.sidecar.set(sidecar);
    }

    /// The old main process, while there is one.
    pub fn sidecar(&self) -> Option<&Arc<Sidecar>> {
        self.sidecar.get()
    }

    fn native(&self, channel: &str) -> bool {
        if is_bridge_channel(channel) {
            return true;
        }
        match self.env.backend {
            Backend::Rust => true,
            Backend::Mixed => self.registry.has(channel),
            Backend::Node => self.registry.has(channel) && crate::shell::owns(channel),
        }
    }

    /// An event for the page (a renderer endpoint's `trigger`): every window of the launcher's gets it.
    pub fn deliver(&self, channel: &str, args: &[Value]) {
        let Some(app) = self.app.get() else { return };
        crate::window::on_page_event(channel, args);
        // The arguments go in as JSON text that the page parses (JSON.parse), not as a JavaScript
        // literal that it compiles: V8 parses JSON about 2.5 times faster than the same object as
        // code (a 105 KB list of 250 live games: 0.84 ms against 2.17 ms per event), and a
        // "__proto__" key stays an own property, as in Electron's structured clone.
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
        if self.native(channel) {
            // (electron-log's own question is no endpoint of utils/ipc.ts: its answer goes back as it is.)
            let endpoint = channel != ppo_platform::log::renderer::CHANNEL;
            return match self.registry.invoke(channel, payload) {
                Some(answer) => match answer.await {
                    Ok(value) => Ok(json!({ "native": endpoint, "value": value })),
                    Err(err) => {
                        // utils/ipc.ts: every endpoint's handler logs what it threw (`log.error(err)`
                        // on the "ipc" scope) before the page gets it.
                        if endpoint && !is_bridge_channel(channel) {
                            IPC_LOG.error(endpoint_error_line(&err));
                        }
                        Err(err.js_string())
                    }
                },
                None => Err(IpcError::new(format!("No handler registered for '{channel}'")).js_string()),
            };
        }
        let Some(sidecar) = self.sidecar.get() else {
            return Err(IpcError::new(format!("No handler registered for '{channel}'")).js_string());
        };
        let value = sidecar.invoke(channel, payload).await?;
        Ok(json!({ "native": false, "value": value }))
    }

    pub fn send(&self, channel: &str, args: Vec<Value>) {
        let mine = is_bridge_channel(channel) || self.env.backend != Backend::Node || crate::shell::owns(channel);
        if self.registry.has_send(channel) && mine {
            self.registry.send(channel, args);
        } else if let Some(sidecar) = self.sidecar.get() {
            sidecar.send(channel, args);
        }
    }

    /// The settings module's `getAppSettingsSync`, for the window's own use. The defaults when
    /// nothing answers (`PPO_BACKEND=rust` before the settings crate is in).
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

    /// Electron's `shell.openExternal`: the address in the player's browser.
    pub fn open_external(&self, url: &str) {
        if let Err(err) = open::that_detached(url) {
            log::warn!("{url} could not be opened: {err}");
        }
    }

    /// A call to the old main process that is not one of the launcher's endpoints: work of main.ts
    /// that a menu item or a window event starts and that still lives there
    /// (launcher/src/tauri/sidecar/main.ts, the "sidecar:" handlers).
    // TODO(port): each of these becomes a call into the module's crate.
    pub async fn sidecar_call(&self, name: &str, payload: Value) -> Result<Value, String> {
        match self.sidecar.get() {
            Some(sidecar) => sidecar.invoke(name, payload).await,
            None => Err(format!("Error: {name} needs the launcher's main process")),
        }
    }

    /// main.ts `playReplayAndShowStats`: plays a replay file (File > Open; a file opened with the
    /// launcher from the system) and has the page show its stats.
    /// The playing is the Dolphin manager's (install_modules.rs `play_replay`), or the old main
    /// process's while it runs (the "sidecar:openReplayFile" handler).
    pub async fn open_replay_file(&self, file: &str) -> Result<(), ReplayOpenError> {
        let playing = match self.modules() {
            Some(modules) => crate::install_modules::play_replay(modules, file)
                .await
                .map_err(|err| ReplayOpenError::Error(format!("{}: {}", err.name(), err.message)))?,
            None => {
                let answer = self.sidecar_call("sidecar:openReplayFile", json!({ "filePath": file })).await.map_err(ReplayOpenError::Error)?;
                // What it threw, sent back whole: an Error's stack, else the thrown value's text.
                if let Some(stack) = answer["errorStack"].as_str() {
                    return Err(ReplayOpenError::Error(stack.to_string()));
                }
                if let Some(text) = answer["thrown"].as_str() {
                    return Err(ReplayOpenError::Thrown(text.to_string()));
                }
                answer["playing"].as_bool().unwrap_or(false)
            }
        };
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

    /// `ipcRenderer.sendSync`: the page waits for this.
    pub async fn send_sync(&self, channel: &str, args: Vec<Value>) -> Result<Value, String> {
        // The bridge's own question, which takes an argument and waits (dropped_files.rs).
        if channel == crate::dropped_files::CHANNEL {
            return Ok(json!(self.dropped_files.path_for(&args).await));
        }
        let native = is_bridge_channel(channel)
            || match self.env.backend {
            Backend::Rust => true,
            Backend::Mixed => self.registry.has_sync(channel),
            Backend::Node => self.registry.has_sync(channel) && crate::shell::owns(channel),
        };
        if native {
            return match self.registry.invoke_sync(channel) {
                Some(answer) => answer.map_err(|err| err.js_string()),
                None => Err(format!("No listener for '{channel}'")),
            };
        }
        match self.sidecar.get() {
            Some(sidecar) => sidecar.send_sync(channel, args).await,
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

    /// The "(ipc)" line of an endpoint's rejection, as Electron's main.log has it (utils/ipc.ts's
    /// `log.error(err)`; the lines of ppo-platform's golden ipc_rejection.json).
    #[test]
    fn rejection_lines_are_electron_logs() {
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