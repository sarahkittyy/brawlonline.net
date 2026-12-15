//! WebKitGTK told to be the window Electron's Chromium was on Linux (webview_windows.rs is the
//! Windows side). What Tauri and wry leave at WebKit's defaults is set here: the context menu,
//! developer tools, what the page may do (permissions, sound without a click, the clipboard),
//! downloads (Electron's save dialog), the zoom keys and pinch, and the paths of files dropped on
//! the page.

use crate::host::Host;
use crate::interface_zoom::{interface_zoom_key, KeyInput};
use gtk::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::WebviewWindow;
use webkit2gtk::{
    ContextMenuAction, ContextMenuExt, ContextMenuItem, DownloadExt, HardwareAccelerationPolicy, PermissionRequestExt, SettingsExt, URIRequestExt,
    URIResponseExt, WebContextExt, WebViewExt,
};

/// Which window the web view is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The launcher's own page (app://launcher/).
    Page,
    /// A web page opened from it (browser_windows.rs).
    External,
    /// The hand-over window (no script, nothing to click).
    HandOver,
}

/// Settings > Advanced > Hardware Acceleration, as it was when the launcher started.
static HARDWARE_ACCELERATION: AtomicBool = AtomicBool::new(true);

/// main.ts `app.disableHardwareAcceleration()` when the setting is off (read before the window).
pub fn set_hardware_acceleration(on: bool) {
    HARDWARE_ACCELERATION.store(on, Ordering::SeqCst);
    if !on {
        log::warn!("Hardware acceleration is off (Settings > Advanced)");
    }
}

/// Sets up the window's web view. On the GTK thread, after the window is built.
pub fn attach(window: &WebviewWindow, host: Arc<Host>, kind: Kind) -> anyhow::Result<()> {
    window
        .with_webview(move |webview| {
            let webview = webview.inner();
            apply_settings(&webview, &host, kind);
            no_context_menu(&webview, host.env.development && kind == Kind::Page);
            if kind == Kind::HandOver {
                return;
            }
            allow_permissions(&webview);
            save_downloads(&webview);
            no_pinch_zoom(&webview);
            if kind == Kind::Page {
                follow_keys(&webview);
                follow_drops(&webview);
                super::drag::follow_presses(&webview);
                page_probe(&webview, &host);
            }
        })
        .map_err(|err| anyhow::anyhow!("the web view: {err}"))
}

fn apply_settings(webview: &webkit2gtk::WebView, host: &Host, kind: Kind) {
    let Some(settings) = WebViewExt::settings(webview) else { return };
    let development = host.env.development && kind == Kind::Page;
    // Developer tools exist in development only (electron-debug), and for a test run's page
    // debugging (the inspector's server, `rendering::prepare`).
    settings.set_enable_developer_extras(development || (kind == Kind::Page && host.env.test_mode && host.env.remote_debugging_port.is_some()));
    // Electron plays a page's sounds whether or not the player has clicked in it yet (the chat and
    // invite sounds of a launcher left in the background): `--autoplay-policy=no-user-gesture-required`.
    settings.set_media_playback_requires_user_gesture(false);
    // Electron grants the page the clipboard (no permission handler): copy and paste from script.
    settings.set_javascript_can_access_clipboard(kind == Kind::Page);
    // No back and forward by swipes or the mouse's side buttons.
    settings.set_enable_back_forward_navigation_gestures(false);
    if !HARDWARE_ACCELERATION.load(Ordering::SeqCst) {
        // Chromium's `--disable-gpu`: the page drawn on the CPU.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
}

/// No menu on a right click: Electron shows none unless the app builds one, and the launcher
/// builds one in development only ("Inspect element", menu.ts).
fn no_context_menu(webview: &webkit2gtk::WebView, development: bool) {
    webview.connect_context_menu(move |_, menu, _, _| {
        if !development {
            return true;
        }
        menu.remove_all();
        menu.append(&ContextMenuItem::from_stock_action(ContextMenuAction::InspectElement));
        false
    });
}

/// Electron grants a page every permission it asks for unless the app installs a handler, and the
/// launcher installs none: no prompt is ever shown.
fn allow_permissions(webview: &webkit2gtk::WebView) {
    webview.connect_permission_request(|_, request| {
        request.allow();
        true
    });
}

/// Electron with no `will-download` handler asks where to save a download with a save dialog (the
/// suggested file in the downloads folder) and cancels the download when the dialog is cancelled.
/// WebKitGTK would save it to the downloads folder without asking. The web view's context is
/// shared by the windows of one profile folder: set up once.
fn save_downloads(webview: &webkit2gtk::WebView) {
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(context) = webview.context() else { return };
    if DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    context.connect_download_started(|_, download| {
        download.connect_decide_destination(|download, suggested| {
            let downloads = glib::user_special_dir(glib::UserDirectory::Downloads).unwrap_or_else(glib::home_dir);
            let default_path = downloads.join(suggested).to_string_lossy().into_owned();
            let title = download.request().and_then(|request| request.uri()).map(|uri| uri.to_string()).unwrap_or_default();
            let download = download.clone();
            let options = ppo_main::setup::SaveDialogOptions { default_path, filters: Vec::new() };
            glib::MainContext::default().spawn_local(async move {
                let chosen = super::dialogs::save_dialog(&options, Some(&title)).await;
                match chosen {
                    Some(path) => download.set_destination(&super::desktop::file_uri(std::path::Path::new(&path))),
                    None => download.cancel(),
                }
            });
            true
        });
        // (The response's MIME type is not asked about: Electron saves whatever comes.)
        let _ = download.response().map(|response| response.mime_type());
    });
}

/// A pinch on a touchpad does not zoom the page (WebView2's `IsPinchZoomEnabled(false)` on Windows:
/// Chromium's window in Electron does not either).
fn no_pinch_zoom(webview: &webkit2gtk::WebView) {
    webview.connect_event(|_, event| {
        if event.event_type() == gtk::gdk::EventType::TouchpadPinch {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
}

/// interface_zoom.ts `before-input-event`: Ctrl with + = - _ or 0 changes the Interface Size, and
/// the page never sees the key.
fn follow_keys(webview: &webkit2gtk::WebView) {
    webview.connect_key_press_event(|_, event| {
        let state = event.state();
        let typed = event.keyval().to_unicode().map(|c| c.to_string()).unwrap_or_default();
        let input = KeyInput {
            key_down: true,
            key: typed,
            control: state.contains(gtk::gdk::ModifierType::CONTROL_MASK),
            meta: false,
            alt: state.contains(gtk::gdk::ModifierType::MOD1_MASK),
            shift: state.contains(gtk::gdk::ModifierType::SHIFT_MASK),
        };
        if let Some(zoom) = interface_zoom_key(&input, false) {
            crate::window::zoom_key(zoom);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
}

/// Files dropped on the page lately: their paths, newest drop last.
static DROPS: Mutex<Vec<std::path::PathBuf>> = Mutex::new(Vec::new());

/// What a drop on the page brings: its file:// list, kept so that the bridge's question about a
/// dropped File (`getPathForFile`) can be answered (`file_posted`). WebKitGTK hands the page the
/// files themselves; the page has no way to see where they came from.
fn follow_drops(webview: &webkit2gtk::WebView) {
    webview.connect_drag_data_received(|_, _, _, _, data, _, _| {
        let paths: Vec<std::path::PathBuf> = data.uris().iter().filter_map(|uri| gio::File::for_uri(uri).path()).collect();
        if paths.is_empty() {
            return;
        }
        let mut drops = DROPS.lock().unwrap();
        drops.extend(paths);
        // A few drops back is enough: the page asks right after the drop.
        let excess = drops.len().saturating_sub(256);
        drops.drain(..excess);
    });
}

/// The bridge's `ppo:filePathPosted` with the File's name, size and modification time (added by
/// `DROPPED_FILE_SHIM`): its path is the latest dropped file of that name and size.
pub fn file_posted(args: &[serde_json::Value], host: &Host) {
    let Some(id) = args.first().and_then(|id| id.as_str()) else { return };
    let file = args.get(1).cloned().unwrap_or_default();
    let name = file["name"].as_str().unwrap_or_default();
    let size = file["size"].as_u64();
    let path = DROPS
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|path| {
            path.file_name().is_some_and(|n| n.to_string_lossy() == name)
                && size.is_none_or(|size| std::fs::metadata(path).map(|m| m.len() == size).unwrap_or(false))
        })
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();
    host.dropped_files.put(id.to_string(), path);
}

/// What the page needs before the bridge so that a dropped File can be handed over as on Windows:
/// the line `bridge/host.ts` `sendWithObjects` looks for (WebView2's `postMessageWithAdditionalObjects`),
/// which here posts the same call through Tauri's own line with the File's name, size and time.
/// The page sees `window.chrome` as in Electron (an object, there an empty one).
pub const DROPPED_FILE_SHIM: &str = r#"(function () {
  if (window.chrome && window.chrome.webview) return;
  var line = {
    postMessageWithAdditionalObjects: function (message, objects) {
      try {
        var call = JSON.parse(message);
        var file = objects && objects[0];
        if (file && call && call.payload && Array.isArray(call.payload.args)) {
          call.payload.args.push({ name: String(file.name), size: Number(file.size), lastModified: Number(file.lastModified) });
        }
        window.ipc.postMessage(JSON.stringify(call));
      } catch (err) {
        console.error(err);
      }
    },
  };
  var chrome = window.chrome || {};
  Object.defineProperty(chrome, "webview", { value: line, enumerable: false, configurable: true });
  if (!window.chrome) Object.defineProperty(window, "chrome", { value: chrome, writable: true, enumerable: true, configurable: true });
})();
"#;

/// A test run's look into the page (`PPO_TEST_PAGE_PROBE`: a file with the body of an async
/// function): run once the page has loaded and again on each load, its answer printed on stderr
/// as "[page-probe] <JSON>". Test mode only; how the Linux measurements of UNIX_BUILD.md were made.
fn page_probe(webview: &webkit2gtk::WebView, host: &Host) {
    if !host.env.test_mode {
        return;
    }
    let Some(file) = std::env::var_os("PPO_TEST_PAGE_PROBE") else { return };
    let Ok(body) = std::fs::read_to_string(&file) else { return };
    let delay_ms: u64 = std::env::var("PPO_TEST_PAGE_PROBE_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000);
    webview.connect_load_changed(move |webview, event| {
        if event != webkit2gtk::LoadEvent::Finished || !webview.uri().is_some_and(|uri| uri.starts_with("app://")) {
            return;
        }
        let (webview, body) = (webview.clone(), body.clone());
        glib::timeout_add_local_once(std::time::Duration::from_millis(delay_ms), move || {
            webview.call_async_javascript_function(
                &format!("return JSON.stringify(await (async () => {{ {body} }})());"),
                None,
                None,
                None,
                gio::Cancellable::NONE,
                |result| {
                    use std::io::Write;
                    let text = match result {
                        Ok(value) => value.to_string(),
                        Err(err) => format!("{{\"error\":{}}}", serde_json::Value::String(err.to_string())),
                    };
                    let _ = writeln!(std::io::stderr(), "[page-probe] {text}");
                },
            );
        });
    });
}
