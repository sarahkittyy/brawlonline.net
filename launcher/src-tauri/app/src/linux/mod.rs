//! The launcher on Linux: what Electron's Chromium did there that Tauri's GTK window and WebKitGTK
//! web view do not do by themselves (UNIX_BUILD.md, "What is missing for macOS and Linux").
//!
//! - `prepare`: what has to be in place before GTK and WebKit start (the program's name, the
//!   renderer's switches, the portal for file dialogs, a test run's page debugging);
//!   `after_gtk_start`: the windows' class.
//! - webview.rs: the web view's settings and events (webview_windows.rs on Windows).
//! - dialogs.rs, desktop.rs, drag.rs, system.rs: dialogs, notifications and the file manager,
//!   files dragged out, system.txt's values.

pub mod desktop;
pub mod dialogs;
pub mod drag;
pub mod system;
pub mod webview;

use std::sync::mpsc;
use std::time::Duration;

/// The class of the launcher's windows (X11's WM_CLASS, Wayland's app id), which the AppImage's
/// desktop entry names (`StartupWMClass=Brawl Online`, electron-builder.json): what Electron sets.
pub const WINDOW_CLASS: &str = "Brawl Online";
/// The program's name to GLib (WM_CLASS's first half): electron-builder's executable name.
pub const PROGRAM_NAME: &str = "brawl-online-launcher";

/// What has to be set before GTK and WebKit start: first thing in `main`, before any thread.
///
/// The renderer: WebKitGTK draws through DMA-BUF buffers shared with the GPU process since 2.42,
/// which leaves the window blank or crashes it on NVIDIA's own driver (Tauri's and WebKit's bug
/// trackers; Electron's Chromium is not affected): `WEBKIT_DISABLE_DMABUF_RENDERER=1` there. A
/// value the player set is kept. Without a GPU the program may use (no DRM render node it can open:
/// a virtual machine, a container, WSL), Mesa's llvmpipe draws, and WebKit's Skia painting through
/// it takes 40 to 70 ms a frame for the page's shadows (Settings scrolled at 14 to 24 frames a
/// second in WSLg, UNIX_BUILD.md); Skia's CPU painting (`WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`) keeps
/// it near 60, as Electron's software path does. `PPO_WEBKIT_RENDERER` can force a choice for a
/// test: "default" (nothing set), "no-dmabuf", "no-compositing" (WEBKIT_DISABLE_COMPOSITING_MODE=1),
/// "software" (both, and LIBGL_ALWAYS_SOFTWARE=1), "cpu" (Skia's CPU painting).
pub fn prepare(test_mode: bool, remote_debugging_port: Option<u16>) {
    let set_if_unset = |name: &str, value: &str| {
        if std::env::var_os(name).is_none() {
            // SAFETY: called first thing in main, before any other thread exists.
            unsafe { std::env::set_var(name, value) };
        }
    };
    // Electron 34's file dialogs use the desktop's portal (the KDE or GNOME chooser) whenever one
    // runs; GTK's native dialog does only when told to.
    set_if_unset("GTK_USE_PORTAL", "1");
    match std::env::var("PPO_WEBKIT_RENDERER").ok().filter(|_| test_mode).as_deref() {
        Some("default") => {}
        Some("no-dmabuf") => set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        Some("no-compositing") => set_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
        Some("software") => {
            set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            set_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
            set_if_unset("LIBGL_ALWAYS_SOFTWARE", "1");
        }
        Some("cpu") => set_if_unset("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1"),
        _ => {
            if nvidia_driver() {
                set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
            if !usable_render_node() || std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_some_and(|v| v != "0") {
                set_if_unset("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1");
            }
        }
    }
    // A test run's page debugging (Electron's `--remote-debugging-port`): WebKit's inspector server,
    // which Chromium's and Firefox's tools open at http://127.0.0.1:<port>.
    if let Some(port) = remote_debugging_port.filter(|_| test_mode) {
        set_if_unset("WEBKIT_INSPECTOR_HTTP_SERVER", &format!("127.0.0.1:{port}"));
    }
    // Electron 34 draws through X11 in a Wayland session too (XWayland; Chromium's
    // `--ozone-platform-hint` is not "auto" there), where the hand-over window can be placed and
    // kept above: GTK is told the same, Wayland when there is no X server. Not through
    // GDK_BACKEND, which Dolphin and the programs the launcher opens would inherit; a GDK_BACKEND
    // the player set is GTK's to follow.
    // (gtk-rs's own functions for these two insist on GTK being started; GDK's own are for before.)
    if std::env::var_os("GDK_BACKEND").is_none() {
        // SAFETY: a NUL-terminated string GDK copies, before GDK starts, on the main thread.
        unsafe { gtk::gdk::ffi::gdk_set_allowed_backends(c"x11,*".as_ptr()) };
    }
    glib::set_prgname(Some(PROGRAM_NAME));
    glib::set_application_name(WINDOW_CLASS);
}

/// Once GTK has started (Tauri's `setup`, before any window): the windows' class. GDK's start sets
/// the class to the program's name with a capital ("Brawl-online-launcher", seen in WSLg with a
/// class set before it), so the desktop entry's `StartupWMClass` would not match.
pub fn after_gtk_start() {
    // SAFETY: a NUL-terminated string GDK copies, on the main thread (Tauri's setup runs there).
    unsafe { gtk::gdk::ffi::gdk_set_program_class(c"Brawl Online".as_ptr()) };
}

/// A DRM render node (/dev/dri/renderD*) this user may open for reading and writing: a GPU Mesa or
/// NVIDIA's driver can draw with.
pub fn usable_render_node() -> bool {
    let Ok(entries) = std::fs::read_dir("/dev/dri") else { return false };
    entries.flatten().any(|entry| {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("renderD") {
            return false;
        }
        let Ok(path) = std::ffi::CString::new(entry.path().as_os_str().as_encoded_bytes()) else { return false };
        // SAFETY: a NUL-terminated path; access only reads it.
        unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
    })
}

/// NVIDIA's own kernel driver is loaded (not nouveau).
pub fn nvidia_driver() -> bool {
    std::path::Path::new("/proc/driver/nvidia/version").exists() || std::path::Path::new("/sys/module/nvidia_drm").exists()
}

/// Runs `work` on GTK's thread and waits for its answer (at most 10 s). On that thread already, it
/// runs at once.
pub fn on_gtk_thread<R: Send + 'static>(work: impl FnOnce() -> R + Send + 'static) -> Option<R> {
    let context = glib::MainContext::default();
    if context.is_owner() {
        return Some(work());
    }
    let (tx, rx) = mpsc::channel();
    context.invoke(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(Duration::from_secs(10)).ok()
}

/// The hand-over window (host/hand_over.rs) at its place, in DIPs, which are GTK's own units: above
/// the others and never taking the keyboard. (Wayland lets no program place its windows: there the
/// compositor does.)
pub fn place_hand_over(window: &tauri::WebviewWindow, x: f64, y: f64, width: u32, height: u32) {
    use gtk::prelude::*;
    let Ok(gtk_window) = window.gtk_window() else { return };
    gtk_window.set_accept_focus(false);
    gtk_window.set_focus_on_map(false);
    gtk_window.set_keep_above(true);
    gtk_window.set_skip_taskbar_hint(true);
    gtk_window.set_skip_pager_hint(true);
    gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
    gtk_window.resize(width as i32, height as i32);
    gtk_window.move_(x.round() as i32, y.round() as i32);
}

/// Electron's `showInactive()`: shown without taking the keyboard.
pub fn show_inactive(window: &tauri::WebviewWindow) {
    use gtk::prelude::*;
    if let Ok(gtk_window) = window.gtk_window() {
        gtk_window.set_focus_on_map(false);
        gtk_window.show();
    } else {
        let _ = window.show();
    }
}

/// The folder of the AppImage's copy of WebKitGTK when the program runs with it (the wrapper's
/// PPO_WEBKIT_BUNDLE, packaging/linux/package.mjs: the system has no WebKitGTK 4.1).
pub fn webkit_bundle() -> Option<std::path::PathBuf> {
    std::env::var_os("PPO_WEBKIT_BUNDLE").filter(|dir| !dir.is_empty()).map(std::path::PathBuf::from)
}

/// What the wrapper sets for the copy of WebKitGTK, which a program of the system must not get.
const BUNDLE_ONLY_VARIABLES: [&str; 7] = [
    "GIO_MODULE_DIR",
    "GDK_PIXBUF_MODULE_FILE",
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "GST_PLUGIN_SCANNER_1_0",
    "GST_REGISTRY_1_0",
    "PPO_WEBKIT_BUNDLE",
    "PPO_START_DIR",
];

/// A list of folders (`a:b:c`) without those inside `bundle`; None when nothing is left.
fn without_bundle(list: &str, bundle: &std::path::Path) -> Option<String> {
    let kept: Vec<&str> = list.split(':').filter(|entry| !entry.is_empty() && !std::path::Path::new(entry).starts_with(bundle)).collect();
    (!kept.is_empty()).then(|| kept.join(":"))
}

/// A program of the system the launcher starts (xdg-open, xdg-email, the trash programs). With the
/// AppImage's copy of WebKitGTK in use, it gets the environment it would have had without it (the
/// copy's libraries, GIO modules and GStreamer plugins are not its own) and starts in the folder the
/// launcher was started from (the launcher's own is inside the AppImage, for WebKit's helpers), else
/// the home folder. Otherwise it is `Command::new(program)`.
pub fn host_command(program: &str) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    let Some(bundle) = webkit_bundle() else { return command };
    for name in BUNDLE_ONLY_VARIABLES {
        command.env_remove(name);
    }
    for name in ["LD_LIBRARY_PATH", "GSETTINGS_SCHEMA_DIR"] {
        if let Ok(list) = std::env::var(name) {
            match without_bundle(&list, &bundle) {
                Some(kept) => command.env(name, kept),
                None => command.env_remove(name),
            };
        }
    }
    let start = std::env::var_os("PPO_START_DIR").map(std::path::PathBuf::from).filter(|dir| dir.is_dir() && !dir.starts_with(&bundle));
    if let Some(dir) = start.or_else(|| std::env::var_os("HOME").map(std::path::PathBuf::from)) {
        command.current_dir(dir);
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_s_folders_are_left_out_of_a_list() {
        let bundle = std::path::Path::new("/tmp/.mount_Brawl1/usr/lib/x86_64-linux-gnu");
        assert_eq!(
            without_bundle("/tmp/.mount_Brawl1/usr/lib/x86_64-linux-gnu:/tmp/.mount_Brawl1/usr/lib/x86_64-linux-gnu/gdk-pixbuf-2.0/2.10.0/loaders:/tmp/.mount_Brawl1/usr/lib:/opt/x", bundle).as_deref(),
            Some("/tmp/.mount_Brawl1/usr/lib:/opt/x")
        );
        assert_eq!(without_bundle("/tmp/.mount_Brawl1/usr/lib/x86_64-linux-gnu", bundle), None);
        assert_eq!(without_bundle("", bundle), None);
    }
}
