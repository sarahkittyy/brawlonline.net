//! The launcher on macOS: what the launcher needs there that Tauri's window and the system's
//! WKWebView do not do by themselves (the build and its open gaps: packaging/mac/README.md; linux/
//! is the Linux side, webview_windows.rs the Windows one).
//!
//! - webview.rs: the web view's settings and events (its data store per profile, no context menu,
//!   the paths of files dropped on the page, a test run's look into the page).
//! - dialogs.rs, notify.rs, drag.rs, system.rs: message boxes, notifications, files dragged out,
//!   system.txt's values.
//! - `place_hand_over`, `show_inactive`: the hand-over window (host/hand_over.rs).
//! - window_drag.rs: the window moved by dragging the page's empty space (it has no title bar).
//! - zoom_keys.rs: the Interface Size keys (Cmd or Ctrl with + - 0).

pub mod dialogs;
pub mod drag;
pub mod notify;
pub mod system;
pub mod webview;
pub mod window_drag;
pub mod zoom_keys;

use objc2::MainThreadMarker;
use objc2_app_kit::NSWindow;
use tauri::WebviewWindow;

/// Runs `work` on the main thread (AppKit's) and waits for its answer: at once when this is the
/// main thread, else through Tauri's event loop. None when there is no app or the loop has ended.
pub fn on_main<T: Send + 'static>(work: impl FnOnce(MainThreadMarker) -> T + Send + 'static) -> Option<T> {
    if let Some(mtm) = MainThreadMarker::new() {
        return Some(work(mtm));
    }
    let (app, _) = crate::window::app()?;
    let (tx, rx) = std::sync::mpsc::channel();
    app.run_on_main_thread(move || {
        let mtm = MainThreadMarker::new().expect("Tauri's main thread");
        let _ = tx.send(work(mtm));
    })
    .ok()?;
    rx.recv_timeout(std::time::Duration::from_secs(10)).ok()
}

/// The window's NSWindow. On the main thread.
pub fn ns_window(window: &WebviewWindow, _mtm: MainThreadMarker) -> Option<&'static NSWindow> {
    let pointer = window.ns_window().ok()?;
    // SAFETY: Tauri's pointer to the window's NSWindow, which lives as long as the window; used on
    // the main thread only and not kept past the call that asked for it.
    unsafe { (pointer as *const NSWindow).as_ref() }
}

/// The hand-over window's place and size, in DIPs (points from the top left of the main screen,
/// as host/hand_over.rs gives them).
pub fn place_hand_over(window: &WebviewWindow, x: f64, y: f64, width: f64, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(width, height));
    let _ = window.set_position(tauri::LogicalPosition::new(x, y));
}

/// Shown without taking the keyboard: `[window orderFrontRegardless]`, in front of the others without making the launcher the active app or the window
/// the key one, so the game keeps the keyboard.
pub fn show_inactive(window: &WebviewWindow) {
    let window = window.clone();
    let shown = on_main(move |mtm| {
        let Some(ns_window) = ns_window(&window, mtm) else { return false };
        ns_window.orderFrontRegardless();
        true
    });
    if shown != Some(true) {
        log::warn!("The hand-over window could not be shown without focus");
    }
}
