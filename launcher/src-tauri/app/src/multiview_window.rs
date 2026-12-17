//! Multiview's window (docs/design/multiview.md; ppo_spectate::multiview): a window of its own with a 2x2
//! grid of cells, over which each cell's game puts its own window. Its page is a small one of this
//! file's making (no bridge, no endpoints): what it shows is sent to it as a script (`show(view)`), and
//! the cells it draws are where [`layout`] says the games go.
//!
//! The window tells Multiview where its cells are on screen as it opens, moves and is resized, and that
//! it closed (every cell then stops). When it gets the keyboard the games go back above it; while a
//! Spectate row is dragged it is above them (on top of every window), so the drop shows on its cells.

use crate::host::Host;
use ppo_spectate::multiview::{Layout, Multiview, MultiviewWindow, Rect, CELLS};
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

/// The window's label.
pub const LABEL: &str = "multiview";

/// Between the window's edge and the cells, and between two cells, in the page's pixels.
const GAP: f64 = 6.0;

/// The page's background, until it draws.
const BACKGROUND: (u8, u8, u8) = (0x0e, 0x0b, 0x14);

static MULTIVIEW: OnceLock<Multiview> = OnceLock::new();

/// The last view sent, sent again to a page that loaded after it.
static VIEW: Mutex<Option<Value>> = Mutex::new(None);

/// Counts the windows made: a page's heartbeat stops when its window is not the newest.
static MADE: AtomicU64 = AtomicU64::new(0);

/// Multiview, once the modules have it.
pub fn set_multiview(multiview: Multiview) {
    let _ = MULTIVIEW.set(multiview);
}

/// Closes the window, if it is open (its cells stop).
pub fn close() {
    if let Some(window) = window() {
        let _ = window.destroy();
    }
}

/// The app's side of Multiview's window.
pub struct AppMultiviewWindow;

fn app() -> Option<&'static (AppHandle, Arc<Host>)> {
    crate::window::app()
}

fn window() -> Option<WebviewWindow> {
    app().and_then(|(app, _)| app.get_webview_window(LABEL))
}

impl MultiviewWindow for AppMultiviewWindow {
    fn open(&self) {
        let Some((app, host)) = app() else { return };
        if let Some(window) = window() {
            if window.is_minimized().unwrap_or(false) {
                let _ = window.unminimize();
            }
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        let (on_main, host) = (app.clone(), host.clone());
        let _ = app.run_on_main_thread(move || {
            if let Err(err) = build(&on_main, &host) {
                log::error!("Multiview: the window was not made: {err:#}");
            }
        });
    }

    fn cell_at_pointer(&self) -> Option<usize> {
        let window = window()?;
        let cursor = window.cursor_position().ok()?;
        let (x, y) = (cursor.x.floor() as i32, cursor.y.floor() as i32);
        let cells = pixel_layout(&window)?.cells;
        cells.iter().position(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
    }

    fn primary_button_down(&self) -> Option<bool> {
        #[cfg(windows)]
        {
            Some(platform::primary_button_down())
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    fn set_above_games(&self, above: bool) {
        if let Some(window) = window() {
            let _ = window.set_always_on_top(above);
        }
    }

    fn show(&self, view: Value) {
        *VIEW.lock().unwrap() = Some(view.clone());
        if let Some(window) = window() {
            let _ = window.eval(format!("window.show&&window.show({view})"));
        }
    }

    fn raise_games(&self, pids: &[u32]) -> bool {
        #[cfg(windows)]
        {
            platform::raise(pids);
            true
        }
        #[cfg(not(windows))]
        {
            let _ = pids;
            false
        }
    }

    fn game_window_shown(&self, pid: u32) -> Option<bool> {
        #[cfg(windows)]
        {
            Some(platform::has_window(pid))
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            None
        }
    }

    fn game_volume(&self, pid: u32) -> Option<f32> {
        #[cfg(windows)]
        {
            audio::volume(pid)
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            None
        }
    }

    fn set_game_volume(&self, pid: u32, volume: f32) -> bool {
        #[cfg(windows)]
        {
            audio::set_volume(pid, volume)
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, volume);
            false
        }
    }
}

/// The cells and the whole grid in the screen's pixels, from the window's page as it is now. None while
/// it is minimized (nothing to place the games on).
fn pixel_layout(window: &WebviewWindow) -> Option<Layout> {
    if window.is_minimized().unwrap_or(false) {
        return None;
    }
    let position = window.inner_position().ok()?;
    let size = window.inner_size().ok()?;
    let scale = window.scale_factor().ok()?;
    Some(layout(position.x, position.y, size.width as i32, size.height as i32, scale))
}

/// The grid of a page at (`x`, `y`) of `width` x `height` pixels: four equal cells, GAP page pixels
/// around and between them (as the page draws them).
pub fn layout(x: i32, y: i32, width: i32, height: i32, scale: f64) -> Layout {
    let gap = (GAP * scale).round() as i32;
    let cell_w = ((width - 3 * gap) / 2).max(1);
    let cell_h = ((height - 3 * gap) / 2).max(1);
    let mut cells = [Rect::default(); CELLS];
    for (i, cell) in cells.iter_mut().enumerate() {
        let (col, row) = ((i % 2) as i32, (i / 2) as i32);
        *cell = Rect { x: x + gap + col * (cell_w + gap), y: y + gap + row * (cell_h + gap), width: cell_w, height: cell_h };
    }
    let grid = Rect { x: x + gap, y: y + gap, width: (width - 2 * gap).max(1), height: (height - 2 * gap).max(1) };
    Layout { cells, grid }
}

/// The layout in the units the games place their windows in: pixels, except on macOS (points).
fn engine_layout(window: &WebviewWindow) -> Option<Layout> {
    let layout = pixel_layout(window)?;
    if !cfg!(target_os = "macos") {
        return Some(layout);
    }
    let scale = window.scale_factor().ok()?;
    let points = |r: Rect| Rect {
        x: (f64::from(r.x) / scale).round() as i32,
        y: (f64::from(r.y) / scale).round() as i32,
        width: (f64::from(r.width) / scale).round() as i32,
        height: (f64::from(r.height) / scale).round() as i32,
    };
    Some(Layout { cells: layout.cells.map(points), grid: points(layout.grid) })
}

/// Tells Multiview where the cells are now (none: the window closed).
fn tell(layout: Option<Layout>) {
    if let Some(multiview) = MULTIVIEW.get() {
        multiview.set_cells(layout);
    }
}

/// On the main thread.
fn build(app: &AppHandle, host: &Arc<Host>) -> anyhow::Result<()> {
    let made = MADE.fetch_add(1, Ordering::SeqCst) + 1;
    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External("about:blank".parse()?))
        .title("Multiview")
        .inner_size(1280.0, 720.0)
        .min_inner_size(480.0, 270.0)
        .background_color(tauri::window::Color(BACKGROUND.0, BACKGROUND.1, BACKGROUND.2, 255))
        .data_directory(host.env.user_data_dir.join("webview"))
        // Nothing is dropped on it as a file: a Spectate row's drag is the main window's pointer.
        .disable_drag_drop_handler();
    #[cfg(windows)]
    {
        builder = builder.with_environment(crate::webview_windows::launcher_environment(host)?);
    }
    #[cfg(target_os = "macos")]
    {
        builder = builder.profile_identifier(crate::mac::webview::store_identifier(&host.env.user_data_dir)).devtools(false);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    if let Some(icon) = crate::window::window_icon(host) {
        builder = builder.icon(icon)?;
    }
    let window = builder.build()?;
    #[cfg(windows)]
    {
        crate::webview_windows::attach_plain(&window, host.clone())?;
        crate::webview_windows::set_window_icon(&window, host);
        platform::follow_raises(&window);
    }
    #[cfg(target_os = "linux")]
    crate::linux::webview::attach(&window, host.clone(), crate::linux::webview::Kind::HandOver)?;
    #[cfg(target_os = "macos")]
    crate::mac::webview::attach(&window, host.clone(), crate::mac::webview::Kind::HandOver)?;
    window.navigate(page_url().parse()?)?;
    let for_events = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_) | WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            // (Minimized: the games stay where they were.)
            if let Some(layout) = engine_layout(&for_events) {
                tell(Some(layout));
            }
        }
        WindowEvent::Focused(true) => {
            if let Some(multiview) = MULTIVIEW.get() {
                multiview.raise_games();
            }
        }
        WindowEvent::Destroyed => {
            *VIEW.lock().unwrap() = None;
            tell(None);
        }
        _ => {}
    });
    tell(engine_layout(&window));
    // The view again every second: a page that loaded after the last one shows it too.
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if MADE.load(Ordering::SeqCst) != made {
                return;
            }
            let Some(window) = self::window() else { return };
            if let Some(view) = VIEW.lock().unwrap().clone() {
                let _ = window.eval(format!("window.show&&window.show({view})"));
            }
        }
    });
    log::info!("Multiview: opened");
    Ok(())
}

/// The page: the grid, each cell empty (a screen with a plus, and why its last game was refused) or its
/// players' names, the one under a dragged row lit.
const PAGE: &str = r##"<!doctype html><html><head><meta charset="utf-8"><title>Multiview</title><style>
html,body{margin:0;height:100%;background:#0e0b14;overflow:hidden;font-family:system-ui,-apple-system,"Segoe UI",sans-serif;user-select:none;cursor:default}
#grid{box-sizing:border-box;height:100%;padding:6px;display:grid;grid-template-columns:1fr 1fr;grid-template-rows:1fr 1fr;gap:6px}
.cell{position:relative;border:2px dashed rgba(255,255,255,.14);border-radius:6px;display:flex;align-items:center;justify-content:center;color:rgba(255,255,255,.75);font-size:18px;font-weight:600;text-align:center;padding:12px;box-sizing:border-box;transition:background .08s,border-color .08s}
.cell.filled{border-style:solid;background:#000}
.cell.hover{border:3px solid #b28cff;background:rgba(178,140,255,.18)}
.cell svg{width:64px;height:64px;opacity:.28}
.cell .why{position:absolute;left:12px;right:12px;bottom:12px;font-size:13px;font-weight:500;color:#ff9a9a}
.cell.hover svg{opacity:.8}
</style></head><body><div id="grid"></div><script>
var icon='<svg viewBox="0 0 24 24" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round"><rect x="2.5" y="4" width="19" height="13" rx="2"/><path d="M8 21h8M12 7.5v6M9 10.5h6"/></svg>';
window.show=function(v){var g=document.getElementById('grid');var cells=(v&&v.cells)||[{},{},{},{}];var html='';
for(var i=0;i<4;i++){var c=cells[i]||{};var cls='cell'+(c.filled?' filled':'')+(v&&v.hover===i?' hover':'');
var esc=function(t){return (t||'').replace(/[&<>"]/g,function(ch){return '&#'+ch.charCodeAt(0)+';'})};
var inner=c.filled?esc(c.names):icon+(c.message?'<div class="why">'+esc(c.message)+'</div>':'');
html+='<div class="'+cls+'">'+inner+'</div>';}
g.innerHTML=html;};
window.show(null);
</script></body></html>"##;

/// The page as a data: address.
fn page_url() -> String {
    let mut url = String::from("data:text/html;charset=utf-8,");
    for byte in PAGE.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

#[cfg(windows)]
mod platform {
    use tauri::WebviewWindow;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetWindowPos, GW_OWNER, HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE,
        SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WINDOWPOS, WM_NCDESTROY, WM_WINDOWPOSCHANGED,
    };

    const RAISES_SUBCLASS: usize = 0x6d76;

    /// Each time Windows puts Multiview's window up the z-order, the games go back above it. A click on its
    /// title bar (to move it) or its edge (to size it) brings it to the front even when it already has the
    /// keyboard, which no focus event tells: the games were left under it.
    pub fn follow_raises(window: &WebviewWindow) {
        let Ok(hwnd) = window.hwnd() else { return };
        // SAFETY: the window is this thread's; the subclass takes no data and goes at WM_NCDESTROY.
        unsafe {
            if !SetWindowSubclass(HWND(hwnd.0 as *mut std::ffi::c_void), Some(raises_proc), RAISES_SUBCLASS, 0).as_bool() {
                log::warn!("Multiview: its window's raises can't be followed");
            }
        }
    }

    unsafe extern "system" fn raises_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize) -> LRESULT {
        match message {
            WM_WINDOWPOSCHANGED => {
                let result = DefSubclassProc(hwnd, message, wparam, lparam);
                // SAFETY: WM_WINDOWPOSCHANGED's lparam is the WINDOWPOS of the change.
                let place = &*(lparam.0 as *const WINDOWPOS);
                if !place.flags.contains(SWP_NOZORDER) && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                    // (While a Spectate row is dragged, Multiview is on top on purpose and this does nothing.)
                    if let Some(multiview) = super::MULTIVIEW.get() {
                        multiview.raise_games();
                    }
                }
                return result;
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(raises_proc), RAISES_SUBCLASS);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wparam, lparam)
    }

    /// Whether the mouse's primary button is held now, whatever window has the mouse (the left one, or the
    /// right one with the buttons swapped: GetAsyncKeyState reads the physical buttons).
    pub fn primary_button_down() -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
        // SAFETY: plain reads of the input state.
        unsafe {
            let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
            GetAsyncKeyState(i32::from(key.0)) < 0
        }
    }

    struct Found {
        pid: u32,
        windows: Vec<HWND>,
    }

    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `Found` that `windows_of` lends for the walk.
        let found = unsafe { &mut *(data.0 as *mut Found) };
        let mut pid = 0u32;
        // SAFETY: plain queries of a window the walk gave.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == found.pid && IsWindowVisible(hwnd).as_bool() && GetWindow(hwnd, GW_OWNER).is_err() {
                found.windows.push(hwnd);
            }
        }
        BOOL(1)
    }

    /// The visible windows of `pid` that no other window owns.
    fn windows_of(pid: u32) -> Vec<HWND> {
        let mut found = Found { pid, windows: Vec::new() };
        // SAFETY: `found` outlives the walk, which is over when EnumWindows returns.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut Found as isize));
        }
        found.windows
    }

    /// Whether `pid` shows a window (its game's, once it booted).
    pub fn has_window(pid: u32) -> bool {
        !windows_of(pid).is_empty()
    }

    /// The games' windows on top, in order (the last on top), none of them given the keyboard. Through the
    /// topmost band and back out (HWND_NOTOPMOST puts it above every other window): HWND_TOP alone leaves a
    /// window of a process in the background under the window in front.
    pub fn raise(pids: &[u32]) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        for &pid in pids {
            for hwnd in windows_of(pid) {
                // SAFETY: a window of another process; SetWindowPos only reorders it.
                unsafe {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                    let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
                }
            }
        }
    }
}

/// Windows' per-app volume (the Volume mixer's): the audio sessions of a process, on every playing device.
#[cfg(windows)]
mod audio {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{
        eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};

    /// COM for this thread while it lasts (a thread that has it already keeps its own).
    struct Com(bool);

    impl Com {
        fn new() -> Self {
            // SAFETY: paired with CoUninitialize in Drop when it succeeded.
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: this thread's successful CoInitializeEx.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// The volume controls of `pid`'s sessions on the active output devices (the default one's first, as
    /// the enumeration gives them).
    fn sessions(pid: u32) -> windows::core::Result<Vec<ISimpleAudioVolume>> {
        let mut found = Vec::new();
        // SAFETY: COM calls on this thread's apartment (`Com` in the callers); every object is released as
        // it drops.
        unsafe {
            let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for d in 0..list.GetCount()? {
                let Ok(device) = list.Item(d) else { continue };
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let Ok(each) = manager.GetSessionEnumerator() else { continue };
                for i in 0..each.GetCount().unwrap_or(0) {
                    let Ok(session) = each.GetSession(i) else { continue };
                    let Ok(control) = session.cast::<IAudioSessionControl2>() else { continue };
                    if control.GetProcessId().ok() != Some(pid) || control.GetState().ok() == Some(AudioSessionStateExpired) {
                        continue;
                    }
                    if let Ok(volume) = session.cast::<ISimpleAudioVolume>() {
                        found.push(volume);
                    }
                }
            }
        }
        Ok(found)
    }

    /// `pid`'s volume in the mixer, once it has a sound session.
    pub fn volume(pid: u32) -> Option<f32> {
        let _com = Com::new();
        let first = sessions(pid).ok()?.into_iter().next()?;
        // SAFETY: a plain query of the session's volume.
        unsafe { first.GetMasterVolume() }.ok()
    }

    /// Sets `pid`'s volume in the mixer on each of its sessions; false when it has none yet.
    pub fn set_volume(pid: u32, volume: f32) -> bool {
        let _com = Com::new();
        let Ok(found) = sessions(pid) else { return false };
        let mut set = false;
        for session in found {
            // SAFETY: sets the session's volume; no event context (null).
            set |= unsafe { session.SetMasterVolume(volume.clamp(0.0, 1.0), std::ptr::null()) }.is_ok();
        }
        set
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_cells_with_gaps() {
        let l = layout(100, 50, 1280, 720, 1.0);
        assert_eq!(l.cells[0], Rect { x: 106, y: 56, width: 631, height: 351 });
        assert_eq!(l.cells[3], Rect { x: 106 + 631 + 6, y: 56 + 351 + 6, width: 631, height: 351 });
        assert_eq!(l.grid, Rect { x: 106, y: 56, width: 1268, height: 708 });
        // 150 %: the gaps scale too.
        assert_eq!(layout(0, 0, 1920, 1080, 1.5).cells[1].x, 9 + 946 + 9);
    }
}
