//! Where a call from the page goes: to the endpoint's Rust handler, or to the old main process.

use crate::env::{AppEnv, Backend};
use crate::sidecar::Sidecar;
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
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { interface_zoom: Value::Null, hardware_acceleration: true }
    }
}

impl AppSettings {
    fn from_stored(stored: &Value) -> Self {
        let settings = &stored["settings"];
        Self {
            interface_zoom: settings["interfaceZoom"].clone(),
            hardware_acceleration: settings["hardwareAcceleration"].as_bool().unwrap_or(true),
        }
    }
}

/// Channels the page's bridge itself calls (launcher/src/tauri/bridge): they are not endpoints of
/// the launcher's, and are always answered here.
fn is_bridge_channel(channel: &str) -> bool {
    channel.starts_with("ppo:")
}

impl Host {
    pub fn new(env: AppEnv, registry: Registry) -> Self {
        Self {
            env,
            registry,
            sidecar: OnceLock::new(),
            app: OnceLock::new(),
            browser_windows: Default::default(),
            dropped_files: Default::default(),
        }
    }

    /// Once the app exists: starts the old main process (unless `PPO_BACKEND=rust`).
    pub fn start(self: &Arc<Self>, app: AppHandle) {
        let _ = self.app.set(app);
        if self.env.backend == Backend::Rust {
            return;
        }
        let this = self.clone();
        let _ = self.sidecar.set(Sidecar::start(&self.env, move |channel, args| this.deliver(&channel, &args)));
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
        let script = format!(
            "window.__PPO_IPC__&&window.__PPO_IPC__.deliver({},{})",
            Value::String(channel.to_string()),
            Value::Array(args.to_vec())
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
            return match self.registry.invoke(channel, payload) {
                Some(answer) => match answer.await {
                    Ok(value) => Ok(json!({ "native": true, "value": value })),
                    Err(err) => Err(err.js_string()),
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

    /// main.ts `playReplayAndShowStats`: plays a replay file (File > Open; later a file opened with
    /// the launcher from the system) and has the page show its stats.
    // TODO(port): the playing is the dolphin and replays modules' (the "sidecar:openReplayFile" handler).
    pub async fn open_replay_file(&self, file: &str) {
        let playing = match self.sidecar_call("sidecar:openReplayFile", json!({ "filePath": file })).await {
            Ok(answer) => answer["playing"].as_bool().unwrap_or(false),
            Err(err) => {
                log::error!("{err}");
                return;
            }
        };
        // Show the stats page
        if let Err(err) = crate::menu::wait_for_main_window().await {
            log::error!("{err}");
            return;
        }
        let Some(app) = self.app.get() else { return };
        if crate::window::main_window(app).is_some() {
            // `play`: it was not played here (its release's files or its mod are missing): the page plays it, asking first.
            let payload = if playing { json!({ "filePath": file }) } else { json!({ "filePath": file, "play": true }) };
            self.deliver("replays_showStatsPage", &[payload]);
        }
    }

    /// `ipcRenderer.sendSync`: the page waits for this.
    pub async fn send_sync(&self, channel: &str, args: Vec<Value>) -> Result<Value, String> {
        // The bridge's own question, which takes an argument and waits (dropped_files.rs).
        if channel == crate::dropped_files::CHANNEL {
            return Ok(json!(self.dropped_files.path_for(&args).await));
        }
        let native = match self.env.backend {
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
