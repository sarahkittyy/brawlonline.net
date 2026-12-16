//! Web pages opened in windows of their own (the `openInNewBrowserWindow` endpoint). Made for a
//! tournament's stream kept over the game: one window of 960 x 540 per address, titled as its page,
//! with its own site profile (webview_windows.rs `external_environment`); links in it open in the
//! player's browser; each has a "Window > Always on Top" item, and the main window's menu has one
//! for all of them.

use crate::host::Host;
use crate::shell::WindowRequest;
use ppo_ipc::IpcError;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{CheckMenuItem, Menu, Submenu};
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

// The launcher's dark purple, until the page draws.
const BACKGROUND_COLOR: (u8, u8, u8) = (0x1b, 0x0b, 0x28);

/// The windows' labels start with this.
const LABEL_PREFIX: &str = "external-";

/// The id of a window's own "Always on Top" item: this and the window's label.
const ITEM_PREFIX: &str = "external-always-on-top:";

struct Open {
    label: String,
    /// The window's own "Always on Top" item (Windows and Linux).
    always_on_top: Option<CheckMenuItem<tauri::Wry>>,
}

#[derive(Default)]
pub struct BrowserWindows {
    always_on_top: AtomicBool,
    /// By the address each was opened with.
    by_url: Mutex<HashMap<String, Open>>,
    made: AtomicU64,
}

impl BrowserWindows {
    pub fn is_always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::SeqCst)
    }

    /// The main menu's "Always on Top for Streams": every open window, and those opened after.
    pub fn set_always_on_top(&self, app: &AppHandle, enabled: bool) {
        self.always_on_top.store(enabled, Ordering::SeqCst);
        for open in self.by_url.lock().unwrap().values() {
            if let Some(window) = app.get_webview_window(&open.label) {
                let _ = window.set_always_on_top(enabled);
            }
        }
    }

    /// A window's own "Always on Top" item: that window alone, as the item is now ticked.
    pub fn on_menu_event(&self, app: &AppHandle, id: &str) {
        let Some(label) = id.strip_prefix(ITEM_PREFIX) else { return };
        let checked = self
            .by_url
            .lock()
            .unwrap()
            .values()
            .find(|open| open.label == label)
            .and_then(|open| open.always_on_top.as_ref())
            .and_then(|item| item.is_checked().ok());
        if let (Some(checked), Some(window)) = (checked, app.get_webview_window(label)) {
            let _ = window.set_always_on_top(checked);
        }
    }

    fn forget(&self, label: &str) {
        self.by_url.lock().unwrap().retain(|_, open| open.label != label);
    }

    /// `openInNewBrowserWindow`: the window of this address again if it is open, else a new one,
    /// answered when its page has loaded. Fails with the load's error when it does not (its
    /// `String(err)` read back into a name and a message).
    pub async fn open(&self, app: &AppHandle, host: &Arc<Host>, request: WindowRequest) -> Result<(), IpcError> {
        self.open_text(app, host, request).await.map_err(|text| match text.split_once(": ") {
            Some((name, message)) if !name.is_empty() && !name.contains(' ') => IpcError::named(name, message),
            _ => IpcError::new(text),
        })
    }

    async fn open_text(&self, app: &AppHandle, host: &Arc<Host>, request: WindowRequest) -> Result<(), String> {
        let existing = request.key.as_ref().and_then(|key| self.by_url.lock().unwrap().get(key).map(|open| open.label.clone()));
        if let Some(window) = existing.and_then(|label| app.get_webview_window(&label)) {
            if window.is_minimized().unwrap_or(false) {
                let _ = window.unminimize();
            }
            let _ = window.show();
            let _ = window.set_focus();
            return Ok(());
        }
        // `new URL(url)`: shell::window_request.
        let WindowRequest { key, address, hostname, text: url } = request;
        let label = format!("{LABEL_PREFIX}{}", self.made.fetch_add(1, Ordering::SeqCst) + 1);
        let always_on_top = self.is_always_on_top();

        let (loaded_tx, loaded_rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
        let (built_tx, built_rx) = tokio::sync::oneshot::channel::<Result<Option<CheckMenuItem<tauri::Wry>>, String>>();
        let (on_main, for_window, for_label) = (app.clone(), host.clone(), label.clone());
        app.run_on_main_thread(move || {
            let built = build(&on_main, &for_window, &for_label, address, &hostname, always_on_top, loaded_tx);
            let _ = built_tx.send(built.map_err(|err| format!("Error: {err:#}")));
        })
        .map_err(|err| format!("Error: {err}"))?;
        let item = built_rx.await.map_err(|_| "Error: the window was not made".to_string())??;

        // The load is waited for, and only then is the window one that is asked for again.
        match loaded_rx.await {
            Ok(Ok(())) => {
                if let (Some(key), Some(_)) = (key, app.get_webview_window(&label)) {
                    self.by_url.lock().unwrap().insert(key, Open { label, always_on_top: item });
                }
                Ok(())
            }
            Ok(Err(err)) => {
                log::error!("{err}");
                // The window that failed is closed, not left hidden: a hidden window would count
                // as an open one and keep the launcher running after the main window is closed,
                // with no window to see.
                if let Some(window) = app.get_webview_window(&label) {
                    let _ = window.destroy();
                }
                Err(err)
            }
            // Closed before it loaded.
            Err(_) => Err(format!("Error: ERR_FAILED (-2) loading '{url}'")),
        }
    }
}

/// On the main thread.
fn build(
    app: &AppHandle,
    host: &Arc<Host>,
    label: &str,
    address: tauri::Url,
    hostname: &str,
    always_on_top: bool,
    loaded: tokio::sync::oneshot::Sender<Result<(), String>>,
) -> anyhow::Result<Option<CheckMenuItem<tauri::Wry>>> {
    let version = app.package_info().version.to_string();
    let title = host.env.app_name();
    let loaded = Arc::new(Mutex::new(Some(loaded)));
    // Windows: the page is loaded by webview_windows::attach_external, which hears how the load ended.
    let start = if cfg!(windows) { WebviewUrl::External("about:blank".parse()?) } else { WebviewUrl::External(address.clone()) };
    let for_links = host.clone();
    let mut builder = WebviewWindowBuilder::new(app, label, start)
        // Until the page has a title of its own.
        .title(&title)
        .inner_size(944.0, 501.0)
        .visible(false)
        .always_on_top(always_on_top)
        .background_color(tauri::window::Color(BACKGROUND_COLOR.0, BACKGROUND_COLOR.1, BACKGROUND_COLOR.2, 255))
        .user_agent(&crate::window::user_agent(&title, &version))
        // `partition: "temp:<hostname>"`: cookies and the rest are a site's own, and are not kept.
        .incognito(true)
        .on_new_window(move |url, _features| {
            for_links.open_external(url.as_str());
            NewWindowResponse::Deny
        })
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        });
    #[cfg(not(windows))]
    {
        let (for_load, for_show) = (loaded.clone(), address.clone());
        builder = builder.on_page_load(move |window, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished && payload.url().host_str() == for_show.host_str() {
                let _ = window.show();
                if let Some(loaded) = for_load.lock().unwrap().take() {
                    let _ = loaded.send(Ok(()));
                }
            }
        });
        let _ = hostname;
    }
    // "This menu will only exist on Windows and Linux": macOS has the main menu's item for all of them.
    #[cfg(not(target_os = "macos"))]
    let item = {
        let item = CheckMenuItem::with_id(app, format!("{ITEM_PREFIX}{label}"), "Always on Top", true, always_on_top, None::<&str>)?;
        builder = builder.menu(Menu::with_items(app, &[&Submenu::with_items(app, "Window", true, &[&item])?])?);
        Some(item)
    };
    #[cfg(target_os = "macos")]
    let item = None;
    #[cfg(windows)]
    {
        builder = builder.with_environment(crate::webview_windows::external_environment(host, hostname)?);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(icon) = crate::window::window_icon(host) {
        builder = builder.icon(icon)?;
    }
    let window = builder.build()?;
    #[cfg(not(target_os = "macos"))]
    {
        // `autoHideMenuBar: true`.
        let _ = window.hide_menu();
    }
    // `width: 960, height: 540`: the window's outer size, in the middle of the screen.
    crate::window::place_at_start(app, &window, 960.0, 540.0);
    let (for_close, for_host) = (label.to_string(), host.clone());
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            for_host.browser_windows.forget(&for_close);
        }
    });
    #[cfg(windows)]
    crate::webview_windows::attach_external(&window, host.clone(), address.to_string(), loaded)?;
    #[cfg(target_os = "linux")]
    crate::linux::webview::attach(&window, host.clone(), crate::linux::webview::Kind::External)?;
    #[cfg(target_os = "macos")]
    crate::mac::webview::attach(&window, host.clone(), crate::mac::webview::Kind::External)?;
    Ok(item)
}
