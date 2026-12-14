//! The launcher's main window (main/main.ts `createWindow` in the Electron launcher).

use crate::host::Host;
use anyhow::{Context, Result};
use serde_json::json;
use std::sync::Arc;
use tauri::{AppHandle, WebviewUrl, WebviewWindowBuilder};

pub const MAIN_WINDOW: &str = "main";

// Neutral until the page applies the theme (main.ts BACKGROUND_COLOR).
const BACKGROUND_COLOR: (u8, u8, u8) = (0x1c, 0x1c, 0x1c);

/// A window that shows the launcher's page (and so gets the events for it), not a web page opened
/// from it.
pub fn is_page(label: &str) -> bool {
    label == MAIN_WINDOW
}

/// `scheme://host/` as this platform's webview addresses it.
pub fn scheme_url(scheme: &str, host: &str) -> String {
    if cfg!(any(windows, target_os = "android")) {
        format!("http://{scheme}.{host}/")
    } else {
        format!("{scheme}://{host}/")
    }
}

/// What runs in the page before its own scripts: the bridge, where Electron ran the preload.
fn initialization_script(host: &Host) -> Result<String> {
    let bridge = std::fs::read_to_string(&host.env.bridge_script)
        .with_context(|| format!("the page bridge {}", host.env.bridge_script.display()))?;
    let platform = if cfg!(windows) {
        "win32"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    // Windows keeps a working folder per drive in variables named "=C:" (Node's path.resolve reads them).
    let drive_cwds: serde_json::Map<String, serde_json::Value> = std::env::vars()
        .filter(|(name, _)| name.starts_with('=') && name.len() == 3)
        .map(|(name, value)| (name, json!(value)))
        .collect();
    let start = json!({
        "platform": platform,
        "cwd": std::env::current_dir().unwrap_or_default(),
        "driveCwds": drive_cwds,
        "syncUrl": scheme_url("ppo-sync", "localhost"),
    });
    let page = scheme_url("app", "localhost");
    // Only in the launcher's own page: a page it navigates to gets none of this.
    Ok(format!(
        "if (location.href.startsWith({page})) {{\nwindow.__PPO_BRIDGE_START__ = {start};\n{bridge}\n}}",
        page = json!(page),
    ))
}

pub fn open_main(app: &AppHandle, host: &Arc<Host>) -> Result<()> {
    let url = WebviewUrl::CustomProtocol("app://localhost/index.html".parse()?);
    let mut builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, url)
        .title("Brawl Online")
        .inner_size(1280.0, 750.0)
        .background_color(tauri::window::Color(BACKGROUND_COLOR.0, BACKGROUND_COLOR.1, BACKGROUND_COLOR.2, 255))
        .data_directory(host.env.user_data_dir.join("webview"))
        .initialization_script(&initialization_script(host)?);
    #[cfg(windows)]
    {
        // wry's own defaults, which giving any argument replaces.
        let mut args = String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
        if let Some(port) = host.env.remote_debugging_port {
            args.push_str(&format!(" --remote-debugging-port={port}"));
        }
        builder = builder.additional_browser_args(&args);
    }
    builder.build().context("the main window")?;
    Ok(())
}
