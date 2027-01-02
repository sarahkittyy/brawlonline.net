//! The launcher's main window.
//!
//! The rules it keeps (players and the page rely on them):
//! - Size: 1280 x 750 outer at start, in the middle of the primary screen's work area; neither size
//!   nor place is remembered between runs. The Interface Size setting (interface_zoom.rs) grows the
//!   window around the same page room (1264 x 711 on Windows 11) and sets its smallest size
//!   (980 x 450 at 100 %; none in development). It is applied again after every load and at the end
//!   of a move (Windows: `WM_EXITSIZEMOVE`; elsewhere 300 ms after the last move), as another screen
//!   may not fit the size.
//! - Shown at the page's first contentful paint (the bridge's `ppo:firstPaint`; at most 5 s after
//!   the load), never white or empty; on Linux at the load, as WebKitGTK does not paint a window
//!   that is not shown; minimized instead with START_MINIMIZED.
//! - Background `#1c1c1c` until the page applies its theme; the title is the app's name ("Brawl
//!   Online-dev" from a checkout) and the page's `<title>` never changes it.
//! - The menu bar of Windows and Linux is hidden and shown by Alt (menu.rs); macOS has the app's
//!   menu and an overlay title bar (the page up to the window's top, the three buttons inset).
//! - Closing the window quits the launcher on Windows and Linux; on macOS the launcher stays and the
//!   Dock icon or the Window menu opens the window again (main.rs).
//! - A link that would open a window (`window.open`, `target=_blank`) opens in the player's browser.
//! - The user agent is fixed (`user_agent`), so servers and their logs see the same strings
//!   whatever engine version the system's web view has.

use crate::host::Host;
use crate::interface_zoom::{InterfaceZoom, Rectangle, Size, ZoomKey, ZoomWindow};
use crate::protocols::{APP_HOST, APP_SCHEME};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

const LOG: ppo_core::Scope = ppo_core::Scope::new("");

pub const MAIN_WINDOW: &str = "main";

// Neutral until the page applies the theme.
const BACKGROUND_COLOR: (u8, u8, u8) = (0x1c, 0x1c, 0x1c);

/// The Chromium version the page names in its user agent and `Sec-CH-UA` brands. See `user_agent`.
pub const CHROME_VERSION: &str = "132.0.6834.210";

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

/// The page `file` (in dist/renderer) as an app:// URL.
pub fn app_scheme_url(file: &str) -> String {
    format!("{APP_SCHEME}://{APP_HOST}/{file}")
}

/// The page's `navigator.userAgent`, and the User-Agent of what it loads (pictures from the
/// launcher's servers and from game art sites): a Chromium one naming the app (its name without
/// spaces, and its version). WebView2's own would name Edge.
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
         Chrome/{CHROME_VERSION} Safari/537.36"
    )
}

/// What runs in the page before its own scripts: the bridge.
fn initialization_script(app: &AppHandle, host: &Host) -> Result<String> {
    let bridge = std::fs::read_to_string(&host.env.bridge_script)
        .with_context(|| format!("the page bridge {}", host.env.bridge_script.display()))?;
    // Linux: the web view's line for a dropped File's path, which WebView2 has (linux/webview.rs).
    #[cfg(target_os = "linux")]
    let bridge = format!("{}{bridge}", crate::linux::webview::DROPPED_FILE_SHIM);
    // Linux without GStreamer's autoaudiosink: no Audio for the page to play a sound with (linux/webview.rs).
    #[cfg(target_os = "linux")]
    let bridge = if crate::linux::audio_sink_installed() { bridge } else { format!("{}{bridge}", crate::linux::webview::NO_AUDIO_SHIM) };
    // macOS: the same line for WKWebView (mac/webview.rs).
    #[cfg(target_os = "macos")]
    let bridge = format!("{}{bridge}", crate::mac::webview::DROPPED_FILE_SHIM);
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
        // With the key only this page is given (protocols.rs `sync`).
        "syncUrl": format!("{}{}/", scheme_url("ppo-sync", "localhost"), crate::protocols::sync_key()),
        // For the one call the bridge writes out itself (a dropped File handed to the web view:
        // src/tauri/bridge). The bridge keeps it to itself.
        "invokeKey": app.invoke_key(),
    });
    let page = app_scheme_url("");
    // Only in the launcher's own page: a page it navigates to gets none of this.
    Ok(format!(
        "if (location.href.startsWith({page})) {{\nwindow.__PPO_BRIDGE_START__ = {start};\n{bridge}\n}}",
        page = json!(page),
    ))
}

/// Runs in every site the page holds in a frame (the P+ Dojo), not in the launcher's own page: `history.replaceState`
/// past the web view's limit is left out, as in Chromium. WebKit (Linux, macOS) throws from the 101st in 10 s on, and
/// the Dojo writes the shown frame into its address at every step without catching that, so a quick drag through a
/// move's frames ended its page: blank until opened again (bug report #1182).
const FRAMED_SITE_SHIM: &str = r#"(function () {
  if (window.top === window) return;
  var replaceState = History.prototype.replaceState;
  History.prototype.replaceState = function () {
    try {
      return replaceState.apply(this, arguments);
    } catch (err) {
      if (!err || err.name !== "SecurityError") throw err;
    }
  };
})();
"#;

/// The app and its host, for what reaches the window from outside it (a key, a menu item, an event
/// of the settings module).
static APP: OnceLock<(AppHandle, Arc<Host>)> = OnceLock::new();

/// The main window's size by the Interface Size setting, while the window is open.
static ZOOM: Mutex<Option<InterfaceZoom>> = Mutex::new(None);

/// Counts the main window's moves, so that only the last of a run of them is acted on.
static MOVES: AtomicU64 = AtomicU64::new(0);

/// A main window's page has loaded once. Never cleared: on macOS a window opened again counts as
/// loaded from the start.
static DID_FINISH_LOAD: AtomicBool = AtomicBool::new(false);

pub fn app() -> Option<&'static (AppHandle, Arc<Host>)> {
    APP.get()
}

/// A main window is open or on its way (set as `create_window` starts).
static OPENING: AtomicBool = AtomicBool::new(false);

/// What the app and its host are, for what reaches the window from outside it.
pub fn set_app(app: &AppHandle, host: &Arc<Host>) {
    let _ = APP.set((app.clone(), host.clone()));
}

/// `<userData>/temp` emptied before the app has fully started and replays are being loaded for
/// playback.
async fn clear_temp_folder_at_start(host: &Host) {
    let tmp_dir = host.env.user_data_dir.join("temp");
    let cleared = async {
        // Recursive and forced: a folder that is not there is fine. A file another program holds
        // open is left pending or EBUSY (ppo-common's `node_fs::rm`).
        let options = ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
        ppo_common::node_fs::rm(&tmp_dir, options).await.map_err(|err| err.message)?;
        ppo_common::fs_stat::create_dir_all_async(&tmp_dir).await.map_err(|err| ppo_platform::node_error::message(&err, "mkdir", &tmp_dir, None))
    };
    if let Err(message) = cleared.await {
        // silently fail since this isn't a critical issue
        LOG.error(format!("Could not clear temp folder on startup due to:\n      {message}"));
    }
}

/// Makes the main window: resolves once the window is made (its page still loads). It waits for
/// the settings module's settings (the zoom, hardware acceleration, the page storage's marker).
pub async fn create_window(app: &AppHandle, host: &Arc<Host>) {
    OPENING.store(true, Ordering::SeqCst);
    // Windows: WebView2, which the window is made with, installed first when the system has none
    // (webview2_setup.rs). The player closing its box quits the launcher.
    #[cfg(windows)]
    if !crate::webview2_setup::ensure(&host.env.app_name()).await {
        app.exit(0);
        return;
    }
    let settings = host.app_settings().await;
    // The page storage of earlier launcher versions is read before the page loads (legacy_storage.rs).
    crate::legacy_storage::start(&host.env.user_data_dir, settings.renderer_storage_moved).await;
    // clear temp files safely before the app has fully started and replays are being loaded for playback
    clear_temp_folder_at_start(host).await;
    let (made_tx, made_rx) = tokio::sync::oneshot::channel();
    let (on_main, host) = (app.clone(), host.clone());
    let opened = app.run_on_main_thread(move || {
        if let Err(err) = create_main(&on_main, &host, &settings) {
            // In main.log and in a box, then the launcher ends: before, the reason went only to
            // stderr, which an installed launcher has nowhere, so the launcher ended with nothing
            // shown and nothing in main.log (a Windows 10 player whose 0.2.57 reached the server at
            // start and then ended, every time).
            LOG.error(format!("The main window did not open: {err:#}"));
            log::error!("The main window did not open: {err:#}");
            crate::applog::error_box(&format!("{title} could not open its window", title = host.env.app_name()), &window_failure_text(&err));
            on_main.exit(1);
        }
        let _ = made_tx.send(());
    });
    match opened {
        Ok(()) => {
            let _ = made_rx.await;
        }
        Err(err) => log::error!("The main window did not open: {err}"),
    }
}

/// Where the WebView2 runtime is installed from (the installer's box names it too:
/// packaging/win/installer.nsh).
const WEBVIEW2_DOWNLOAD: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

/// The box's text for a main window that did not open: the error, and where WebView2 is installed
/// from when it is WebView2 that did not start (missing, or removed with Edge though its registry
/// key says it is there, which the installer's check takes as installed).
fn window_failure_text(err: &anyhow::Error) -> String {
    let error = format!("{err:#}");
    if error.contains("WebView2") {
        format!("Brawl Online needs the Microsoft Edge WebView2 Runtime. Install it from {WEBVIEW2_DOWNLOAD} and open Brawl Online again.\n\n{error}")
    } else {
        error
    }
}

/// Makes the main window. On the main thread.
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
    SHOWN.store(false, Ordering::SeqCst);
    let for_links = host.clone();
    let page_prefix = app_scheme_url("");
    let mut builder = WebviewWindowBuilder::new(app, MAIN_WINDOW, start)
        // Titled with the app's name; the page's own title never replaces it.
        .title(&title)
        // Sized and placed below, once the frame around the page can be measured.
        .inner_size(1264.0, 711.0)
        // `show: false` until the page is ready (below).
        .visible(false)
        .background_color(tauri::window::Color(BACKGROUND_COLOR.0, BACKGROUND_COLOR.1, BACKGROUND_COLOR.2, 255))
        .user_agent(&user_agent(&title, &version))
        .data_directory(host.env.user_data_dir.join("webview"))
        // The page handles what is dragged over it itself (react-dropzone); Tauri's own handler
        // would keep those events from it.
        .disable_drag_drop_handler()
        .initialization_script(&initialization_script(app, host)?)
        // A link that would open a window opens in the player's browser.
        .on_new_window(move |url, _features| {
            for_links.open_link(url.as_str());
            NewWindowResponse::Deny
        })
        .on_page_load(move |_, payload| {
            if payload.event() != PageLoadEvent::Finished || !payload.url().as_str().starts_with(&page_prefix) {
                return;
            }
            // The zoom is set again on every load.
            apply_zoom();
            DID_FINISH_LOAD.store(true, Ordering::SeqCst);
            // Linux: WebKitGTK paints nothing in a window that is not shown, so the page's first
            // paint comes only once the window shows: it shows at the load (with the waiting
            // below, every start showed the window 5 s late: bug report #796, first contentful
            // paint 5.9 s after a load at 0.9 s).
            #[cfg(target_os = "linux")]
            first_paint();
            // The window shows at the page's first paint with something in it, which the bridge
            // tells (`first_paint`). Should it never come (no bridge), the window is shown all the
            // same a while after the load, rather than never.
            tauri::async_runtime::spawn(async {
                tokio::time::sleep(FIRST_PAINT_WAIT).await;
                if !SHOWN.load(Ordering::SeqCst) {
                    log::warn!("The page did not tell its first paint: the window is shown after its load");
                    first_paint();
                }
            });
        });
    // Not on Windows: WebView2 is Chromium, which never throws there.
    if !cfg!(windows) {
        builder = builder.initialization_script_for_all_frames(FRAMED_SITE_SHIM);
    }
    // The menu bar of Windows and Linux belongs to the window (hidden until Alt); the macOS one is
    // the app's (main.rs).
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.menu(crate::menu::build(app, host)?);
    }
    #[cfg(target_os = "macos")]
    {
        // No title bar: the page up to the window's top, the three buttons inset over it.
        builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
        // The page's storage in a store of the profile's own (macOS 14+; mac/webview.rs), and
        // WebKit's inspector in development only.
        builder = builder
            .profile_identifier(crate::mac::webview::store_identifier(&host.env.user_data_dir))
            .devtools(host.env.development);
    }
    #[cfg(windows)]
    {
        builder = builder.with_environment(crate::webview_windows::environment(host, settings)?);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(icon) = window_icon(host) {
        builder = builder.icon(icon)?;
    }
    let window = builder.build().context("the main window")?;
    #[cfg(not(target_os = "macos"))]
    {
        // Hidden until Alt.
        let _ = window.hide_menu();
    }
    place_at_start(app, &window, 1280.0, 750.0);
    // The window was made at its 100 % size and hidden; the zoom sizes it before it shows.
    *ZOOM.lock().unwrap() = Some(InterfaceZoom::attach(
        &Dips(&window),
        settings.interface_zoom.clone(),
        !host.env.development,
    ));
    window.on_window_event(|event| match event {
        // The page's `screenX`, `outerWidth`... (answered by the bridge) follow the window.
        WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            tell_window_rect();
            // Another screen may not fit this size. Windows tells the end
            // of a move itself (webview_windows.rs); elsewhere it is the last of a run of moves.
            if matches!(event, WindowEvent::Moved(_)) && !cfg!(windows) {
                let mine = MOVES.fetch_add(1, Ordering::SeqCst) + 1;
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    if MOVES.load(Ordering::SeqCst) == mine {
                        apply_zoom();
                    }
                });
            }
        }
        WindowEvent::Focused(focused) => {
            crate::gamecube_adapter::set_focused(*focused);
        }
        // The window is gone. (`DID_FINISH_LOAD` stays set.)
        WindowEvent::Destroyed => {
            crate::gamecube_adapter::set_focused(false);
            *ZOOM.lock().unwrap() = None;
            OPENING.store(false, Ordering::SeqCst);
            // Multiview is filled from this window's Spectate: it goes with it.
            crate::multiview_window::close();
        }
        _ => {}
    });
    #[cfg(windows)]
    crate::webview_windows::attach(&window, host.clone(), page)?;
    #[cfg(not(windows))]
    let _ = page;
    #[cfg(target_os = "linux")]
    {
        crate::linux::webview::set_hardware_acceleration(settings.hardware_acceleration);
        crate::linux::webview::attach(&window, host.clone(), crate::linux::webview::Kind::Page)?;
    }
    #[cfg(target_os = "macos")]
    crate::mac::webview::attach(&window, host.clone(), crate::mac::webview::Kind::Page)?;
    Ok(())
}

/// The window icon on Linux (assets/icon.png; Windows has the .ico's own
/// sizes, set in webview_windows.rs; macOS uses the bundle's icon). None where the assets aren't
/// next to the build.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn window_icon(host: &Host) -> Option<tauri::image::Image<'static>> {
    let bytes = std::fs::read(host.env.assets_dir.join("icon.png")).ok()?;
    tauri::image::Image::from_bytes(&bytes).ok()
}

/// Places a window of the size asked (its outer size, frame and all: the main window's is
/// 1280 x 750) in the middle of the primary screen's work area. Neither size nor place is kept from
/// one run to the next.
pub fn place_at_start(app: &AppHandle, window: &WebviewWindow, width: f64, height: f64) {
    let area = app
        .primary_monitor()
        .ok()
        .flatten()
        .map(|monitor| {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            Rectangle {
                x: f64::from(area.position.x) / scale,
                y: f64::from(area.position.y) / scale,
                width: f64::from(area.size.width) / scale,
                height: f64::from(area.size.height) / scale,
            }
        })
        .unwrap_or(Rectangle { x: 0.0, y: 0.0, width, height });
    // (Whole pixels, halves towards the top left, as Chromium centres a window.)
    Dips(window).set_bounds(Rectangle {
        x: area.x + ((area.width - width) / 2.0).floor(),
        y: area.y + ((area.height - height) / 2.0).floor(),
        width,
        height,
    });
}

/// The window as the zoom measures it: in DIPs (pixels divided by the screen's scale), its bounds
/// the outer ones.
struct Dips<'a>(&'a WebviewWindow);

impl Dips<'_> {
    fn scale(&self) -> f64 {
        self.0.scale_factor().unwrap_or(1.0)
    }

    /// The outer size in pixels, as `outer_pixels` makes it.
    fn outer_size_pixels(&self) -> (f64, f64) {
        let pair = |size: PhysicalSize<u32>| (f64::from(size.width), f64::from(size.height));
        match (self.0.outer_size(), self.0.inner_size()) {
            (Ok(outer), Ok(inner)) => outer_pixels(pair(outer), pair(inner)),
            (Ok(outer), Err(_)) => pair(outer),
            (Err(_), Ok(inner)) => pair(inner),
            _ => (0.0, 0.0),
        }
    }

    fn frame_pixels(&self) -> (f64, f64) {
        match self.0.inner_size() {
            Ok(inner) => {
                let (width, height) = self.outer_size_pixels();
                (width - f64::from(inner.width), height - f64::from(inner.height))
            }
            Err(_) => (0.0, 0.0),
        }
    }
}

/// A window's outer size from what the window system says of its outer and inner sizes (pixels):
/// the inner size (no frame) while the outer one is smaller than it. On Linux, tao keeps a
/// window's outer size as its position (`root_origin`: 0 x 0 for a new window) until the window's
/// first configure event, which a hidden window doesn't get on Wayland; the main window is made
/// hidden and sized before it shows, so its frame came out as minus its page, and the window
/// twice the size asked with a minimum as big (bug reports #792 and #795: on Wayland, the window
/// at the first start of 0.2.57 went past the bottom of the screen).
fn outer_pixels(outer: (f64, f64), inner: (f64, f64)) -> (f64, f64) {
    if outer.0 < inner.0 || outer.1 < inner.1 {
        inner
    } else {
        outer
    }
}

impl ZoomWindow for Dips<'_> {
    fn frame(&self) -> Size {
        let (width, height) = self.frame_pixels();
        Size { width: (width / self.scale()).round(), height: (height / self.scale()).round() }
    }

    fn bounds(&self) -> Rectangle {
        let scale = self.scale();
        let position = self.0.outer_position().unwrap_or_default();
        let (width, height) = self.outer_size_pixels();
        Rectangle {
            x: (f64::from(position.x) / scale).round(),
            y: (f64::from(position.y) / scale).round(),
            width: (width / scale).round(),
            height: (height / scale).round(),
        }
    }

    fn set_bounds(&self, bounds: Rectangle) {
        let scale = self.scale();
        let (frame_width, frame_height) = self.frame_pixels();
        // Tauri sizes a window by its page; the frame around it is taken off the outer size.
        let width = ((bounds.width * scale).round() - frame_width).max(1.0);
        let height = ((bounds.height * scale).round() - frame_height).max(1.0);
        let _ = self.0.set_size(PhysicalSize::new(width as u32, height as u32));
        let _ = self
            .0
            .set_position(PhysicalPosition::new((bounds.x * scale).round() as i32, (bounds.y * scale).round() as i32));
    }

    fn work_area(&self) -> Rectangle {
        // The screen the window is on, else the primary one, else the first. On Wayland GTK knows
        // neither for a window not shown yet (no surface to place, no primary screen), and the
        // window's own bounds as its "work area" kept Interface Size from growing it at the start
        // (bug report #792 at 125 %).
        let monitor = self
            .0
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| self.0.available_monitors().ok().and_then(|monitors| monitors.into_iter().next()));
        let Some(monitor) = monitor else {
            return self.bounds();
        };
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        Rectangle {
            x: (f64::from(area.position.x) / scale).round(),
            y: (f64::from(area.position.y) / scale).round(),
            width: (f64::from(area.size.width) / scale).round(),
            height: (f64::from(area.size.height) / scale).round(),
        }
    }

    fn set_minimum_size(&self, size: Size) {
        let frame = self.frame();
        let page = tauri::LogicalSize::new((size.width - frame.width).max(1.0), (size.height - frame.height).max(1.0));
        let _ = self.0.set_min_size(Some(page));
    }

    fn is_maximized(&self) -> bool {
        self.0.is_maximized().unwrap_or(false)
    }

    fn is_full_screen(&self) -> bool {
        self.0.is_fullscreen().unwrap_or(false)
    }

    fn set_zoom_factor(&self, factor: f64) {
        let _ = self.0.set_zoom(factor);
    }
}

/// Runs `change` on the main thread with the main window's zoom. A level it returns is stored as
/// the `interfaceZoom` setting (which comes back as a change of the setting, and sizes the window).
fn with_zoom(change: impl FnOnce(&mut InterfaceZoom, &dyn ZoomWindow) -> Option<u32> + Send + 'static) {
    let Some((app, host)) = APP.get() else { return };
    let (on_main, host) = (app.clone(), host.clone());
    let _ = app.run_on_main_thread(move || {
        let Some(window) = main_window(&on_main) else { return };
        let level = match ZOOM.lock().unwrap().as_mut() {
            Some(zoom) => change(zoom, &Dips(&window)),
            None => None,
        };
        if let Some(level) = level {
            tauri::async_runtime::spawn(async move { host.update_setting("interfaceZoom", json!(level)).await });
        }
    });
}

/// Applies the zoom: after a page load, a move of the window.
pub fn apply_zoom() {
    with_zoom(|zoom, window| {
        zoom.apply(window);
        None
    });
}

/// Ctrl (on macOS Cmd or Ctrl) with + = - _ or 0.
pub fn zoom_key(key: ZoomKey) {
    with_zoom(move |zoom, window| Some(zoom.key(window, key)));
}

/// Ctrl + mouse wheel.
pub fn zoom_wheel(zoom_in: bool) {
    zoom_key(if zoom_in { ZoomKey::In } else { ZoomKey::Out });
}

/// Whether Ctrl is down now: a wheel turn with it is a zoom, a pinch on a touchpad (which a page
/// sees as a wheel turn with Ctrl too) is not.
pub fn control_is_held() -> bool {
    #[cfg(windows)]
    {
        crate::webview_windows::control_is_held()
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// An event on its way to the page that the window acts on too: a change of the Interface Size
/// setting.
pub fn on_page_event(channel: &str, args: &[Value]) {
    if channel != "settings_settingChanged" {
        return;
    }
    let Some(updates) = args.first().and_then(|payload| payload["updates"].as_array()) else { return };
    for update in updates {
        if update["key"] == "interfaceZoom" {
            let value = update["value"].clone();
            with_zoom(move |zoom, window| zoom.setting_changed(window, value));
        }
    }
}

/// The main window has been shown (its page's first paint has come) since it was made.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// How long after the page's load the window waits for its first paint, at most (`first_paint`).
const FIRST_PAINT_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The page's first paint with something in it: the window is shown, or minimized with
/// START_MINIMIZED. The bridge tells the page's first contentful paint (`ppo:firstPaint`), which the
/// web view makes while the window is still hidden (WebView2 tells the program nothing of a paint).
pub fn first_paint() {
    let Some((app, host)) = APP.get() else { return };
    let (on_main, host) = (app.clone(), host.clone());
    let _ = app.run_on_main_thread(move || {
        let Some(window) = main_window(&on_main) else { return };
        if !SHOWN.swap(true, Ordering::SeqCst) {
            ready_to_show(&window, &host);
        }
    });
}

/// The main window's rectangle as the page reads it (`screenX`, `screenY`, `outerWidth`,
/// `outerHeight`, answered by the bridge): the window's outer bounds in DIPs.
pub fn main_window_rect() -> Option<[f64; 4]> {
    let (app, _) = APP.get()?;
    let window = main_window(app)?;
    let dips = Dips(&window);
    // Maximized, the window is its screen's work area; Windows' own frame reaches past it by the
    // width of the invisible borders.
    let bounds = if dips.is_maximized() && !dips.is_full_screen() { dips.work_area() } else { dips.bounds() };
    Some([bounds.x, bounds.y, bounds.width, bounds.height])
}

fn tell_window_rect() {
    let Some((_, host)) = APP.get() else { return };
    if let Some(rect) = main_window_rect() {
        host.deliver("ppo:windowRect", &[json!(rect)]);
    }
}

/// A key the page left alone (`ppo:menuKey`): the menu bar opens (Alt alone, Alt with a menu's
/// letter), or the menu item the key is the accelerator of runs. Windows and Linux: macOS's menu
/// takes its keys itself. (On Linux GTK runs a visible menu bar's accelerators before the page sees
/// the key; hidden, the bar leaves them to the page and this.)
pub fn menu_key(key: crate::menu::PageKey) {
    if !cfg!(any(windows, target_os = "linux")) {
        return;
    }
    let Some((app, host)) = APP.get() else { return };
    #[cfg(target_os = "linux")]
    if let Some(letter) = key.menu_bar() {
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = main_window(&on_main) {
                crate::linux::open_menu_bar(&window, letter);
            }
        });
        return;
    }
    #[cfg(windows)]
    if let Some(letter) = key.menu_bar() {
        if let Some(hwnd) = main_window(app).and_then(|window| window.hwnd().ok()) {
            crate::webview_windows::page_alt_key(hwnd, letter);
        }
        return;
    }
    if let Some(action) = key.action(host.env.development) {
        let (on_main, host) = (app.clone(), host.clone());
        let _ = app.run_on_main_thread(move || crate::menu::run(&on_main, &host, action));
    }
}

fn ready_to_show(window: &WebviewWindow, host: &Host) {
    // (Minimized and shown: a window that was never shown is not in the taskbar until it is.)
    let result = if host.env.start_minimized { window.minimize().and_then(|()| window.show()) } else { window.show() };
    if let Err(err) = result {
        log::error!("The main window could not be shown: {err}");
    }
}

/// The main window, while it is open.
pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_WINDOW)
}

/// The main window's page has loaded once (what menu.rs waits for).
pub fn did_finish_load() -> bool {
    DID_FINISH_LOAD.load(Ordering::SeqCst)
}

/// Opens the main window again after it was closed with the app still running (macOS: the Dock
/// icon, the Window menu's item, Preferences, a link or a file opened).
pub fn reopen_main() {
    let Some((app, host)) = APP.get() else { return };
    if !OPENING.swap(true, Ordering::SeqCst) {
        // The menu is made anew with the window: its item for this is hidden again.
        #[cfg(target_os = "macos")]
        crate::menu::offer_window_again(app, false);
        let (app, host) = (app.clone(), host.clone());
        tauri::async_runtime::spawn(async move { create_window(&app, &host).await });
    }
}

/// A link or a file arrived while the window is there: the window is restored if minimized, and
/// focused.
pub fn restore_and_focus(app: &AppHandle) {
    let on_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = main_window(&on_main) else { return };
        #[cfg(windows)]
        if let Ok(hwnd) = window.hwnd() {
            crate::webview_windows::restore_and_focus(hwnd);
        }
        #[cfg(not(windows))]
        {
            if window.is_minimized().unwrap_or(false) {
                let _ = window.unminimize();
            }
            // A window that is hidden is not focused.
            if window.is_visible().unwrap_or(false) {
                let _ = window.set_focus();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_did_not_open_says_why() {
        let webview2 = anyhow::anyhow!("0x80070002").context("WebView2 is not installed or did not start");
        let text = window_failure_text(&webview2);
        assert!(text.starts_with("Brawl Online needs the Microsoft Edge WebView2 Runtime. Install it from https://go.microsoft.com/fwlink/p/?LinkId=2124703"));
        assert!(text.ends_with("WebView2 is not installed or did not start: 0x80070002"));
        assert_eq!(window_failure_text(&anyhow::anyhow!("the window: no monitor")), "the window: no monitor");
    }

    #[test]
    fn a_window_not_yet_configured_has_no_frame() {
        // Windows 11 at 100 %: a 16 x 39 frame.
        assert_eq!(outer_pixels((1280.0, 750.0), (1264.0, 711.0)), (1280.0, 750.0));
        // tao on Linux before the first configure event: the outer size is the position, 0 x 0.
        assert_eq!(outer_pixels((0.0, 0.0), (2528.0, 1422.0)), (2528.0, 1422.0));
        // A position past the page's width but not its height is no size either.
        assert_eq!(outer_pixels((1920.0, 0.0), (1264.0, 711.0)), (1264.0, 711.0));
        // No frame (macOS's overlay title bar).
        assert_eq!(outer_pixels((1264.0, 711.0), (1264.0, 711.0)), (1264.0, 711.0));
    }

    #[test]
    fn the_user_agent_names_the_app_and_chrome_132() {
        // The page's navigator.userAgent in a run from the checkout (recorded reference).
        if cfg!(windows) {
            assert_eq!(
                user_agent("Brawl Online-dev", "0.1.0"),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) BrawlOnline-dev/0.1.0 Chrome/132.0.6834.210 Safari/537.36"
            );
        }
    }
}
