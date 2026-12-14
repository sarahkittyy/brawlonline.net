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
}

/// Channels the page's bridge itself calls (launcher/src/tauri/bridge): they are not endpoints of
/// the launcher's, and are always answered here.
fn is_bridge_channel(channel: &str) -> bool {
    channel.starts_with("ppo:")
}

impl Host {
    pub fn new(env: AppEnv, registry: Registry) -> Self {
        Self { env, registry, sidecar: OnceLock::new(), app: OnceLock::new() }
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
        if self.registry.has_send(channel) && (self.env.backend != Backend::Node || crate::shell::owns(channel)) {
            self.registry.send(channel, args);
        } else if let Some(sidecar) = self.sidecar.get() {
            sidecar.send(channel, args);
        }
    }

    /// `ipcRenderer.sendSync`: the page waits for this.
    pub async fn send_sync(&self, channel: &str, args: Vec<Value>) -> Result<Value, String> {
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
