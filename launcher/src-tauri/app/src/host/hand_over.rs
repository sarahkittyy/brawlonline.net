//! `ppo-brawlback`'s hand-over window (transition_window.ts): the windows and screens the crate's
//! `HandOverWindows` asks for.
//!
//! The original's `new BrowserWindow({...})`: hidden at first, no frame, not resizable, movable,
//! minimizable, maximizable or fullscreenable, never focusable, not in the taskbar, always on top
//! ("screen-saver", which on Windows is the topmost band like any other level), no menu bar,
//! background `#171a2e`, a page without JavaScript, titled with the app's name (Electron's default
//! title; the page has no `<title>`), shown with `showInactive()` once its page is ready to show.
//! Its place and size are DIPs: on Windows, a screen's DIP rectangle keeps the screen's own
//! origin, and its lengths are its pixel span scaled down and enclosed (Chromium's ScreenWin; seen
//! with Electron's `screen.getAllDisplays()` on a 150 % screen), and the window is put there in
//! pixels by hand.
//!
//! `loadURL`: resolves when the page has loaded; a window destroyed while loading rejects with
//! Electron's "Error: ERR_FAILED (-2) loading '<url>'" (seen with Electron 34). On Windows the end
//! of the load is WebView2's own `NavigationCompleted` for that navigation: wry's page-load event
//! never comes for this page, because WebView2 gives an empty `Source` for a data: URL this long
//! (seen: a 5 KB one) and wry drops an event whose address does not parse.

use crate::host::Host;
use ppo_brawlback::transition_window::{HandOverWindow, HandOverWindows, WindowPlace, WorkArea};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

/// transition_window.ts `backgroundColor`.
const BACKGROUND: (u8, u8, u8) = (0x17, 0x1a, 0x2e);

static NEXT: AtomicU32 = AtomicU32::new(1);

/// The app's side of `HandOverWindows`.
pub struct AppHandOverWindows {
    app: AppHandle,
    host: Weak<Host>,
}

impl AppHandOverWindows {
    pub fn new(app: AppHandle, host: &Arc<Host>) -> Self {
        Self { app, host: Arc::downgrade(host) }
    }
}

/// The load `loadURL` waits on, and (Windows) the WebView2 navigation that is it.
#[derive(Default)]
struct LoadState {
    pending: Option<(String, tokio::sync::oneshot::Sender<Result<(), String>>)>,
    navigation: Option<u64>,
    shown: bool,
}

type PendingLoad = LoadState;

/// One hand-over window.
pub struct AppHandOverWindow {
    window: WebviewWindow,
    destroyed: Arc<AtomicBool>,
    pending: Arc<Mutex<PendingLoad>>,
}

/// Electron's text for a load that ended because the window went away.
fn load_failed(url: &str) -> String {
    format!("Error: ERR_FAILED (-2) loading '{url}'")
}

fn fail_pending(pending: &Mutex<PendingLoad>) {
    if let Some((url, tx)) = pending.lock().unwrap().pending.take() {
        let _ = tx.send(Err(load_failed(&url)));
    }
}

/// The page finished loading (`ok`) or failed: the waiting `loadURL` is answered, and the first
/// load shows the window (`once("ready-to-show", () => window.showInactive())`).
fn load_ended(window: &WebviewWindow, state: &Mutex<PendingLoad>, ok: bool) {
    let mut state = state.lock().unwrap();
    state.navigation = None;
    if let Some((url, tx)) = state.pending.take() {
        let _ = tx.send(if ok { Ok(()) } else { Err(load_failed(&url)) });
    }
    if ok && !state.shown {
        state.shown = true;
        platform::show_inactive(window);
    }
}

impl HandOverWindow for AppHandOverWindow {
    fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }

    fn load_url(&self, url: String) -> futures::future::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if self.is_destroyed() {
                return Err(load_failed(&url));
            }
            let parsed: tauri::Url = url.parse().map_err(|err| format!("Error: {err}"))?;
            let (tx, rx) = tokio::sync::oneshot::channel();
            // A load still on its way is replaced, as Chromium's next navigation cancels it
            // (`ERR_ABORTED (-3)`: the original only logs it).
            {
                let mut state = self.pending.lock().unwrap();
                state.navigation = None;
                if let Some((old, previous)) = state.pending.replace((url.clone(), tx)) {
                    let _ = previous.send(Err(format!("Error: ERR_ABORTED (-3) loading '{old}'")));
                }
            }
            if let Err(err) = self.window.navigate(parsed) {
                self.pending.lock().unwrap().pending.take();
                return Err(format!("Error: {err}"));
            }
            rx.await.unwrap_or_else(|_| Err(load_failed(&url)))
        })
    }

    fn destroy(&self) {
        if self.destroyed.swap(true, Ordering::SeqCst) {
            return;
        }
        fail_pending(&self.pending);
        let _ = self.window.destroy();
    }
}

impl HandOverWindows for AppHandOverWindows {
    fn work_area_near(&self, point: Option<(f64, f64)>) -> Result<WorkArea, String> {
        platform::work_area_near(&self.app, point)
    }

    fn open(&self, place: WindowPlace) -> Result<Arc<dyn HandOverWindow>, String> {
        let host = self.host.upgrade().ok_or("the launcher is quitting")?;
        let (tx, rx) = std::sync::mpsc::channel();
        let app = self.app.clone();
        let build = move || {
            let _ = tx.send(build(&app, &host, place));
        };
        if is_main_thread() {
            build();
        } else {
            self.app.run_on_main_thread(build).map_err(|err| err.to_string())?;
        }
        let window = rx.recv().map_err(|_| "the window was not made".to_string())??;
        Ok(Arc::new(window))
    }
}

static MAIN_THREAD: std::sync::OnceLock<std::thread::ThreadId> = std::sync::OnceLock::new();

/// Called once on the app's main thread (Tauri's `setup`).
pub fn note_main_thread() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
}

fn is_main_thread() -> bool {
    MAIN_THREAD.get() == Some(&std::thread::current().id())
}

/// `new BrowserWindow({...})`, on the main thread.
fn build(app: &AppHandle, host: &Arc<Host>, place: WindowPlace) -> Result<AppHandOverWindow, String> {
    let label = format!("hand-over-{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let destroyed = Arc::new(AtomicBool::new(false));
    let pending: Arc<Mutex<PendingLoad>> = Arc::default();
    let start = WebviewUrl::External(tauri::Url::parse("about:blank").map_err(|err| err.to_string())?);
    let mut builder = WebviewWindowBuilder::new(app, &label, start)
        .title(host.env.app_name())
        .inner_size(f64::from(place.width), f64::from(place.height))
        .visible(false)
        .decorations(false)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .focusable(false)
        .focused(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .background_color(tauri::window::Color(BACKGROUND.0, BACKGROUND.1, BACKGROUND.2, 255))
        .disable_javascript()
        .data_directory(host.env.user_data_dir.join("webview"))
        // A file dropped on it is Chromium's to handle, as in Electron (no WS_EX_ACCEPTFILES).
        .disable_drag_drop_handler();
    #[cfg(windows)]
    {
        builder = builder.with_environment(crate::webview_windows::launcher_environment(host).map_err(|err| format!("{err:#}"))?);
    }
    // macOS: the profile's own data store, as the main window's (mac/webview.rs).
    #[cfg(target_os = "macos")]
    {
        builder = builder.profile_identifier(crate::mac::webview::store_identifier(&host.env.user_data_dir)).devtools(false);
    }
    #[cfg(not(windows))]
    {
        let for_load = pending.clone();
        builder = builder.position(place.x as f64, place.y as f64).on_page_load(move |window, payload| {
            if payload.event() == tauri::webview::PageLoadEvent::Finished && payload.url().as_str() != "about:blank" {
                load_ended(&window, &for_load, true);
            }
        });
    }
    let window = builder.build().map_err(|err| err.to_string())?;
    #[cfg(windows)]
    {
        let _ = crate::webview_windows::attach_plain(&window, host.clone());
        platform::follow_loads(&window, pending.clone());
    }
    #[cfg(target_os = "linux")]
    let _ = crate::linux::webview::attach(&window, host.clone(), crate::linux::webview::Kind::HandOver);
    #[cfg(target_os = "macos")]
    let _ = crate::mac::webview::attach(&window, host.clone(), crate::mac::webview::Kind::HandOver);
    platform::place(&window, place);
    let (for_event, for_pending) = (destroyed.clone(), pending.clone());
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            for_event.store(true, Ordering::SeqCst);
            fail_pending(&for_pending);
        }
    });
    Ok(AppHandOverWindow { window, destroyed, pending })
}

/// A screen's DIP rectangle from its pixel rectangles, as Chromium's ScreenWin gives it: the
/// screen's origin kept, every length its scaled, enclosed pixel span. `monitor` and `work` are
/// (left, top, right, bottom) in pixels.
pub fn dip_work_area(monitor: (i32, i32, i32, i32), work: (i32, i32, i32, i32), scale: f64) -> WorkArea {
    let (mx, my) = (f64::from(monitor.0), f64::from(monitor.1));
    WorkArea {
        x: mx + (f64::from(work.0) - mx) / scale,
        y: my + (f64::from(work.1) - my) / scale,
        width: crate::host::system::dip_length(work.0, work.2 - work.0, scale),
        height: crate::host::system::dip_length(work.1, work.3 - work.1, scale),
    }
}

/// A DIP point on a screen whose pixel origin is `origin`, in pixels.
pub fn dip_to_pixels(origin: (i32, i32), scale: f64, x: f64, y: f64) -> (i32, i32) {
    let (ox, oy) = (f64::from(origin.0), f64::from(origin.1));
    ((ox + (x - ox) * scale).round() as i32, (oy + (y - oy) * scale).round() as i32)
}

#[cfg(windows)]
mod platform {
    use super::{dip_to_pixels, dip_work_area, load_ended, PendingLoad};
    use ppo_brawlback::transition_window::{WindowPlace, WorkArea};
    use std::sync::{Arc, Mutex};
    use tauri::{AppHandle, WebviewWindow};
    use webview2_com::{NavigationCompletedEventHandler, NavigationStartingEventHandler};
    use windows::core::{BOOL, PWSTR};
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SW_SHOWNOACTIVATE, WS_EX_ACCEPTFILES, WS_EX_APPWINDOW, WS_SYSMENU,
    };

    fn rect(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    /// The screen nearest a pixel point: its rectangle, work area and scale.
    fn screen_at(x: i32, y: i32) -> Result<((i32, i32, i32, i32), (i32, i32, i32, i32), f64), String> {
        // SAFETY: plain queries.
        unsafe {
            let monitor: HMONITOR = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return Err("the screen could not be read".to_string());
            }
            let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            Ok((rect(info.rcMonitor), rect(info.rcWork), f64::from(dpi_x) / 96.0))
        }
    }

    /// `screen.getDisplayNearestPoint(point ?? screen.getCursorScreenPoint()).workArea`. A DIP
    /// point is taken as pixels to find its screen: the same screen wherever it is not one at
    /// another scale beside a scaled one (DIP and pixel origins are the same).
    pub fn work_area_near(_app: &AppHandle, point: Option<(f64, f64)>) -> Result<WorkArea, String> {
        let (x, y) = match point {
            Some((x, y)) => (x.round() as i32, y.round() as i32),
            None => {
                let mut cursor = POINT::default();
                // SAFETY: one out value.
                unsafe { GetCursorPos(&mut cursor) }.map_err(|err| err.to_string())?;
                (cursor.x, cursor.y)
            }
        };
        let (monitor, work, scale) = screen_at(x, y)?;
        Ok(dip_work_area(monitor, work, scale))
    }

    /// The window at its DIP place, in pixels of the screen it is on, above every window that is
    /// not topmost, without activating.
    pub fn place(window: &WebviewWindow, place: WindowPlace) {
        let Ok(hwnd) = window.hwnd() else { return };
        let Ok((monitor, _, scale)) = screen_at(place.x as i32, place.y as i32) else { return };
        let (x, y) = dip_to_pixels((monitor.0, monitor.1), scale, place.x as f64, place.y as f64);
        let (width, height) = ((f64::from(place.width) * scale).round() as i32, (f64::from(place.height) * scale).round() as i32);
        // SAFETY: a window of this process.
        unsafe {
            // Electron's window styles (seen: 0x14C00000, ex 0x08000108): tao adds a system menu,
            // WS_EX_APPWINDOW (it keeps the window off the taskbar through ITaskbarList) and
            // WS_EX_ACCEPTFILES.
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) & !(WS_SYSMENU.0 as isize);
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & !((WS_EX_APPWINDOW.0 | WS_EX_ACCEPTFILES.0) as isize);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style);
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, width, height, SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    }

    /// `window.showInactive()`.
    pub fn show_inactive(window: &WebviewWindow) {
        let Ok(hwnd) = window.hwnd() else { return };
        // SAFETY: a window of this process.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }

    /// The navigation a `loadURL` started (the first to start after it, not the window's own
    /// about:blank) and its end, from WebView2's events.
    pub fn follow_loads(window: &WebviewWindow, state: Arc<Mutex<PendingLoad>>) {
        let for_webview = window.clone();
        let _ = window.with_webview(move |webview| {
            // SAFETY: COM calls on the web view's own thread, as wry makes them.
            unsafe {
                let Ok(core) = webview.controller().CoreWebView2() else { return };
                let (starting, completed) = (state.clone(), state);
                let mut token = Default::default();
                let _ = core.add_NavigationStarting(
                    &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let mut uri = PWSTR::null();
                        args.Uri(&mut uri)?;
                        let uri = take_pwstr(uri);
                        let mut id = 0u64;
                        args.NavigationId(&mut id)?;
                        let mut state = starting.lock().unwrap();
                        if uri != "about:blank" && state.pending.is_some() && state.navigation.is_none() {
                            state.navigation = Some(id);
                        }
                        Ok(())
                    })),
                    &mut token,
                );
                let window = for_webview;
                let _ = core.add_NavigationCompleted(
                    &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let mut id = 0u64;
                        args.NavigationId(&mut id)?;
                        if completed.lock().unwrap().navigation != Some(id) {
                            return Ok(());
                        }
                        let mut ok = BOOL::default();
                        args.IsSuccess(&mut ok)?;
                        load_ended(&window, &completed, ok.as_bool());
                        Ok(())
                    })),
                    &mut token,
                );
            }
        });
    }

    fn take_pwstr(text: PWSTR) -> String {
        if text.is_null() {
            return String::new();
        }
        // SAFETY: a string WebView2 allocated with CoTaskMemAlloc, freed here once.
        unsafe {
            let value = text.to_string().unwrap_or_default();
            windows::Win32::System::Com::CoTaskMemFree(Some(text.0 as *const _));
            value
        }
    }
}

#[cfg(not(windows))]
mod platform {
    // Not built. Tauri's own screens and window calls; `show()` may take the keyboard where
    // Electron's `showInactive()` does not.
    use super::dip_work_area;
    use ppo_brawlback::transition_window::{WindowPlace, WorkArea};
    use tauri::{AppHandle, WebviewWindow};

    pub fn work_area_near(app: &AppHandle, point: Option<(f64, f64)>) -> Result<WorkArea, String> {
        let (x, y) = match point {
            Some(point) => point,
            None => {
                let cursor = app.cursor_position().map_err(|err| err.to_string())?;
                (cursor.x, cursor.y)
            }
        };
        let monitor = app
            .monitor_from_point(x, y)
            .ok()
            .flatten()
            .or_else(|| app.primary_monitor().ok().flatten())
            .ok_or("no screen")?;
        let (position, size, work) = (monitor.position(), monitor.size(), monitor.work_area());
        Ok(dip_work_area(
            (position.x, position.y, position.x + size.width as i32, position.y + size.height as i32),
            (work.position.x, work.position.y, work.position.x + work.size.width as i32, work.position.y + work.size.height as i32),
            monitor.scale_factor(),
        ))
    }

    pub fn place(_window: &WebviewWindow, _place: WindowPlace) {
        #[cfg(target_os = "linux")]
        crate::linux::place_hand_over(_window, _place.x as f64, _place.y as f64, _place.width, _place.height);
        #[cfg(target_os = "macos")]
        crate::mac::place_hand_over(_window, _place.x as f64, _place.y as f64, f64::from(_place.width), f64::from(_place.height));
    }

    pub fn show_inactive(window: &WebviewWindow) {
        #[cfg(target_os = "linux")]
        crate::linux::show_inactive(window);
        #[cfg(target_os = "macos")]
        crate::mac::show_inactive(window);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let _ = window.show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Electron's `screen.getAllDisplays()` on this PC: a 150 % screen at pixel (3640, 139) of
    /// 1920 x 1080 pixels, its taskbar 60 pixels high, is { x: 3640, y: 139, width: 1281, height:
    /// 681 } (the pixel span scaled and enclosed, as Chromium's ScreenWin).
    #[test]
    fn a_screen_s_work_area_in_dips_keeps_its_origin_and_scales_its_size() {
        let area = dip_work_area((3640, 139, 3640 + 1920, 139 + 1080), (3640, 139, 3640 + 1920, 139 + 1020), 1.5);
        assert_eq!(area, WorkArea { x: 3640.0, y: 139.0, width: 1281.0, height: 681.0 });
        let primary = dip_work_area((0, 0, 2560, 1440), (0, 0, 2560, 1400), 1.0);
        assert_eq!(primary, WorkArea { x: 0.0, y: 0.0, width: 2560.0, height: 1400.0 });
        let left = dip_work_area((-2560, 0, 0, 1440), (-2560, 0, 0, 1400), 1.0);
        assert_eq!(left, WorkArea { x: -2560.0, y: 0.0, width: 2560.0, height: 1400.0 });
    }

    #[test]
    fn a_dip_point_is_put_in_pixels_from_its_screen_s_origin() {
        assert_eq!(dip_to_pixels((3640, 139), 1.5, 3640.0 + 100.0, 139.0 + 10.0), (3790, 154));
        assert_eq!(dip_to_pixels((0, 0), 1.0, 1110.0, 654.0), (1110, 654));
    }

    #[test]
    fn a_load_that_ends_with_the_window_has_electron_s_text() {
        assert_eq!(load_failed("data:text/html;charset=utf-8,x"), "Error: ERR_FAILED (-2) loading 'data:text/html;charset=utf-8,x'");
    }
}
