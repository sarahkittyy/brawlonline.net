//! The launcher's WebKitGTK web view on Linux, set up to act as the launcher does on every
//! platform (webview_windows.rs is the Windows side). What Tauri and wry leave at WebKit's defaults
//! is set here: the context menu, developer tools, what the page may do (permissions, sound
//! without a click, the clipboard), downloads (asked where with a save dialog), the zoom keys and
//! pinch, the paths of files dropped on the page or picked in its file dialog, and the page's process watched (main.log; the
//! page loaded again after its process ended).

use crate::host::Host;
use crate::interface_zoom::{interface_zoom_key, KeyInput};
use gtk::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::WebviewWindow;
use webkit2gtk::{
    ContextMenuAction, ContextMenuExt, ContextMenuItem, DownloadExt, FileChooserRequestExt, HardwareAccelerationPolicy, PermissionRequestExt, SettingsExt, URIRequestExt,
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

/// Hardware acceleration turned off when the setting is off (read before the window).
pub fn set_hardware_acceleration(on: bool) {
    HARDWARE_ACCELERATION.store(on, Ordering::SeqCst);
    if !on {
        log::warn!("Hardware acceleration is off (Settings > Advanced)");
    }
}

/// Sets up the window's web view. On the GTK thread, after the window is built.
pub fn attach(window: &WebviewWindow, host: Arc<Host>, kind: Kind) -> anyhow::Result<()> {
    super::keep_menu_bar_hidden(window);
    let window_for_watch = window.clone();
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
                follow_drops(&webview, host.clone());
                follow_picks(&webview);
                watch_process(&webview, window_for_watch.clone());
                super::drag::follow_presses(&webview);
                page_probe(&webview, &host);
            }
        })
        .map_err(|err| anyhow::anyhow!("the web view: {err}"))
}

fn apply_settings(webview: &webkit2gtk::WebView, host: &Host, kind: Kind) {
    let Some(settings) = WebViewExt::settings(webview) else { return };
    let development = host.env.development && kind == Kind::Page;
    // Developer tools exist in development only, and for a test run's page
    // debugging (the inspector's server, `rendering::prepare`).
    settings.set_enable_developer_extras(development || (kind == Kind::Page && host.env.test_mode && host.env.remote_debugging_port.is_some()));
    // The page's sounds play whether or not the player has clicked in it yet (the chat and invite
    // sounds of a launcher left in the background), as on Windows.
    settings.set_media_playback_requires_user_gesture(false);
    // The page has the clipboard: copy and paste from script.
    settings.set_javascript_can_access_clipboard(kind == Kind::Page);
    // No back and forward by swipes or the mouse's side buttons.
    settings.set_enable_back_forward_navigation_gestures(false);
    if !HARDWARE_ACCELERATION.load(Ordering::SeqCst) {
        // The page drawn on the CPU.
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    }
    // No sounds or videos where GStreamer has no autoaudiosink: WebKit's page process crashes or
    // freezes setting one up (`super::audio_sink_installed`). The page's <video> elements are then
    // inert (HTMLUnknownElement); `new Audio()` still works with media off, so the page has no
    // Audio either (`NO_AUDIO_SHIM`).
    if !super::audio_sink_installed() {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            // (main.log; `log::warn!` goes to stderr only.)
            ppo_core::Scope::new("").warn(
                "GStreamer's autoaudiosink is not installed (gst-plugins-good): the launcher's sounds and videos are off, as WebKit's page process crashes setting one up without it",
            )
        });
        settings.set_enable_media(false);
    }
}

/// The page's process watched (`ppo_main::hang_watch`, as webview_windows.rs's `watch_processes`):
/// main.log says when the page stops answering, answers again, and when its process ends and why.
/// A page whose process ended leaves the window empty: the GTK window's grey, for good, with
/// nothing in main.log (board card, launcher 0.2.59 on Arch: the Home page's placeholders for about
/// a minute, then a grey window). It is loaded again, so the launcher comes back by itself; at most
/// `RELOADS_AT_MOST` times a run, so a page that ends every time is not loaded for ever.
fn watch_process(webview: &webkit2gtk::WebView, window: WebviewWindow) {
    use ppo_main::hang_watch::{watch_window, GoneDetails, WatchedWindow, STACK_WAIT_MS};
    use webkit2gtk::WebProcessTerminationReason;

    const LOG: ppo_core::Scope = ppo_core::Scope::new("");
    const RELOADS_AT_MOST: u32 = 3;
    struct Watched(WebviewWindow);
    impl WatchedWindow for Watched {
        fn is_visible(&self) -> bool {
            self.0.is_visible().unwrap_or(false)
        }
        fn is_minimized(&self) -> bool {
            self.0.is_minimized().unwrap_or(false)
        }
        fn is_focused(&self) -> bool {
            self.0.is_focused().unwrap_or(false)
        }
        // (A frozen page's JavaScript stack is not read here.)
        fn collect_javascript_call_stack(&self) -> Option<futures::future::BoxFuture<'static, Result<Option<String>, ()>>> {
            None
        }
    }
    let log: ppo_main::hang_watch::Log = Arc::new(|message: &str| LOG.warn(message));
    let watch = Arc::new(watch_window(Arc::new(Watched(window)), log.clone(), Arc::new(ppo_common::js::date_now), STACK_WAIT_MS));
    let answering = watch.clone();
    webview.connect_is_web_process_responsive_notify(move |webview| {
        if webview.is_web_process_responsive() {
            answering.responsive();
        } else {
            // (The watch reads the page's stack in a task.)
            let _runtime = tauri::async_runtime::handle().inner().enter();
            answering.unresponsive();
        }
    });
    let reloads = std::cell::Cell::new(0u32);
    webview.connect_web_process_terminated(move |webview, reason| {
        let reason = match reason {
            WebProcessTerminationReason::Crashed => "crashed",
            WebProcessTerminationReason::ExceededMemoryLimit => "oom",
            WebProcessTerminationReason::TerminatedByApi => "killed",
            _ => "abnormal-exit",
        };
        // (WebKitGTK gives no exit code.)
        watch.render_process_gone(&GoneDetails { reason: reason.to_string(), exit_code: f64::NAN, process_type: None, name: None });
        if reloads.get() >= RELOADS_AT_MOST {
            log(&format!("The launcher's page is not loaded again: its process ended {} times", RELOADS_AT_MOST + 1));
            return;
        }
        reloads.set(reloads.get() + 1);
        log("The launcher's page is loaded again");
        webview.reload();
    });
}

/// No menu on a right click, except in development ("Inspect element").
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

/// The page is granted every permission it asks for: no prompt is ever shown.
fn allow_permissions(webview: &webkit2gtk::WebView) {
    webview.connect_permission_request(|_, request| {
        request.allow();
        true
    });
}

/// A download asks where to save it with a save dialog (the suggested file in the downloads
/// folder) and is cancelled when the dialog is cancelled. WebKitGTK would save it to the downloads
/// folder without asking. The web view's context is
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
        // (The response's MIME type is not asked about: whatever comes is saved.)
        let _ = download.response().map(|response| response.mime_type());
    });
}

/// A pinch on a touchpad does not zoom the page (as WebView2's `IsPinchZoomEnabled(false)` on
/// Windows).
fn no_pinch_zoom(webview: &webkit2gtk::WebView) {
    webview.connect_event(|_, event| {
        if event.event_type() == gtk::gdk::EventType::TouchpadPinch {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
}

/// The zoom keys (interface_zoom.rs): Ctrl with + = - _ or 0 changes the Interface Size, and the
/// page never sees the key.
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

/// What a drop on the page brings: its file:// list, kept so that the bridge's question about a
/// dropped File (`getPathForFile`) can be answered (`file_posted`); the page has no way to see where a
/// File came from. From 2.52 on WebKitGTK does not even hand it the files (bug report #1153), so the page is told of
/// them too (`ppo:draggedFiles`: src/tauri/bridge/file_drops.ts). WebKit asks for the list as a drag comes over
/// the window, so both are there before the drop.
fn follow_drops(webview: &webkit2gtk::WebView, host: Arc<Host>) {
    webview.connect_drag_data_received(move |_, _, _, _, data, _, _| {
        // WebKit asks for each kind of data the drag has.
        if data.target().name() != "text/uri-list" {
            return;
        }
        let paths: Vec<_> = data.uris().iter().filter_map(|uri| gio::File::for_uri(uri).path()).collect();
        let files: Vec<serde_json::Value> = paths.iter().filter_map(|path| dragged_file(path)).collect();
        crate::dropped_files::came_in(paths);
        host.deliver("ppo:draggedFiles", &[files.into()]);
    });
}

/// A file or folder dragged over the page, as the page's File shows it (`dropped_files::path_of` finds it
/// again by its name and size); none for what cannot be read.
fn dragged_file(path: &std::path::Path) -> Option<serde_json::Value> {
    let metadata = ppo_common::fs_stat::metadata(path).ok()?;
    let modified = metadata.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| since.as_millis() as u64);
    Some(serde_json::json!({ "name": path.file_name()?.to_string_lossy(), "size": metadata.len(), "lastModified": modified }))
}

/// The page's own file dialog (`<input type="file">`), shown here as WebKit's handler shows it, so that the paths of
/// the files picked are kept as a drop's are: WebKit would hand the page the files and tell nobody where they are
/// (bug report #996).
fn follow_picks(webview: &webkit2gtk::WebView) {
    webview.connect_run_file_chooser(|_, request| {
        let request = request.clone();
        glib::MainContext::default().spawn_local(async move {
            let before = request.selected_files().first().map(|path| path.to_string());
            let picked = super::dialogs::pick_files(request.selects_multiple(), request.mime_types_filter(), before).await;
            if picked.is_empty() {
                request.cancel();
                return;
            }
            crate::dropped_files::came_in(picked.iter().map(std::path::PathBuf::from));
            request.select_files(&picked.iter().map(String::as_str).collect::<Vec<_>>());
        });
        true
    });
}

/// The bridge's `ppo:filePathPosted` with the File's name, size and modification time (added by
/// `DROPPED_FILE_SHIM`): its path is that of the latest file dropped or picked of that name and size.
pub fn file_posted(args: &[serde_json::Value], host: &Host) {
    let Some(id) = args.first().and_then(|id| id.as_str()) else { return };
    let file = args.get(1).cloned().unwrap_or_default();
    let path = crate::dropped_files::path_of(file["name"].as_str().unwrap_or_default(), file["size"].as_u64());
    host.dropped_files.put(id.to_string(), path);
}

/// The page's `Audio` taken away where GStreamer has no autoaudiosink (`super::audio_sink_installed`):
/// turning the web view's media off leaves `new Audio(url).play()` working, and that crashes the
/// page's process there as a video does (seen in WebKitGTK 2.52.6). The chat and invite sounds
/// (renderer lib/social/sounds.ts) play nothing without it.
pub const NO_AUDIO_SHIM: &str = "try { delete window.Audio; } catch (err) {}\n";

/// What the page needs before the bridge so that a dropped File can be handed over as on Windows:
/// the line the page's bridge (src/tauri/bridge/host.ts, `sendWithObjects`) looks for (WebView2's
/// `postMessageWithAdditionalObjects`), which here posts the same call through Tauri's own line
/// with the File's name, size and time. The page sees `window.chrome` as an object, as on Windows.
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
/// as "[page-probe] <JSON>". Test mode only; how packaging/linux/README.md's measurements were made.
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
