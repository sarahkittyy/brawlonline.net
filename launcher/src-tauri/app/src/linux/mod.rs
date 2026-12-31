//! The launcher on Linux: what the launcher needs there that Tauri's GTK window and the WebKitGTK
//! web view do not do by themselves (the build and its open gaps: packaging/linux/README.md).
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
/// desktop entry names (`StartupWMClass=Brawl Online`, electron-builder.json).
pub const WINDOW_CLASS: &str = "Brawl Online";
/// The program's name to GLib (WM_CLASS's first half): electron-builder's executable name.
pub const PROGRAM_NAME: &str = "brawl-online-launcher";

/// What has to be set before GTK and WebKit start: first thing in `main`, before any thread.
///
/// The renderer: WebKitGTK draws through DMA-BUF buffers shared with the GPU process since 2.42,
/// which leaves the window blank or crashes it on NVIDIA's own driver (Tauri's and WebKit's bug
/// trackers). On 2.42 `WEBKIT_DISABLE_DMABUF_RENDERER=1` fell back to its X11 renderer, still on the
/// GPU; WebKit removed that renderer in 2.44, and since then the variable means no compositing at
/// all: the whole window painted on the CPU at every change, as with Settings > Advanced > Hardware
/// Acceleration off, so on NVIDIA that setting changed nothing (bug report #862, RTX 3060 Ti,
/// WebKitGTK 2.54.5: as laggy on as off; in WSLg the Play page repainted at 26 frames a second with
/// the variable against 55 without, and scrolled at 41 against 60). From 2.52 NVIDIA gets
/// `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` instead: the DMA-BUF renderer kept, with its frames handed
/// over in shared memory rather than in GPU buffers, which is what WebKit's own NVIDIA patch does
/// in 2.54 (Debian's, Gentoo's and openSUSE's packages carry it; Arch's does not). In 2.52 that
/// patch turned the renderer off on NVIDIA before it read the variable, until Ubuntu's
/// 2.52.6-0ubuntu0.24.04.2 (Launchpad bug 2168736, Debian bug 1142771), so 2.52 gets
/// `WEBKIT_FORCE_DMABUF_RENDERER=1` too, which skips the patch's check: the two together rendered on
/// an RTX 3050 Ti (X11, Ubuntu 24.04, 2.52.3, Debian's bug), where the second alone left the window
/// blank. The AppImage's copy is Ubuntu 24.04's 2.52, so before this every NVIDIA player on Ubuntu
/// or Mint, or with the copy, had the window painted on the CPU (bug report #1117, GTX 1660 SUPER
/// and a Xeon X5675: slower than the launcher used to be). Before 2.54.4 NVIDIA gets
/// `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` with them: the page's tiles are painted on the CPU's threads
/// and still put together on the GPU. Painted on the GPU, each tile has a fence the compositor waits
/// for with `eglWaitSync`, and NVIDIA's driver (580.178.04) never closes a file descriptor of a wait
/// when another follows it before the next submission: the page's process ran out of them (1024)
/// within a minute or two of lists and searches, stalled and crashed (bug reports #1187 and #1190,
/// Mint, 2.52.6; "sync FD: -24" in the kernel log is EMFILE). WebKit steps around the leak from
/// 2.54.4 (`GLFenceEGL::serverWait`). Counted in WSL on 2.52.6, the Leaderboard searched and Replays
/// opened: 2254 server waits with GPU painting, none with this. From 2.54 NVIDIA gets
/// `WEBKIT_DISABLE_DMABUF_ATLAS=1` too. Since 2.53.1 WebKit gathers the pictures of a repaint that
/// has four or more of them (8 to 512 px a side) in one texture, an atlas, made from a linear GBM
/// buffer of the display's GPU. With the shared-memory renderer the page is painted on EGL's first
/// surfaceless display, NVIDIA's as a rule (on a laptop whose other GPU draws the desktop too), and
/// WebKit does not check that the buffer could be used as a texture there. The likely cause of
/// character icons, skin pictures and framed buttons drawn as black boxes until pointed at (bug
/// report #1089, Radeon and RTX 3050 laptop, Fedora 45, WebKitGTK 2.54.3; read in WebKit's source,
/// not reproduced here). With the variable the atlas is an ordinary GL texture; the page is still
/// painted on the GPU. With
/// Settings > Advanced > Hardware Acceleration off, NVIDIA gets `WEBKIT_DISABLE_DMABUF_RENDERER=1`
/// at any version: with the shared-memory renderer and the web view's "never" policy the window
/// stayed grey for good while the page's process ran (bug report #920, Bazzite, KDE on Wayland,
/// WebKitGTK 2.54.3, launcher 0.2.64; not reproduced here, there is no NVIDIA card), while the
/// variable with that policy is what every NVIDIA player had up to 0.2.62 (#862's player turned
/// the setting off then on 2.54.5 and the page showed). `hardware_acceleration` is the setting as
/// stored (`stored_hardware_acceleration`): WebKit reads these variables once, so a change takes
/// effect at the next start, as Settings says. A value the player set is kept. Without a GPU the
/// program may use (no DRM render node it can open:
/// a virtual machine, a container, WSL), Mesa's llvmpipe draws, and WebKit's Skia painting through
/// it takes 40 to 70 ms a frame for the page's shadows (Settings scrolled at 14 to 24 frames a
/// second in WSLg); Skia's CPU painting (`WEBKIT_SKIA_ENABLE_CPU_RENDERING=1`) keeps it near 60. `PPO_WEBKIT_RENDERER` can force a choice for a
/// test: "default" (nothing set), "no-dmabuf", "shm" (WEBKIT_DMABUF_RENDERER_FORCE_SHM=1),
/// "no-compositing" (WEBKIT_DISABLE_COMPOSITING_MODE=1),
/// "software" (both, and LIBGL_ALWAYS_SOFTWARE=1), "cpu" (Skia's CPU painting).
pub fn prepare(test_mode: bool, remote_debugging_port: Option<u16>, hardware_acceleration: bool) {
    let set_if_unset = |name: &str, value: &str| {
        if std::env::var_os(name).is_none() {
            // SAFETY: called first thing in main, before any other thread exists.
            unsafe { std::env::set_var(name, value) };
        }
    };
    // The file dialogs use the desktop's portal (the KDE or GNOME chooser) whenever one runs; GTK's
    // native dialog does only when told to.
    set_if_unset("GTK_USE_PORTAL", "1");
    match std::env::var("PPO_WEBKIT_RENDERER").ok().filter(|_| test_mode).as_deref() {
        Some("default") => {}
        Some("no-dmabuf") => set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
        Some("shm") => set_if_unset("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1"),
        Some("no-compositing") => set_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
        Some("software") => {
            set_if_unset("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            set_if_unset("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
            set_if_unset("LIBGL_ALWAYS_SOFTWARE", "1");
        }
        Some("cpu") => set_if_unset("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1"),
        _ => {
            if nvidia_driver() {
                for name in nvidia_renderer_switches(webkit_version(), hardware_acceleration) {
                    set_if_unset(name, "1");
                }
            }
            if !usable_render_node() || std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_some_and(|v| v != "0") {
                set_if_unset("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1");
            }
        }
    }
    // A test run's page debugging (`--remote-debugging-port`): WebKit's inspector server, which
    // Chromium's and Firefox's tools open at http://127.0.0.1:<port>.
    if let Some(port) = remote_debugging_port.filter(|_| test_mode) {
        set_if_unset("WEBKIT_INSPECTOR_HTTP_SERVER", &format!("127.0.0.1:{port}"));
    }
    // The launcher draws through X11 in a Wayland session too (XWayland), where the hand-over
    // window can be placed and kept above; Wayland when there is no X server. Not through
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

/// The window's menu bar (muda's GtkMenuBar, first in the window's box), if it has one.
fn menu_bar(window: &tauri::WebviewWindow) -> Option<gtk::MenuBar> {
    use gtk::prelude::*;
    let vbox = window.default_vbox().ok()?;
    vbox.children().into_iter().find_map(|child| child.downcast::<gtk::MenuBar>().ok())
}

/// The menu bar stays hidden until Alt (`open_menu_bar`) and hides again when its menu closes, as
/// on Windows. `hide_menu` alone did not keep it hidden: the window is made hidden and tao shows it
/// with `show_all`, which showed the menu bar again, so every window had File, View and Window
/// across its top for good (bug report #796, Linux, launcher 0.2.57). With `no_show_all` only a
/// `show` of the bar itself shows it. On the GTK thread, after the window is built.
pub fn keep_menu_bar_hidden(window: &tauri::WebviewWindow) {
    use gtk::prelude::*;
    let Some(bar) = menu_bar(window) else { return };
    bar.hide();
    bar.set_no_show_all(true);
    bar.connect_deactivate(|bar| bar.hide());
}

/// Alt alone, or Alt with a menu's letter (`menu::MNEMONICS`), that the page left alone: the menu
/// bar shows with that menu open (the first for Alt alone, as GTK's F10), and hides when the menu
/// closes (`keep_menu_bar_hidden`). Alt alone while it is open closes it. Only in the window that
/// has the keyboard. On the GTK thread.
///
/// Alt alone opens it `ALT_ALONE_SETTLE` later, if the window still has the keyboard then. Alt+Tab
/// on KDE (Wayland, the launcher through XWayland): KWin takes the Tab, and when Alt is let go it
/// gives another window the keyboard. XWayland lets go of the keys it held for the launcher as it
/// loses the keyboard, so the page can hear Alt go down and up with nothing between while its
/// window is still the active one. The File menu opened, and stayed open over the window Alt+Tab
/// went to, with Close in it (bug report #811, launcher 0.2.58).
pub fn open_menu_bar(window: &tauri::WebviewWindow, letter: Option<char>) {
    use gtk::prelude::*;
    let Some(bar) = menu_bar(window) else { return };
    // (Open, it closes for Alt alone whatever has the keyboard.)
    if bar.is_visible() {
        if letter.is_none() {
            bar.deactivate();
        }
        return;
    }
    let Ok(toplevel) = window.gtk_window() else { return };
    if letter.is_some() {
        if toplevel.is_active() {
            show_menu_bar(bar, letter);
        }
        return;
    }
    glib::timeout_add_local_once(ALT_ALONE_SETTLE, move || {
        if toplevel.is_active() && !bar.is_visible() {
            show_menu_bar(bar, None);
        }
    });
}

/// How long the window must keep the keyboard after Alt alone for its menu bar to open. KWin moves
/// the keyboard at once when Alt+Tab ends; a player pressing Alt does not notice this.
const ALT_ALONE_SETTLE: std::time::Duration = std::time::Duration::from_millis(150);

fn show_menu_bar(bar: gtk::MenuBar, letter: Option<char>) {
    use gtk::prelude::*;
    let index = letter.and_then(|letter| crate::menu::MNEMONICS.iter().position(|m| *m == letter)).unwrap_or(0);
    bar.show();
    // The menu opens under its item once the bar has its place (GTK lays out before idle work).
    glib::idle_add_local_once(move || {
        if let Some(item) = bar.children().get(index) {
            item.mnemonic_activate(false);
        }
    });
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

/// GStreamer's autoaudiosink (gst-plugins-good's autodetect plugin) is where the web view's GStreamer
/// looks for its plugins. Without it WebKitGTK's page process crashes or freezes as it sets up a
/// sound or a video ("GStreamer element autoaudiosink not found", then a NULL instance passed to
/// g_signal_connect_data): the launcher never got past its Home page's placeholders on Arch without
/// gst-plugins-good once 0.2.59's patch notes held a video (board card). `webview::apply_settings`
/// turns the page's media off then. Read once a run. Where no plugin folder is found at all (a
/// layout this does not know), it is taken as there: media stays on.
pub fn audio_sink_installed() -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSTALLED.get_or_init(|| {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        audio_sink_in(|name| std::env::var_os(name), GST_PLUGIN_DIRS, home.as_deref(), |dir| dir.is_dir(), |file| file.is_file())
            .unwrap_or(true)
    })
}

/// Where distributions put GStreamer 1.0's plugins (Arch, Fedora/openSUSE, Debian/Ubuntu, a local build).
const GST_PLUGIN_DIRS: &[&str] = &[
    "/usr/lib/gstreamer-1.0",
    "/usr/lib64/gstreamer-1.0",
    "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
    "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
    "/usr/local/lib/gstreamer-1.0",
    "/usr/local/lib64/gstreamer-1.0",
];

/// [`audio_sink_installed`] for the given environment and file system: the folders GStreamer reads
/// (GST_PLUGIN_SYSTEM_PATH_1_0 or GST_PLUGIN_SYSTEM_PATH in place of the system's folders and the
/// user's own, GST_PLUGIN_PATH_1_0 or GST_PLUGIN_PATH besides them) hold libgstautodetect.so;
/// `None` when none of those folders exists.
fn audio_sink_in(
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
    defaults: &[&str],
    home: Option<&std::path::Path>,
    is_dir: impl Fn(&std::path::Path) -> bool,
    is_file: impl Fn(&std::path::Path) -> bool,
) -> Option<bool> {
    use std::path::PathBuf;
    let list = |names: [&str; 2]| -> Option<Vec<PathBuf>> {
        names.iter().find_map(|name| env(name).filter(|v| !v.is_empty())).map(|v| std::env::split_paths(&v).collect())
    };
    let mut dirs = list(["GST_PLUGIN_SYSTEM_PATH_1_0", "GST_PLUGIN_SYSTEM_PATH"]).unwrap_or_else(|| {
        let mut dirs: Vec<PathBuf> = defaults.iter().map(PathBuf::from).collect();
        dirs.extend(home.map(|home| home.join(".local/share/gstreamer-1.0/plugins")));
        dirs
    });
    dirs.extend(list(["GST_PLUGIN_PATH_1_0", "GST_PLUGIN_PATH"]).unwrap_or_default());
    let found: Vec<PathBuf> = dirs.into_iter().filter(|dir| is_dir(dir)).collect();
    if found.is_empty() {
        return None;
    }
    Some(found.iter().any(|dir| is_file(&dir.join("libgstautodetect.so"))))
}

/// NVIDIA's own kernel driver is loaded (not nouveau).
pub fn nvidia_driver() -> bool {
    std::path::Path::new("/proc/driver/nvidia/version").exists() || std::path::Path::new("/sys/module/nvidia_drm").exists()
}

/// The WebKitGTK the program runs with, (major, minor, micro). Callable before GTK starts.
fn webkit_version() -> (u32, u32, u32) {
    use webkit2gtk::ffi::{webkit_get_major_version, webkit_get_micro_version, webkit_get_minor_version};
    // SAFETY: webkit_get_*_version read constants of the library and may be called from any thread.
    unsafe { (webkit_get_major_version(), webkit_get_minor_version(), webkit_get_micro_version()) }
}

/// The renderer's switches (each set to 1) under NVIDIA's own driver, for a WebKitGTK version and
/// Settings > Advanced > Hardware Acceleration (`prepare`'s comment).
fn nvidia_renderer_switches(version: (u32, u32, u32), hardware_acceleration: bool) -> &'static [&'static str] {
    if !hardware_acceleration || version < (2, 52, 0) {
        &["WEBKIT_DISABLE_DMABUF_RENDERER"]
    } else if version < (2, 54, 0) {
        // Never the second without the first: GPU buffers on NVIDIA are the blank window. The third:
        // the driver's leak of file descriptors (#1187).
        &["WEBKIT_DMABUF_RENDERER_FORCE_SHM", "WEBKIT_FORCE_DMABUF_RENDERER", "WEBKIT_SKIA_ENABLE_CPU_RENDERING"]
    } else if version < (2, 54, 4) {
        &["WEBKIT_DMABUF_RENDERER_FORCE_SHM", "WEBKIT_DISABLE_DMABUF_ATLAS", "WEBKIT_SKIA_ENABLE_CPU_RENDERING"]
    } else {
        &["WEBKIT_DMABUF_RENDERER_FORCE_SHM", "WEBKIT_DISABLE_DMABUF_ATLAS"]
    }
}

/// Settings > Advanced > Hardware Acceleration as stored in the profile folder's Settings file
/// (`ppo_settings::settings_file`), read before the settings module starts: on unless it says
/// `false`. Nothing is written (no file is made).
pub fn stored_hardware_acceleration(user_data: &std::path::Path) -> bool {
    std::fs::read(user_data.join(ppo_settings::settings_file::FILE_NAME))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|stored| stored["settings"]["hardwareAcceleration"].as_bool())
        .unwrap_or(true)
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

/// Shown without taking the keyboard.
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
    fn nvidia_keeps_compositing_from_webkit_2_52() {
        for version in [(2, 42, 0), (2, 50, 6)] {
            assert_eq!(nvidia_renderer_switches(version, true), ["WEBKIT_DISABLE_DMABUF_RENDERER"]);
        }
        // The distributions' NVIDIA patch turns the renderer off in 2.52 unless told not to (#1117).
        assert_eq!(
            nvidia_renderer_switches((2, 52, 6), true),
            ["WEBKIT_DMABUF_RENDERER_FORCE_SHM", "WEBKIT_FORCE_DMABUF_RENDERER", "WEBKIT_SKIA_ENABLE_CPU_RENDERING"]
        );
        for version in [(2, 54, 4), (2, 54, 6), (2, 56, 0), (3, 0, 0)] {
            // The second: pictures drawn as black boxes (#1089).
            assert_eq!(
                nvidia_renderer_switches(version, true),
                ["WEBKIT_DMABUF_RENDERER_FORCE_SHM", "WEBKIT_DISABLE_DMABUF_ATLAS"]
            );
        }
    }

    #[test]
    fn nvidia_paints_tiles_on_the_cpu_until_webkit_avoids_the_fence_leak() {
        // GPU-painted tiles ran the page's process out of file descriptors (#1187, #1190); fixed in 2.54.4.
        for (version, on_the_cpu) in [((2, 52, 0), true), ((2, 52, 6), true), ((2, 54, 0), true), ((2, 54, 3), true), ((2, 54, 4), false)] {
            let switches = nvidia_renderer_switches(version, true);
            assert_eq!(switches.contains(&"WEBKIT_SKIA_ENABLE_CPU_RENDERING"), on_the_cpu, "{version:?}");
            assert!(switches.contains(&"WEBKIT_DMABUF_RENDERER_FORCE_SHM"), "{version:?}");
        }
    }

    #[test]
    fn nvidia_with_hardware_acceleration_off_turns_the_renderer_off() {
        for version in [(2, 42, 0), (2, 52, 6), (2, 54, 6), (3, 0, 0)] {
            assert_eq!(nvidia_renderer_switches(version, false), ["WEBKIT_DISABLE_DMABUF_RENDERER"]);
        }
    }

    #[test]
    fn hardware_acceleration_is_read_from_the_settings_file() {
        let dir = std::env::temp_dir().join(format!("ppo-hw-accel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Settings");
        assert!(stored_hardware_acceleration(&dir), "no file: on");
        std::fs::write(&file, r#"{ "settings": { "hardwareAcceleration": false } }"#).unwrap();
        assert!(!stored_hardware_acceleration(&dir));
        std::fs::write(&file, r#"{ "settings": { "hardwareAcceleration": true } }"#).unwrap();
        assert!(stored_hardware_acceleration(&dir));
        std::fs::write(&file, r#"{ "settings": {} }"#).unwrap();
        assert!(stored_hardware_acceleration(&dir), "unset: on");
        std::fs::write(&file, "not json").unwrap();
        assert!(stored_hardware_acceleration(&dir), "unreadable: on");
        std::fs::remove_dir_all(&dir).unwrap();
    }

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

    /// The folders that exist and the autodetect plugin's, as `audio_sink_in` asks for them.
    fn fs<'a>(dirs: &'a [&'a str], plugins: &'a [&'a str]) -> (impl Fn(&std::path::Path) -> bool + 'a, impl Fn(&std::path::Path) -> bool + 'a) {
        (move |p: &std::path::Path| dirs.iter().any(|d| p == std::path::Path::new(d)), move |p: &std::path::Path| plugins.iter().any(|f| p == std::path::Path::new(f)))
    }

    #[test]
    fn the_audio_sink_is_found_in_the_system_s_plugin_folders() {
        let no_env = |_: &str| None;
        let defaults = &["/usr/lib/gstreamer-1.0", "/usr/lib/x86_64-linux-gnu/gstreamer-1.0"];
        // Arch with gst-plugins-good; then without it (the board card's PC).
        let (is_dir, is_file) = fs(&["/usr/lib/gstreamer-1.0"], &["/usr/lib/gstreamer-1.0/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(no_env, defaults, None, is_dir, is_file), Some(true));
        let (is_dir, is_file) = fs(&["/usr/lib/gstreamer-1.0"], &[]);
        assert_eq!(audio_sink_in(no_env, defaults, None, is_dir, is_file), Some(false));
        // Debian's folder holds it while a stray one doesn't.
        let (is_dir, is_file) = fs(defaults, &["/usr/lib/x86_64-linux-gnu/gstreamer-1.0/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(no_env, defaults, None, is_dir, is_file), Some(true));
        // The user's own plugin folder.
        let (is_dir, is_file) = fs(&["/usr/lib/gstreamer-1.0", "/home/p/.local/share/gstreamer-1.0/plugins"], &["/home/p/.local/share/gstreamer-1.0/plugins/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(no_env, defaults, Some(std::path::Path::new("/home/p")), is_dir, is_file), Some(true));
        // No plugin folder known: not known.
        let (is_dir, is_file) = fs(&[], &[]);
        assert_eq!(audio_sink_in(no_env, defaults, None, is_dir, is_file), None);
    }

    #[test]
    fn gstreamer_s_variables_choose_the_folders() {
        let defaults = &["/usr/lib/gstreamer-1.0"];
        // The AppImage's own copy (packaging/linux/package.mjs sets GST_PLUGIN_SYSTEM_PATH_1_0): the system's folders are not read.
        let env = |name: &str| (name == "GST_PLUGIN_SYSTEM_PATH_1_0").then(|| "/tmp/.mount_B/gstreamer-1.0".into());
        let (is_dir, is_file) = fs(&["/usr/lib/gstreamer-1.0", "/tmp/.mount_B/gstreamer-1.0"], &["/usr/lib/gstreamer-1.0/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(env, defaults, None, is_dir, is_file), Some(false));
        let (is_dir, is_file) = fs(&["/tmp/.mount_B/gstreamer-1.0"], &["/tmp/.mount_B/gstreamer-1.0/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(env, defaults, None, is_dir, is_file), Some(true));
        // GST_PLUGIN_PATH adds to the system's folders.
        let env = |name: &str| (name == "GST_PLUGIN_PATH").then(|| "/opt/a:/opt/gst".into());
        let (is_dir, is_file) = fs(&["/usr/lib/gstreamer-1.0", "/opt/gst"], &["/opt/gst/libgstautodetect.so"]);
        assert_eq!(audio_sink_in(env, defaults, None, is_dir, is_file), Some(true));
    }
}
