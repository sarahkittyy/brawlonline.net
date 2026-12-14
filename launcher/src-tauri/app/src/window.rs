//! The launcher's main window (main/main.ts `createWindow` in the Electron launcher).

use crate::host::Host;
use crate::protocols::{APP_HOST, APP_SCHEME};
use anyhow::{Context, Result};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const MAIN_WINDOW: &str = "main";

// Neutral until the page applies the theme (main.ts BACKGROUND_COLOR).
const BACKGROUND_COLOR: (u8, u8, u8) = (0x1c, 0x1c, 0x1c);

/// Electron's version and its Chromium's, which the Electron launcher's page names in its user
/// agent (launcher/package.json "electron"). See `user_agent`.
pub const ELECTRON_VERSION: &str = "34.5.8";
pub const ELECTRON_CHROME_VERSION: &str = "132.0.6834.210";

/// A window that shows the launcher's page (and so gets the events for it), not a web page opened
/// from it.
pub fn is_page(label: &str) -> bool {
    label == MAIN_WINDOW
}

/// `scheme://host/` as this platform's webview addresses a scheme registered through Tauri.
pub fn scheme_url(scheme: &str, host: &str) -> String {
    if cfg!(any(windows, target_os = "android")) {
        format!("http://{scheme}.{host}/")
    } else {
        format!("{scheme}://{host}/")
    }
}

/// The page `file` (in dist/renderer) as an app:// URL (main/app_scheme.ts `appSchemeUrl`).
pub fn app_scheme_url(file: &str) -> String {
    format!("{APP_SCHEME}://{APP_HOST}/{file}")
}

/// The page's `navigator.userAgent`, and the User-Agent of what it loads (pictures from the
/// launcher's servers and from game art sites): Electron's default one, word for word, so a server
/// reads the same launcher. Electron builds it from the app's name without its spaces, the app's
/// version, and its own and its Chromium's versions; WebView2's own would name Edge.
pub fn user_agent(app_name: &str, app_version: &str) -> String {
    let system = if cfg!(windows) {
        "Windows NT 10.0; Win64; x64"
    } else if cfg!(target_os = "macos") {
        "Macintosh; Intel Mac OS X 10_15_7"
    } else {
        "X11; Linux x86_64"
    };
    let name: String = app_name.chars().filter(|c| !c.is_whitespace()).collect();
    format!(
        "Mozilla/5.0 ({system}) AppleWebKit/537.36 (KHTML, like Gecko) {name}/{app_version} \
         Chrome/{ELECTRON_CHROME_VERSION} Electron/{ELECTRON_VERSION} Safari/537.36"
    )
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
    let page = app_scheme_url("");
    // Only in the launcher's own page: a page it navigates to gets none of this.
    Ok(format!(
        "if (location.href.startsWith({page})) {{\nwindow.__PPO_BRIDGE_START__ = {start};\n{bridge}\n}}",
        page = json!(page),
    ))
}

/// Opens the main window once the settings it starts with are known. They live in the settings
/// module, which the old main process still has: the window waits for it, as the page itself does
/// (its first call, `getAppBootstrapSync`, is answered there too).
pub fn open_main(app: &AppHandle, host: &Arc<Host>) {
    let (app, host) = (app.clone(), host.clone());
    tauri::async_runtime::spawn(async move {
        let settings = host.app_settings().await;
        let on_main = app.clone();
        let opened = app.run_on_main_thread(move || {
            if let Err(err) = create_main(&on_main, &host, &settings) {
                log::error!("The main window did not open: {err:#}");
                eprintln!("The main window did not open: {err:#}");
                on_main.exit(1);
            }
        });
        if let Err(err) = opened {
            log::error!("The main window did not open: {err}");
        }
    });
}

fn create_main(app: &AppHandle, host: &Arc<Host>, settings: &crate::host::AppSettings) -> Result<()> {
    let page = app_scheme_url("index.html");
    let title = host.env.app_name();
    let version = app.package_info().version.to_string();
    // Windows: the page is loaded by webview_windows::attach once the web view is set up, so the
    // window starts empty. Elsewhere the scheme is Tauri's own and the page loads at once.
    let start: WebviewUrl = if cfg!(windows) {
        WebviewUrl::External("about:blank".parse()?)
    } else {
        WebviewUrl::CustomProtocol(page.parse()?)
    };
    let shown = Arc::new(AtomicBool::new(false));
    let (for_links, for_load) = (host.clone(), host.clone());
    let page_prefix = app_scheme_url("");
    let mut builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, start)
        // Electron's window is titled with the app's name, and main.ts keeps the page from changing it.
        .title(&title)
        .inner_size(1280.0, 750.0)
        // `show: false` until the page is ready (below).
        .visible(false)
        .background_color(tauri::window::Color(BACKGROUND_COLOR.0, BACKGROUND_COLOR.1, BACKGROUND_COLOR.2, 255))
        .user_agent(&user_agent(&title, &version))
        .data_directory(host.env.user_data_dir.join("webview"))
        // The page handles what is dragged over it itself, as in Electron (react-dropzone); Tauri's
        // own handler would keep those events from it.
        .disable_drag_drop_handler()
        .initialization_script(&initialization_script(host)?)
        // main.ts setWindowOpenHandler: a link that would open a window opens in the player's browser.
        .on_new_window(move |url, _features| {
            for_links.open_external(url.as_str());
            NewWindowResponse::Deny
        })
        // main.ts `ready-to-show`: shown (or minimized, START_MINIMIZED) when the page has loaded.
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished
                && payload.url().as_str().starts_with(&page_prefix)
                && !shown.swap(true, Ordering::SeqCst)
            {
                ready_to_show(&window, &for_load);
            }
        });
    #[cfg(windows)]
    {
        builder = builder.with_environment(crate::webview_windows::environment(host, settings)?);
    }
    #[cfg(not(windows))]
    let _ = settings;
    let window = builder.build().context("the main window")?;
    #[cfg(windows)]
    crate::webview_windows::attach(&window, host.clone(), page)?;
    #[cfg(not(windows))]
    let _ = (window, page);
    Ok(())
}

fn ready_to_show(window: &WebviewWindow, host: &Host) {
    let result = if host.env.start_minimized { window.minimize() } else { window.show() };
    if let Err(err) = result {
        log::error!("The main window could not be shown: {err}");
    }
}

/// The main window, while it is open.
pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_agent_is_electrons() {
        // What the Electron launcher's page answers for navigator.userAgent, run from the checkout.
        if cfg!(windows) {
            assert_eq!(
                user_agent("Brawl Online-dev", "0.1.0"),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) BrawlOnline-dev/0.1.0 Chrome/132.0.6834.210 Electron/34.5.8 Safari/537.36"
            );
        }
    }
}
