//! The launcher's WebView2 windows (Windows). What Tauri and wry leave at a browser's defaults is
//! set here: the schemes the page is served from, the browser's own keys, menus and prompts, and
//! what the page is allowed. The launcher is an app, not a browser:
//!
//! - No context menu on a right click (the page gets `contextmenu`); in development, the web view's
//!   "Inspect" item alone. Developer tools in development only.
//! - None of the browser's keys: reload, print, find, downloads, caret browsing, history (Alt+Left,
//!   Alt+Right), zoom; the page sees those keys. Ctrl with + = - _ 0 and Ctrl + wheel are the
//!   Interface Size setting (interface_zoom.rs). The mouse's back button still goes back.
//! - No pinch zoom or swipe navigation, no status bar, no autofill or "save password?", no
//!   SmartScreen, no Edge error page (a failed load leaves the window empty).
//! - Every permission the page asks for is granted without a prompt; sounds play before the first
//!   click (the chat and invite sounds of a launcher left in the background).
//! - A download asks where to save with a save dialog (`save_downloads`), not Edge's bubble.
//! - `window.close()` closes the window; an element made fullscreen fills the screen.
//! - The page's user agent, `Sec-CH-UA` brands and `Accept-Language` are fixed by the launcher
//!   (`name_to_servers`).
//! - Text and colours: two Chromium features are off (`DISABLED_FEATURES`), so the page looks the
//!   same whatever WebView2 runtime the system has updated to.
//! - The Edge component updater is off (`--disable-component-update`), so a launcher whose servers
//!   do not answer makes no connection to the internet of its own.
//! - A minimized or hidden window's page is hidden (`document.hidden`, no frames, timers slowed).
//!
//! Quirks worked around here: tao answers `WM_WINDOWPOSCHANGING` itself, so the smallest size is
//! held here; the web view hands a lone Alt and F10 to the window as a `WM_SYSCOMMAND` it waits on
//! (the page's calls stop while a menu is open), so the window follows Alt itself (`chrome_proc`);
//! wry's `WebMessageReceived` handler ends a message that is not one of Tauri's calls
//! (`tell_dropped_files`); and the web view's browser process ends only once every controller is
//! closed and every handler that holds a web view object is removed (`let_go_of_web_views`).

use ppo_common::fs_stat::PathStat as _;
use crate::host::{AppSettings, Host};
use crate::protocols::{self, APP_HOST, APP_SCHEME, GAME_ASSET_SCHEME};
use crate::interface_zoom::{interface_zoom_key, KeyInput};
use anyhow::{anyhow, Context, Result};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tauri::{AppHandle, Manager, WebviewWindow};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler, ContainsFullScreenElementChangedEventHandler,
    ContextMenuRequestedEventHandler, CoreWebView2CustomSchemeRegistration, CoreWebView2EnvironmentOptions,
    CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler, PermissionRequestedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, WindowCloseRequestedEventHandler,
};
use windows::core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName, LOCALE_ALLOW_NEUTRAL_NAMES, MAX_LOCALE_NAME};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, ToUnicode, VK_CONTROL, VK_MENU, VK_SHIFT};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SHCreateMemStream, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, EndMenu, IsIconic, IsWindowVisible, LoadImageW, PostMessageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_LOADFROMFILE,
    MINMAXINFO, SC_CLOSE, SC_KEYMENU, SIZE_MAXIMIZED, SIZE_MINIMIZED, SIZE_RESTORED, WM_CLOSE, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SWP_NOSIZE, WINDOWPOS, WM_APP,
    WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_MOVING, WM_NCDESTROY, WM_SETFOCUS, WM_SETICON, WM_SHOWWINDOW, WM_SIZE, WM_SYSCOMMAND, WM_WINDOWPOSCHANGING,
};

type EventRegistrationToken = i64;

/// The feature that lets the page's document ask for JavaScript stacks in crash reports
/// (protocols.rs serves the document with its `Document-Policy`).
const JS_CALL_STACKS_FEATURE: &str = "DocumentPolicyIncludeJSCallStacksInCrashReports";

/// The browser's command line.
fn browser_arguments(host: &Host, hardware_acceleration: bool, debugging_port: bool) -> String {
    // A run from the checkout can add to each list (PPO_WEBVIEW_DISABLE_FEATURES,
    // PPO_WEBVIEW_ENABLE_FEATURES, PPO_WEBVIEW_ARGS), for trials of the engine's switches. Never an
    // installed launcher.
    let extra = |name: &str| {
        std::env::var(name).ok().filter(|value| !host.env.packaged && !value.trim().is_empty())
    };
    let features = |switch: &str, own: &[&str], extra: Option<String>| {
        let mut all: Vec<String> = own.iter().map(|feature| feature.to_string()).collect();
        all.extend(extra.iter().flat_map(|more| more.split(',')).map(|feature| feature.trim().to_string()));
        format!("--{switch}={}", all.join(","))
    };
    let mut args = vec![
        features("disable-features", DISABLED_FEATURES, extra("PPO_WEBVIEW_DISABLE_FEATURES")),
        // The page's sounds play whether or not the player has clicked in it yet (the chat and
        // invite sounds of a launcher left in the background); a browser waits for a click.
        "--autoplay-policy=no-user-gesture-required".to_string(),
        features("enable-features", &[JS_CALL_STACKS_FEATURE], extra("PPO_WEBVIEW_ENABLE_FEATURES")),
        // No component updater. WebView2's asks edge.microsoft.com (componentupdater/api/v1/update)
        // for ten Edge components within seconds of each start and again later, the only connection
        // to the internet a launcher on closed servers made (seen in a net-log of the web view;
        // turning tracking prevention off does not stop it). Chromium's switch; not on Microsoft's
        // list of WebView2 flags, so a later runtime may stop honouring it.
        "--disable-component-update".to_string(),
    ];
    if let Some(port) = host.env.remote_debugging_port.filter(|_| debugging_port) {
        args.push(format!("--remote-debugging-port={port}"));
    }
    // Settings > Advanced > Hardware Acceleration off.
    if !hardware_acceleration {
        args.push("--disable-gpu".to_string());
    }
    args.extend(extra("PPO_WEBVIEW_ARGS"));
    args.join(" ")
}

/// Browser features switched off.
const DISABLED_FEATURES: &[&str] = &[
    // wry's own (giving any command line replaces wry's): no "mini menu" over selected text, no
    // PDF toolbar, no SmartScreen lookups of what the page loads.
    "msWebOOUI",
    "msPdfOOUI",
    "msSmartScreenProtection",
    // The page drawn as Chromium 132 drew it, the look it was made for: text with Chromium's own
    // contrast and gamma, not the ones of Windows' ClearType settings, which later Chromium reads;
    // and that Chromium's drawing code (Ganesh), whose successor (Graphite) blends translucent
    // fills to slightly other colours. With both off, what is left is rounding (at most 6 of 255
    // in a channel, at the edges of text and in translucent fills). A later runtime may drop
    // either switch.
    "UseGammaContrastRegistrySettings",
    "SkiaGraphite",
];

/// The system's display language ("en-US"), which Chromium takes as the page's (as wry does).
fn system_language() -> String {
    let mut name = [0u16; MAX_LOCALE_NAME as usize];
    let len = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), LOCALE_ALLOW_NEUTRAL_NAMES) };
    String::from_utf16_lossy(&name[..(len.max(1) - 1) as usize])
}

/// Settings > Advanced > Hardware Acceleration, as it was when the launcher started.
static HARDWARE_ACCELERATION: AtomicBool = AtomicBool::new(true);

/// The WebView2 environment of the launcher's own window. Made here, not by wry, for the one thing
/// wry's cannot do: app:// and game-asset:// registered as schemes of their own (standard, secure,
/// fetch and CORS for the page), so the page's address is app://launcher/, its storage's origin is
/// `app://launcher` (legacy_storage.rs) and the asset URLs it builds are game-asset://cache/.
pub fn environment(host: &Host, settings: &AppSettings) -> Result<ICoreWebView2Environment> {
    HARDWARE_ACCELERATION.store(settings.hardware_acceleration, Ordering::SeqCst);
    if !settings.hardware_acceleration {
        log::warn!("Hardware acceleration is off (Settings > Advanced)");
    }
    let arguments = browser_arguments(host, settings.hardware_acceleration, true);
    let environment = make_environment(&host.env.user_data_dir.join("webview"), arguments, true)?;
    LAUNCHER_ENVIRONMENT.with(|kept| *kept.borrow_mut() = Some(environment.clone()));
    Ok(environment)
}

thread_local! {
    /// The launcher window's environment, once made: its other windows (the hand-over window,
    /// host/hand_over.rs) share its profile folder, which WebView2 lets only one set of options use.
    static LAUNCHER_ENVIRONMENT: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
}

/// The environment of the launcher's own windows other than the main one (they share the page's
/// profile). The main window's when it was made, else one made with the same options. On the main
/// thread.
pub fn launcher_environment(host: &Host) -> Result<ICoreWebView2Environment> {
    if let Some(kept) = LAUNCHER_ENVIRONMENT.with(|kept| kept.borrow().clone()) {
        return Ok(kept);
    }
    let arguments = browser_arguments(host, HARDWARE_ACCELERATION.load(Ordering::SeqCst), true);
    let environment = make_environment(&host.env.user_data_dir.join("webview"), arguments, true)?;
    LAUNCHER_ENVIRONMENT.with(|kept| *kept.borrow_mut() = Some(environment.clone()));
    Ok(environment)
}

/// A window of the launcher's own that shows a page of its making and nothing else (the hand-over
/// window): none of the browser's menus, keys, developer tools or prompts.
pub fn attach_plain(window: &WebviewWindow, host: Arc<Host>) -> Result<()> {
    window
        .with_webview(move |webview| {
            let result = (|| -> Result<()> {
                let core = unsafe { webview.controller().CoreWebView2()? };
                unsafe { note_browser_process(&core) };
                unsafe { apply_settings(&core, &host, Kind::External) }
            })();
            if let Err(err) = result {
                log::warn!("The web view could not be set up: {err:#}");
            }
        })
        .context("the web view")
}

thread_local! {
    /// The environments of the web pages' windows, by the site's name.
    static EXTERNAL: RefCell<HashMap<String, ICoreWebView2Environment>> = RefCell::new(HashMap::new());
}

/// The environment of a window that shows a web page (browser_windows.rs): one per site, so that
/// one site's cookies and storage are never another's or the launcher's. The windows are private
/// ones, so nothing is kept in the folder (`<userData>/webview-external/<host>`).
/// Neither app:// nor game-asset:// exists there.
pub fn external_environment(host: &Host, hostname: &str) -> Result<ICoreWebView2Environment> {
    if let Some(known) = EXTERNAL.with(|all| all.borrow().get(hostname).cloned()) {
        return Ok(known);
    }
    let folder: String = hostname.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    let arguments = browser_arguments(host, HARDWARE_ACCELERATION.load(Ordering::SeqCst), false);
    let environment = make_environment(&host.env.user_data_dir.join("webview-external").join(folder), arguments, false)?;
    EXTERNAL.with(|all| all.borrow_mut().insert(hostname.to_string(), environment.clone()));
    Ok(environment)
}

fn make_environment(data_directory: &std::path::Path, arguments: String, launcher_schemes: bool) -> Result<ICoreWebView2Environment> {
    let options = CoreWebView2EnvironmentOptions::default();
    let (tx, rx) = mpsc::channel();
    unsafe {
        // The first window is not made yet, so nothing has set this thread up for COM (wry does the same).
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        options.set_additional_browser_arguments(arguments);
        options.set_language(system_language());
        if launcher_schemes {
            let page_origin = format!("{APP_SCHEME}://{APP_HOST}");
            let schemes = [APP_SCHEME, GAME_ASSET_SCHEME]
                .into_iter()
                .map(|name| {
                    let scheme = CoreWebView2CustomSchemeRegistration::new(name.to_string());
                    // Standard and secure: a host and a path, and a secure context.
                    scheme.set_has_authority_component(true);
                    scheme.set_treat_as_secure(true);
                    // Only the launcher's own page asks for these (with fetch and CORS).
                    scheme.set_allowed_origins(vec![page_origin.clone()]);
                    Some(ICoreWebView2CustomSchemeRegistration::from(scheme))
                })
                .collect();
            options.set_scheme_registrations(schemes);
        }
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_directory.as_os_str()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |error, environment| {
                let result = error.and_then(|()| environment.ok_or_else(|| windows::core::Error::from(E_POINTER)));
                let _ = tx.send(result);
                Ok(())
            })),
        )
        .context("WebView2 is not installed or did not start")?;
    }
    webview2_com::wait_with_pump(rx)
        .map_err(|err| anyhow!("the WebView2 environment: {err}"))?
        .context("the WebView2 environment")
}

/// Which of the launcher's windows a web view is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The launcher's own page.
    Page,
    /// A web page in a window of its own (browser_windows.rs).
    External,
}

/// How the load of a web page's window ended, for the one waiting for it.
pub type Loaded = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<(), String>>>>>;

/// Sets the main window's web view up and loads the page. The window was built at about:blank:
/// what is set here holds from the page's first request on.
pub fn attach(window: &WebviewWindow, host: Arc<Host>, page: String) -> Result<()> {
    attach_as(Kind::Page, window, host, page, None)
}

/// The same for a window that shows a web page. `loaded` hears how its load ended; the window is
/// shown when it ended well.
pub fn attach_external(window: &WebviewWindow, host: Arc<Host>, url: String, loaded: Loaded) -> Result<()> {
    attach_as(Kind::External, window, host, url, Some(loaded))
}

fn attach_as(kind: Kind, window: &WebviewWindow, host: Arc<Host>, page: String, loaded: Option<Loaded>) -> Result<()> {
    let for_events = window.clone();
    let hwnd = window.hwnd().context("the window")?.0 as isize;
    window
        .with_webview(move |webview| {
            let result = (|| -> Result<()> {
                let controller = webview.controller();
                let core = unsafe { controller.CoreWebView2()? };
                let environment = webview.environment();
                let hwnd = HWND(hwnd as *mut std::ffi::c_void);
                unsafe {
                    note_browser_process(&core);
                    CONTROLLERS.with(|all| all.borrow_mut().push(controller.clone()));
                    apply_settings(&core, &host, kind)?;
                    allow_permissions(&core)?;
                    save_downloads(&core, &for_events)?;
                    name_to_servers(&core, &host, &for_events)?;
                    match kind {
                        Kind::Page => {
                            serve_schemes(&core, &environment, host.clone(), for_events.app_handle().clone())?;
                            follow_page_requests(&core, &for_events)?;
                            watch_processes(&core, &for_events)?;
                            tell_dropped_files(&core, host.clone())?;
                            if host.env.development {
                                development_menu(&core)?;
                            }
                        }
                        Kind::External => {
                            if let Some(loaded) = loaded {
                                tell_load(&core, &for_events, loaded)?;
                            }
                        }
                    }
                    let chrome = Chrome::attach(kind, hwnd, &for_events, &host, &controller)?;
                    follow_keys(&controller, chrome)?;
                    set_icon(hwnd, &host);
                    core.Navigate(&HSTRING::from(page.as_str()))?;
                }
                Ok(())
            })();
            if let Err(err) = result {
                log::error!("The web view could not be set up: {err:#}");
            }
        })
        .context("the web view")
}

/// The launcher's icon on another of its windows (Multiview's), as the main window has it.
pub fn set_window_icon(window: &WebviewWindow, host: &Host) {
    if let Ok(hwnd) = window.hwnd() {
        // SAFETY: the window is this thread's, alive while `window` is.
        unsafe { set_icon(HWND(hwnd.0 as *mut std::ffi::c_void), host) };
    }
}

/// The window's own icon (assets/icon.ico, whose title bar and taskbar
/// sizes are the ball alone). Left as the program's where the assets are not next to the build.
unsafe fn set_icon(hwnd: HWND, host: &Host) {
    let file = host.env.assets_dir.join("icon.ico");
    if !file.fs_is_file() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd);
    for (which, width, height) in [(ICON_SMALL, SM_CXSMICON, SM_CYSMICON), (ICON_BIG, SM_CXICON, SM_CYICON)] {
        let (width, height) = (GetSystemMetricsForDpi(width, dpi), GetSystemMetricsForDpi(height, dpi));
        if let Ok(icon) = LoadImageW(None, &HSTRING::from(file.as_os_str()), IMAGE_ICON, width, height, LR_LOADFROMFILE) {
            SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

/// A minimized window restored, then focused: nothing for a window that is hidden; else on top of the others and to the foreground (which Windows grants when the
/// process may take it: the second start of the launcher has allowed it, single_instance.rs).
pub fn restore_and_focus(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{IsWindowVisible, SetForegroundWindow, SetWindowPos, ShowWindow, HWND_TOP, SWP_NOMOVE, SW_RESTORE};
    // SAFETY: plain window calls on a window of this thread.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        if !IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// The launcher's page left Alt alone (`letter` None: pressed and let go with nothing between) or
/// Alt with a letter: the page window's menu bar opens (`Chrome::key`), with the menu of that letter
/// when it has one.
pub fn page_alt_key(hwnd: HWND, letter: Option<char>) {
    if letter.is_some_and(|letter| !crate::menu::MNEMONICS.contains(&letter)) {
        return;
    }
    let key = letter.map(|letter| letter.to_ascii_lowercase() as isize).unwrap_or(0);
    // SAFETY: a message posted to the window, handled by its own subclass (`chrome_proc`).
    unsafe {
        let _ = PostMessageW(Some(hwnd), OPEN_MENU_BAR, WPARAM(0), LPARAM(key));
    }
}

/// Whether Ctrl is down now.
pub fn control_is_held() -> bool {
    unsafe { GetKeyState(i32::from(VK_CONTROL.0)) < 0 }
}

/// Runs `work` on the window's thread after what is running now has returned: a web view's event
/// must not close or resize the window it is being told about.
fn later(app: &AppHandle, work: impl FnOnce() + Send + 'static) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = app.run_on_main_thread(work);
    });
}

/// What the window itself does with the keyboard and its frame, which Tauri's does not: the menu
/// bar that Alt shows (hidden otherwise), the menu's accelerators and the zoom keys while the page
/// has the keyboard, the end of a move of the window.
struct Chrome {
    kind: Kind,
    hwnd: HWND,
    window: WebviewWindow,
    host: Arc<Host>,
    controller: ICoreWebView2Controller,
    /// Alt went down and nothing else has happened since.
    alt_alone: Cell<bool>,
    /// The menu bar is showing, opened from the keyboard, until its menu closes.
    menu_bar_shown: Cell<bool>,
    /// The request to Windows to give the menu bar the keyboard that is this window's own.
    own_menu_key: Cell<bool>,
    /// The window is being moved by its title bar.
    moving: Cell<bool>,
}

/// Posted to the window when its menu has closed.
const MENU_CLOSED: u32 = WM_APP + 0x0b10;
/// Posted to the window to open its menu bar from the keyboard (`lparam`: a menu's letter, or 0).
const OPEN_MENU_BAR: u32 = WM_APP + 0x0b11;
const CHROME_SUBCLASS: usize = 0x0b10;

impl Chrome {
    unsafe fn attach(kind: Kind, hwnd: HWND, window: &WebviewWindow, host: &Arc<Host>, controller: &ICoreWebView2Controller) -> Result<Rc<Chrome>> {
        let chrome = Rc::new(Chrome {
            kind,
            hwnd,
            window: window.clone(),
            host: host.clone(),
            controller: controller.clone(),
            alt_alone: Cell::new(false),
            menu_bar_shown: Cell::new(false),
            own_menu_key: Cell::new(false),
            moving: Cell::new(false),
        });
        // The window keeps one reference, given back when it is destroyed (`chrome_proc`).
        let kept = Rc::into_raw(chrome.clone());
        if !SetWindowSubclass(hwnd, Some(chrome_proc), CHROME_SUBCLASS, kept as usize).as_bool() {
            drop(Rc::from_raw(kept));
            return Err(anyhow!("the window's messages could not be followed"));
        }
        Ok(chrome)
    }

    /// The letters that open one of this window's menus with Alt (the `&` of its label).
    fn mnemonics(&self) -> &'static [char] {
        match self.kind {
            Kind::Page => &crate::menu::MNEMONICS,
            Kind::External => &[],
        }
    }

    /// Shows the hidden menu bar and gives it the keyboard, as Alt does in a window with a menu:
    /// alone, the bar with its first menu marked; with a menu's letter, that menu open. The bar
    /// hides again when the menu closes (a choice made, Escape, Alt, a click elsewhere).
    /// (Once the key that asked for it has gone on to the page, which sees it too.)
    unsafe fn open_menu_bar(&self, letter: Option<char>) {
        let key = letter.map(|letter| letter.to_ascii_lowercase() as isize).unwrap_or(0);
        let _ = PostMessageW(Some(self.hwnd), OPEN_MENU_BAR, WPARAM(0), LPARAM(key));
    }

    /// The window shows the launcher's own page, with the bridge in it.
    fn shows_the_launchers_page(&self) -> bool {
        self.window.url().is_ok_and(|url| url.as_str().starts_with(&crate::window::app_scheme_url("")))
    }

    unsafe fn menu_bar_asked(&self, key: LPARAM) {
        if !self.menu_bar_shown.replace(true) {
            let _ = self.window.show_menu();
        }
        // The keyboard is the web view's, in another process: the menu needs it in this window.
        let _ = SetFocus(Some(self.hwnd));
        // Returns when the menu has closed (or at once, when Windows does not open it: the window
        // is no longer the one in front).
        self.own_menu_key.set(true);
        SendMessageW(self.hwnd, WM_SYSCOMMAND, Some(WPARAM(SC_KEYMENU as usize)), Some(key));
        self.own_menu_key.set(false);
        // After the menu's choice, which is on its way to the window as a message of its own.
        let _ = PostMessageW(Some(self.hwnd), MENU_CLOSED, WPARAM(0), LPARAM(0));
    }

    unsafe fn menu_closed(&self) {
        if self.menu_bar_shown.replace(false) {
            let _ = self.window.hide_menu();
            let _ = self.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }

    /// A key pressed or let go while the page has the keyboard. Returns whether the page is not to
    /// see it.
    unsafe fn key(&self, key: u32, down: bool, status: &COREWEBVIEW2_PHYSICAL_KEY_STATUS) -> bool {
        let held = |key: u16| GetKeyState(i32::from(key)) < 0;
        let (control, alt, shift) = (held(VK_CONTROL.0), held(VK_MENU.0), held(VK_SHIFT.0));
        // The window acts only on the keys the page left alone: in the launcher's page the bridge
        // says which (`ppo:menuKey`, window.rs `menu_key`); a page without the bridge (one
        // navigated to) cannot, so the window acts on every key there.
        let bridge_decides = self.kind == Kind::Page && self.shows_the_launchers_page();
        // Alt pressed and let go with nothing between shows the menu bar. (AltGr is Ctrl with the
        // right Alt: not that.)
        if key == u32::from(VK_MENU.0) {
            if down {
                self.alt_alone.set(!(control && status.IsExtendedKey.as_bool()));
            } else if self.alt_alone.replace(false) && !bridge_decides {
                self.open_menu_bar(None);
            }
            return false;
        }
        self.alt_alone.set(false);
        if !down {
            return false;
        }
        let letter = char::from_u32(key).filter(|c| c.is_ascii_uppercase());
        // Alt with a menu's letter opens that menu.
        if let Some(letter) = letter.filter(|letter| alt && !control && !shift && self.mnemonics().contains(letter)) {
            if !bridge_decides {
                self.open_menu_bar(Some(letter));
            }
            return false;
        }
        if self.kind != Kind::Page {
            return false;
        }
        // Ctrl with + = - _ or 0 changes the Interface Size, and the page never sees the key.
        let input = KeyInput { key_down: true, key: typed(key, status.ScanCode, shift), control, meta: false, alt, shift };
        if let Some(zoom) = interface_zoom_key(&input, false) {
            crate::window::zoom_key(zoom);
            return true;
        }
        // The menu's accelerators (menu.rs). The page sees the key too. Development's own keys
        // come before the page.
        let Some(name) = crate::menu::key_name(key) else { return false };
        if let Some(action) = crate::menu::accelerator(self.host.env.development, &name, control, alt, shift) {
            if !bridge_decides || crate::menu::before_the_page(&name, control, alt, shift) {
                let (app, host) = (self.window.app_handle().clone(), self.host.clone());
                let on_main = app.clone();
                later(&app, move || crate::menu::run(&on_main, &host, action));
            }
        }
        false
    }
}

/// What a key types with Shift held or not, and no other modifier: `KeyboardEvent.key` for the keys
/// that type something ("=", "+", "0"). "" for the others.
unsafe fn typed(key: u32, scan_code: u32, shift: bool) -> String {
    let mut keyboard = [0u8; 256];
    if shift {
        keyboard[usize::from(VK_SHIFT.0)] = 0x80;
    }
    let mut text = [0u16; 8];
    // 4: the keyboard's own state (a dead key waiting) is left as it is.
    let length = ToUnicode(key, scan_code, Some(&keyboard), &mut text, 4);
    if length > 0 {
        String::from_utf16_lossy(&text[..length as usize])
    } else {
        String::new()
    }
}

unsafe extern "system" fn chrome_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, data: usize) -> LRESULT {
    let chrome = &*(data as *const Chrome);
    match message {
        // wry hands the keyboard back to the web view whenever the window gets it: not while the
        // menu bar has it.
        WM_SETFOCUS if chrome.menu_bar_shown.get() => return DefWindowProcW(hwnd, message, wparam, lparam),
        // The web view passes Alt (and F10) on as the system's request to give the menu bar the
        // keyboard, and waits for the answer: with the bar hidden there is nothing to give, and
        // with it shown the web view would wait for as long as the menu is open, the page's calls
        // with it. Alt is followed here instead (`Chrome::key`), and that request is this
        // window's own. (Alt with Space, the window's own menu, goes on as it is.)
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_KEYMENU as usize => {
            if !chrome.own_menu_key.replace(false) && lparam.0 == 0 {
                return LRESULT(0);
            }
        }
        // Close from outside the window (the taskbar's "Close window", Alt+F4, the system menu)
        // while Alt has the menu bar in the system's menu mode: Windows' own handling ignores it
        // there, so the window would stay open. The menu mode is ended and the window closes as
        // `SC_CLOSE` closes it.
        WM_SYSCOMMAND if (wparam.0 & 0xfff0) == SC_CLOSE as usize && chrome.menu_bar_shown.get() => {
            let _ = EndMenu();
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        MENU_CLOSED => {
            chrome.menu_closed();
            return LRESULT(0);
        }
        OPEN_MENU_BAR => {
            chrome.menu_bar_asked(lparam);
            return LRESULT(0);
        }
        // A size some other program gives the window (a snap tool, a window manager) is held to the
        // window's smallest size, as one the player drags is. Windows does that itself where the
        // window passes this message on; tao answers it instead.
        WM_WINDOWPOSCHANGING => {
            let place = &mut *(lparam.0 as *mut WINDOWPOS);
            if !place.flags.contains(SWP_NOSIZE) && !IsIconic(hwnd).as_bool() {
                let mut sizes = MINMAXINFO::default();
                SendMessageW(hwnd, WM_GETMINMAXINFO, Some(WPARAM(0)), Some(LPARAM(&mut sizes as *mut MINMAXINFO as isize)));
                place.cx = place.cx.max(sizes.ptMinTrackSize.x);
                place.cy = place.cy.max(sizes.ptMinTrackSize.y);
            }
        }
        // A minimized or hidden window's page is hidden:
        // `document.hidden`, no frames drawn, timers slowed, react-query's polls and the launcher's
        // quiet (launcher_quiet.ts) stopped. WebView2 does not do it by itself (Microsoft's samples
        // set IsVisible on minimize); without it, a minimized launcher drew its page at the screen's
        // rate behind the game (requestAnimationFrame ran as often minimized as shown, and the page
        // stayed "visible").
        WM_SIZE => {
            if wparam.0 == SIZE_MINIMIZED as usize {
                let _ = chrome.controller.SetIsVisible(false);
            } else if (wparam.0 == SIZE_RESTORED as usize || wparam.0 == SIZE_MAXIMIZED as usize) && IsWindowVisible(hwnd).as_bool() {
                let _ = chrome.controller.SetIsVisible(true);
            }
        }
        WM_SHOWWINDOW => {
            if wparam.0 == 0 {
                let _ = chrome.controller.SetIsVisible(false);
            } else if !IsIconic(hwnd).as_bool() {
                let _ = chrome.controller.SetIsVisible(true);
            }
        }
        WM_MOVING => chrome.moving.set(true),
        // The window may be on another screen now, which may not fit its size.
        WM_EXITSIZEMOVE => {
            if chrome.moving.replace(false) && chrome.kind == Kind::Page {
                later(chrome.window.app_handle(), crate::window::apply_zoom);
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(chrome_proc), CHROME_SUBCLASS);
            let result = DefSubclassProc(hwnd, message, wparam, lparam);
            drop(Rc::from_raw(data as *const Chrome));
            return result;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// The keys the web view does not treat as text come here first (`Chrome::key`).
unsafe fn follow_keys(controller: &ICoreWebView2Controller, chrome: Rc<Chrome>) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    controller.add_AcceleratorKeyPressed(
        &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            args.KeyEventKind(&mut kind)?;
            let mut key = 0u32;
            args.VirtualKey(&mut key)?;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            args.PhysicalKeyStatus(&mut status)?;
            let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
            if chrome.key(key, down, &status) {
                args.SetHandled(true)?;
            }
            Ok(())
        })),
        &mut token,
    )?;
    // (The handler holds the controller through `chrome`: let go at the end.)
    let controller = controller.clone();
    AT_THE_END.with(|all| all.borrow_mut().push(Box::new(move || unsafe {
        let _ = controller.remove_AcceleratorKeyPressed(token);
    })));
    Ok(())
}

/// In development a right click offers to inspect what is under the pointer, and nothing else.
/// (The item is the web view's own, so it reads "Inspect".)
unsafe fn development_menu(core: &ICoreWebView2) -> Result<()> {
    let Ok(core) = core.cast::<ICoreWebView2_11>() else { return Ok(()) };
    let mut token = EventRegistrationToken::default();
    core.add_ContextMenuRequested(
        &ContextMenuRequestedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else { return Ok(()) };
            let items = args.MenuItems()?;
            let mut count = 0u32;
            items.Count(&mut count)?;
            for index in (0..count).rev() {
                let mut name = PWSTR::null();
                items.GetValueAtIndex(index)?.Name(&mut name)?;
                if take_pwstr(name) != "inspectElement" {
                    items.RemoveValueAtIndex(index)?;
                }
            }
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

/// The paths of files dropped on the page (dropped_files.rs): the bridge posts each File to the web
/// view with an id, and the web view, which knows where a File came from, gives its path.
///
/// The post is one of Tauri's own calls sent the way Tauri sends them when it cannot use its
/// scheme (`ipc_send` on the channel below, as a text): the handler wry has on these messages comes
/// before this one, and fails anything that is not such a call, which would end the message there.
unsafe fn tell_dropped_files(core: &ICoreWebView2, host: Arc<Host>) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    let page = crate::window::app_scheme_url("");
    core.add_WebMessageReceived(
        &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut source = PWSTR::null();
            args.Source(&mut source)?;
            if !take_pwstr(source).starts_with(&page) {
                return Ok(());
            }
            let mut message = PWSTR::null();
            if args.TryGetWebMessageAsString(&mut message).is_err() {
                return Ok(());
            }
            let message: serde_json::Value = serde_json::from_str(&take_pwstr(message)).unwrap_or_default();
            let payload = &message["payload"];
            if payload["channel"] != crate::dropped_files::POSTED_CHANNEL {
                return Ok(());
            }
            let Some(id) = payload["args"][0].as_str() else { return Ok(()) };
            let path = (|| -> windows::core::Result<String> {
                let objects = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?.AdditionalObjects()?;
                let mut count = 0u32;
                objects.Count(&mut count)?;
                if count == 0 {
                    return Ok(String::new());
                }
                let mut path = PWSTR::null();
                objects.GetValueAtIndex(0)?.cast::<ICoreWebView2File>()?.Path(&mut path)?;
                Ok(take_pwstr(path))
            })();
            if let Err(err) = &path {
                log::warn!("The web view did not give a dropped file's path: {err}");
            }
            host.dropped_files.put(id.to_string(), path.unwrap_or_default());
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

/// A web page's window: shown when its page has loaded, and the one that opened it told how the
/// load ended (browser_windows.rs).
unsafe fn tell_load(core: &ICoreWebView2, window: &WebviewWindow, loaded: Loaded) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    let window = window.clone();
    core.add_NavigationCompleted(
        &NavigationCompletedEventHandler::create(Box::new(move |core, args| {
            let (Some(core), Some(args)) = (core, args) else { return Ok(()) };
            let mut source = PWSTR::null();
            core.Source(&mut source)?;
            let source = take_pwstr(source);
            // The empty page the window was built with.
            if source == "about:blank" {
                return Ok(());
            }
            let Some(loaded) = loaded.lock().unwrap().take() else { return Ok(()) };
            let mut success = BOOL::default();
            args.IsSuccess(&mut success)?;
            if success.as_bool() {
                let _ = window.show();
                let _ = loaded.send(Ok(()));
            } else {
                let mut status = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                args.WebErrorStatus(&mut status)?;
                let _ = loaded.send(Err(format!("Error: ERR_FAILED (-2) loading '{source}' (web error {})", status.0)));
            }
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

/// The browser features an app's window does not have, off.
unsafe fn apply_settings(core: &ICoreWebView2, host: &Host, kind: Kind) -> Result<()> {
    let settings = core.Settings()?;
    let development = host.env.development && kind == Kind::Page;
    // No menu on a right click, but in development: see `development_menu`.
    settings.SetAreDefaultContextMenusEnabled(development)?;
    // Developer tools exist in development only (F12, Ctrl+Shift+I, the View menu's item). The
    // debugging port of a test run does not need them.
    settings.SetAreDevToolsEnabled(development)?;
    // No link address shown at the window's edge when a link is pointed at.
    settings.SetIsStatusBarEnabled(false)?;
    // Ctrl+wheel and Ctrl+plus/minus/0 change the Interface Size setting (interface_zoom.rs), not
    // the browser's own zoom.
    settings.SetIsZoomControlEnabled(false)?;
    // A page that fails to load leaves the window empty, without Edge's error page.
    settings.SetIsBuiltInErrorPageEnabled(false)?;
    settings.SetAreHostObjectsAllowed(false)?;
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings3>() {
        // F5/Ctrl+R (reload), Ctrl+P (print), Ctrl+F/F3 (find), Ctrl+J, Ctrl+U, Ctrl+G, F7 (caret
        // browsing), F12, Alt+Left/Right: none of them does anything in the launcher's window.
        // Editing keys (Ctrl+C/V/X/A/Z/Y) are not among these.
        settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() {
        // No remembered form entries under inputs, no "save password?".
        settings.SetIsGeneralAutofillEnabled(false)?;
        settings.SetIsPasswordAutosaveEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings5>() {
        settings.SetIsPinchZoomEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings6>() {
        settings.SetIsSwipeNavigationEnabled(false)?;
    }
    if let Ok(settings) = settings.cast::<ICoreWebView2Settings8>() {
        // No SmartScreen check of the addresses the page loads.
        settings.SetIsReputationCheckingRequired(false)?;
    }
    Ok(())
}

thread_local! {
    /// Requests of app:// and game-asset:// whose file is being read, by number (`serve_schemes`).
    static SERVING: RefCell<HashMap<u64, (ICoreWebView2WebResourceRequestedEventArgs, ICoreWebView2Deferral, ICoreWebView2Environment)>> =
        RefCell::new(HashMap::new());
}

/// Answers app://launcher/ and game-asset://cache/ (protocols.rs). The file is read on a blocking
/// thread and the answer given back on the window's thread: read on the window's thread, a busy
/// or slow disk held the whole window up for every page file and picture (a staging launcher on a
/// hard disk that other programs were reading went "Not responding" while pages loaded their
/// character and stage pictures).
unsafe fn serve_schemes(core: &ICoreWebView2, environment: &ICoreWebView2Environment, host: Arc<Host>, app: AppHandle) -> Result<()> {
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for scheme in [APP_SCHEME, GAME_ASSET_SCHEME] {
        let filter = HSTRING::from(format!("{scheme}://*"));
        // Workers and frames too, where the web view is new enough to tell them apart.
        match core.cast::<ICoreWebView2_22>() {
            Ok(core) => core.AddWebResourceRequestedFilterWithRequestSourceKinds(
                &filter,
                COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
                COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
            )?,
            Err(_) => core.AddWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL)?,
        }
    }
    let environment = environment.clone();
    let mut token = EventRegistrationToken::default();
    core.add_WebResourceRequested(
        &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut uri = PWSTR::null();
            args.Request()?.Uri(&mut uri)?;
            let uri = take_pwstr(uri);
            // Not one of the two schemes (Tauri's own http://<name>.localhost/ ones): wry answers.
            let Ok(url) = tauri::Url::parse(&uri) else { return Ok(()) };
            if url.scheme() != APP_SCHEME && url.scheme() != GAME_ASSET_SCHEME {
                return Ok(());
            }
            let (scheme, request_host, path) = (url.scheme().to_string(), url.host_str().map(str::to_string), url.path().to_string());
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let deferral = args.GetDeferral()?;
            SERVING.with(|serving| serving.borrow_mut().insert(id, (args.clone(), deferral, environment.clone())));
            let (host, app) = (host.clone(), app.clone());
            tauri::async_runtime::spawn_blocking(move || {
                let served = protocols::serve(&host, &uri, &scheme, request_host.as_deref(), &path);
                let _ = app.run_on_main_thread(move || {
                    let Some((args, deferral, environment)) = SERVING.with(|serving| serving.borrow_mut().remove(&id)) else { return };
                    // SAFETY: the web view's own objects, on its thread.
                    unsafe {
                        // No answer (the game assets' handler failed): the request fails.
                        if let Some(served) = served {
                            let headers: String = served.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
                            let body = SHCreateMemStream(Some(&served.body));
                            if let Ok(response) = environment.CreateWebResourceResponse(
                                body.as_ref(),
                                i32::from(served.status),
                                &HSTRING::from(served.reason),
                                &HSTRING::from(headers),
                            ) {
                                let _ = args.SetResponse(&response);
                            }
                        }
                        let _ = deferral.Complete();
                    }
                });
            });
            Ok(())
        })),
        &mut token,
    )?;
    // (The handler holds the environment: let go at the end.)
    let core = core.clone();
    AT_THE_END.with(|all| all.borrow_mut().push(Box::new(move || unsafe {
        let _ = core.remove_WebResourceRequested(token);
    })));
    Ok(())
}

/// The page gets every permission it asks for: no prompt is ever shown. (A page that asks first,
/// with `navigator.permissions.query` or `Notification.permission`, is told "granted"; WebView2
/// keeps such answers per http(s) origin only, `SetPermissionState` fails for app://launcher, so the
/// bridge gives the launcher's page that answer: src/tauri/bridge.)
unsafe fn allow_permissions(core: &ICoreWebView2) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    core.add_PermissionRequested(
        &PermissionRequestedEventHandler::create(Box::new(|_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW)
        })),
        &mut token,
    )?;
    Ok(())
}

thread_local! {
    /// Downloads waiting for their save dialog's answer, by number (`save_downloads`).
    static DOWNLOADS: RefCell<HashMap<u64, (ICoreWebView2DownloadStartingEventArgs, ICoreWebView2Deferral)>> = RefCell::new(HashMap::new());
}

/// A download asks where to save with a save dialog over the window (titled with the download's
/// address), the suggested file in the downloads folder, and is cancelled when the dialog is;
/// nothing else shows. WebView2 would save at once and show Edge's download bubble: the dialog
/// (host/save_dialog.rs) is asked here instead, and the bubble kept hidden.
unsafe fn save_downloads(core: &ICoreWebView2, window: &WebviewWindow) -> Result<()> {
    use std::sync::atomic::AtomicU64;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Ok(core) = core.cast::<ICoreWebView2_4>() else { return Ok(()) };
    let (app, window) = (window.app_handle().clone(), window.clone());
    let mut token = EventRegistrationToken::default();
    core.add_DownloadStarting(
        &webview2_com::DownloadStartingEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            args.SetHandled(true)?;
            let mut path = PWSTR::null();
            args.ResultFilePath(&mut path)?;
            let default_path = take_pwstr(path);
            let mut address = PWSTR::null();
            args.DownloadOperation()?.Uri(&mut address)?;
            let title = take_pwstr(address);
            let owner = window.hwnd().map(|hwnd| hwnd.0 as isize).unwrap_or(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let deferral = args.GetDeferral()?;
            DOWNLOADS.with(|downloads| downloads.borrow_mut().insert(id, (args.clone(), deferral)));
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let options = ppo_main::setup::SaveDialogOptions { default_path, filters: Vec::new() };
                let chosen = crate::host::save_dialog::show_download_dialog(options, title, owner).await.file_path;
                let _ = app.run_on_main_thread(move || {
                    let Some((args, deferral)) = DOWNLOADS.with(|downloads| downloads.borrow_mut().remove(&id)) else { return };
                    // SAFETY: the web view's own objects, on its thread.
                    unsafe {
                        let _ = match chosen {
                            Some(path) => args.SetResultFilePath(&HSTRING::from(path)),
                            None => args.SetCancel(true),
                        };
                        let _ = deferral.Complete();
                    }
                });
            });
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

/// How the page names itself to servers. The `User-Agent` is the window's (window.rs
/// `user_agent`); this adds what a setting cannot reach: the `Sec-CH-UA` brands (WebView2's own
/// name Microsoft Edge and WebView2; the launcher's name Chromium 132, as its user agent does, so
/// servers see the same brands whatever runtime the system has) and `Accept-Language` with
/// `navigator.languages` (the app's one locale; WebView2 would add the bare language).
unsafe fn name_to_servers(core: &ICoreWebView2, host: &Host, window: &WebviewWindow) -> Result<()> {
    let version = window.app_handle().package_info().version.to_string();
    let chrome = crate::window::CHROME_VERSION;
    let major = chrome.split('.').next().unwrap_or(chrome);
    // Chromium 132's brand list: its own name and that version's "not a brand" entry.
    let brands = |full: bool| {
        serde_json::json!([
            { "brand": "Not A(Brand", "version": if full { "8.0.0.0" } else { "8" } },
            { "brand": "Chromium", "version": if full { chrome } else { major } },
        ])
    };
    let params = serde_json::json!({
        "userAgent": crate::window::user_agent(&host.env.app_name(), &version),
        "acceptLanguage": chromium_locale(&system_language()),
        "platform": "Win32",
        "userAgentMetadata": {
            "brands": brands(false),
            "fullVersionList": brands(true),
            "fullVersion": chrome,
            "platform": "Windows",
            "platformVersion": windows_platform_version(),
            "architecture": if cfg!(target_arch = "aarch64") { "arm" } else { "x86" },
            "model": "",
            "mobile": false,
            "bitness": "64",
            "wow64": false,
        },
    });
    core.CallDevToolsProtocolMethod(
        &HSTRING::from("Emulation.setUserAgentOverride"),
        &HSTRING::from(params.to_string()),
        &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|result, _| {
            if let Err(err) = result {
                log::warn!("The page's user agent hints could not be set: {err}");
            }
            Ok(())
        })),
    )?;
    Ok(())
}

/// `Sec-CH-UA-Platform-Version` as Chromium works it out on Windows: the version of the
/// UniversalApiContract, which goes with the Windows build.
fn windows_platform_version() -> &'static str {
    let build = windows_version::OsVersion::current().build;
    match build {
        26100.. => "19.0.0",
        22621.. => "15.0.0",
        22000.. => "14.0.0",
        19044.. => "10.0.0",
        19041.. => "8.0.0",
        _ => "0.0.0",
    }
}

/// The locale Chromium runs in for a system language (ui/base/l10n `CheckAndResolveLocale`): the
/// launcher's locale (as the modules are given it) and the page's `Accept-Language`.
pub fn chromium_locale(system: &str) -> String {
    const LOCALES: &[&str] = &[
        "af", "am", "ar", "bg", "bn", "ca", "cs", "da", "de", "el", "en-GB", "en-US", "es", "es-419", "et", "fa", "fi",
        "fil", "fr", "gu", "he", "hi", "hr", "hu", "id", "it", "ja", "kn", "ko", "lt", "lv", "ml", "mr", "ms", "nb",
        "nl", "pl", "pt-BR", "pt-PT", "ro", "ru", "sk", "sl", "sr", "sv", "sw", "ta", "te", "th", "tr", "uk", "ur",
        "vi", "zh-CN", "zh-TW",
    ];
    if LOCALES.contains(&system) {
        return system.to_string();
    }
    let mut parts = system.split('-');
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let rest: Vec<String> = parts.map(|p| p.to_ascii_uppercase()).collect();
    let region = rest.last().cloned().unwrap_or_default();
    let resolved = match language.as_str() {
        "es" if !region.is_empty() && region != "ES" => "es-419",
        "pt" if region == "BR" || region.is_empty() => "pt-BR",
        "pt" => "pt-PT",
        "zh" if rest.iter().any(|p| matches!(p.as_str(), "TW" | "HK" | "MO" | "HANT")) => "zh-TW",
        "zh" => "zh-CN",
        "en" if matches!(region.as_str(), "AU" | "CA" | "GB" | "IN" | "NZ" | "ZA") => "en-GB",
        "en" => "en-US",
        "no" | "nn" => "nb",
        "tl" => "fil",
        "iw" => "he",
        other => LOCALES.iter().copied().find(|l| *l == other).unwrap_or("en-US"),
    };
    resolved.to_string()
}

/// What the page can ask of its window: `window.close()` closes it, and an element made
/// fullscreen makes the window fullscreen.
unsafe fn follow_page_requests(core: &ICoreWebView2, window: &WebviewWindow) -> Result<()> {
    let mut token = EventRegistrationToken::default();
    let closing = window.clone();
    core.add_WindowCloseRequested(
        &WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            let _ = closing.close();
            Ok(())
        })),
        &mut token,
    )?;
    let filling = window.clone();
    core.add_ContainsFullScreenElementChanged(
        &ContainsFullScreenElementChangedEventHandler::create(Box::new(move |core, _| {
            let Some(core) = core else { return Ok(()) };
            let mut contains = BOOL::default();
            core.ContainsFullScreenElement(&mut contains)?;
            let _ = filling.set_fullscreen(contains.as_bool());
            Ok(())
        })),
        &mut token,
    )?;
    Ok(())
}

/// The page and the web view's processes watched (`ppo_main::hang_watch`): main.log says when the
/// page freezes, answers again, and when its process or another of the web view's
/// ends. WebView2 tells all of it in one event, `ProcessFailed`, and has no word for "answers
/// again": a script is sent to the frozen page, and its answer is the page answering.
unsafe fn watch_processes(core: &ICoreWebView2, window: &WebviewWindow) -> Result<()> {
    use ppo_main::hang_watch::{watch_child_processes, watch_window, GoneDetails, WatchedWindow, STACK_WAIT_MS};

    const LOG: ppo_core::Scope = ppo_core::Scope::new("");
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
        // WebView2 cannot read a frozen page's JavaScript stack.
        fn collect_javascript_call_stack(&self) -> Option<futures::future::BoxFuture<'static, Result<Option<String>, ()>>> {
            None
        }
    }
    let log: ppo_main::hang_watch::Log = Arc::new(|message: &str| LOG.warn(message));
    let watch = Arc::new(watch_window(Arc::new(Watched(window.clone())), log.clone(), Arc::new(ppo_common::js::date_now), STACK_WAIT_MS));
    let child_gone = watch_child_processes(log);
    let mut token = EventRegistrationToken::default();
    core.add_ProcessFailed(
        &webview2_com::ProcessFailedEventHandler::create(Box::new(move |core, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
            args.ProcessFailedKind(&mut kind)?;
            let mut reason = COREWEBVIEW2_PROCESS_FAILED_REASON_UNEXPECTED;
            let mut exit_code = 0;
            let mut description = String::new();
            if let Ok(more) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                more.Reason(&mut reason)?;
                more.ExitCode(&mut exit_code)?;
                let mut text = PWSTR::null();
                more.ProcessDescription(&mut text)?;
                description = take_pwstr(text);
            }
            let details = |process_type: Option<&str>| GoneDetails {
                reason: process_gone_reason(reason).to_string(),
                exit_code: f64::from(exit_code),
                process_type: process_type.map(String::from),
                name: Some(description.clone()).filter(|name| !name.is_empty()),
            };
            match kind {
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE => {
                    // (The watch reads the page's stack in a task.)
                    let _runtime = tauri::async_runtime::handle().inner().enter();
                    watch.unresponsive();
                    if let Some(core) = core {
                        let answering = watch.clone();
                        let answered = webview2_com::ExecuteScriptCompletedHandler::create(Box::new(move |_, _| {
                            answering.responsive();
                            Ok(())
                        }));
                        core.ExecuteScript(&HSTRING::from("0"), &answered)?;
                    }
                }
                COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => watch.render_process_gone(&details(None)),
                other => child_gone(&details(Some(child_process_type(other)))),
            }
            Ok(())
        })),
        &mut token,
    )?;
    // Nothing is told of the web view's processes once the quit has let it go (they end then; the
    // log is closed at the very end, main.rs).
    let core = core.clone();
    AT_THE_END.with(|all| all.borrow_mut().push(Box::new(move || unsafe {
        let _ = core.remove_ProcessFailed(token);
    })));
    Ok(())
}

/// The `reason` main.log gives for a process that ended, for what WebView2 says of it.
fn process_gone_reason(reason: COREWEBVIEW2_PROCESS_FAILED_REASON) -> &'static str {
    match reason {
        COREWEBVIEW2_PROCESS_FAILED_REASON_TERMINATED => "killed",
        COREWEBVIEW2_PROCESS_FAILED_REASON_CRASHED => "crashed",
        COREWEBVIEW2_PROCESS_FAILED_REASON_LAUNCH_FAILED => "launch-failed",
        COREWEBVIEW2_PROCESS_FAILED_REASON_OUT_OF_MEMORY => "oom",
        // UNEXPECTED, UNRESPONSIVE, PROFILE_DELETED.
        _ => "abnormal-exit",
    }
}

/// The `type` main.log gives for a child process, for WebView2's kind of failure.
fn child_process_type(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> &'static str {
    match kind {
        COREWEBVIEW2_PROCESS_FAILED_KIND_GPU_PROCESS_EXITED => "GPU",
        COREWEBVIEW2_PROCESS_FAILED_KIND_UTILITY_PROCESS_EXITED => "Utility",
        COREWEBVIEW2_PROCESS_FAILED_KIND_SANDBOX_HELPER_PROCESS_EXITED => "Sandbox helper",
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_PLUGIN_PROCESS_EXITED => "Pepper Plugin",
        COREWEBVIEW2_PROCESS_FAILED_KIND_PPAPI_BROKER_PROCESS_EXITED => "Pepper Plugin Broker",
        // WebView2's own kinds: the web view's browser process, a frame's renderer.
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => "Browser",
        COREWEBVIEW2_PROCESS_FAILED_KIND_FRAME_RENDER_PROCESS_EXITED => "Frame renderer",
        _ => "Unknown",
    }
}

/// The browser processes of the web views made (one per WebView2 environment), each held open
/// from the moment its web view was set up, so a number reused later is never taken for it.
/// WebView2's browser process is a process of its own, which ends after its last web view has
/// closed and its environment has been let go, and its children (GPU, renderers, network service)
/// with it. [`wait_for_browser_processes`] makes the launcher end after them, so nothing of it is
/// left running once its process has ended.
static BROWSER_PROCESSES: Mutex<Vec<(u32, isize)>> = Mutex::new(Vec::new());

thread_local! {
    /// The controllers of the web views made, closed again at the end (wry closes each when its
    /// window goes; the handlers they hold keep a reference of their own).
    static CONTROLLERS: RefCell<Vec<ICoreWebView2Controller>> = const { RefCell::new(Vec::new()) };
    /// What lets go of a handler that holds a web view object of its own (a controller, an
    /// environment), run at the end: such a handler and the object it is registered on hold each
    /// other, and neither would be let go.
    static AT_THE_END: RefCell<Vec<Box<dyn FnOnce()>>> = RefCell::new(Vec::new());
}

/// Notes the browser process of `core`'s environment (once per process).
unsafe fn note_browser_process(core: &ICoreWebView2) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
    let mut pid = 0u32;
    if core.BrowserProcessId(&mut pid).is_err() || pid == 0 {
        return;
    }
    let mut known = BROWSER_PROCESSES.lock().unwrap();
    if known.iter().any(|(known_pid, _)| *known_pid == pid) {
        return;
    }
    if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
        known.push((pid, handle.0 as isize));
    }
}

/// The quit has destroyed the windows (life.rs; on the main thread): every web view object this
/// module holds is let go, so that the browser processes can end while the quit goes on. Run again
/// at the end: a window made after it (none is) is let go then.
pub fn let_go_of_web_views() {
    for let_go in AT_THE_END.with(|all| std::mem::take(&mut *all.borrow_mut())) {
        let_go();
    }
    for controller in CONTROLLERS.with(|all| std::mem::take(&mut *all.borrow_mut())) {
        // SAFETY: a controller of this thread; closing one already closed does nothing.
        let _ = unsafe { controller.Close() };
    }
    LAUNCHER_ENVIRONMENT.with(|kept| kept.borrow_mut().take());
    EXTERNAL.with(|all| all.borrow_mut().clear());
}

/// How long the end of the launcher waits for its web views' browser processes, at most.
const BROWSER_PROCESS_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The end of the launcher, after its quit has run and its windows are destroyed (main.rs,
/// `RunEvent::Exit`; on the main thread): the environments this thread kept are let go, and the
/// web views' browser processes (with their GPU, renderer and network service processes) are
/// waited for, [`BROWSER_PROCESS_WAIT`] at most, while this thread's messages are handled (the web
/// views' last calls come to it). A wait that reaches the limit is noted on stderr.
pub fn wait_for_browser_processes() {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, QS_ALLINPUT};
    let_go_of_web_views();
    let processes = std::mem::take(&mut *BROWSER_PROCESSES.lock().unwrap());
    let began = std::time::Instant::now();
    for (pid, handle) in processes {
        let handle = HANDLE(handle as *mut std::ffi::c_void);
        // SAFETY: a process handle this module opened and nothing else closes; messages handled
        // on the thread that owns the windows.
        unsafe {
            loop {
                if WaitForSingleObject(handle, 0) == WAIT_OBJECT_0 {
                    break;
                }
                let left = BROWSER_PROCESS_WAIT.saturating_sub(began.elapsed());
                if left.is_zero() {
                    log::warn!("The web view's browser process {pid} had not ended {} s after the launcher's quit", BROWSER_PROCESS_WAIT.as_secs());
                    break;
                }
                let woke = MsgWaitForMultipleObjects(Some(&[handle]), false, left.as_millis() as u32, QS_ALLINPUT);
                if woke == WAIT_OBJECT_0 || woke == WAIT_TIMEOUT {
                    continue;
                }
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::chromium_locale;

    #[test]
    fn a_system_language_is_the_locale_chromium_has_for_it() {
        for (system, locale) in [
            ("en-US", "en-US"),
            ("en-GB", "en-GB"),
            ("en-AU", "en-GB"),
            ("en-SE", "en-US"),
            ("de-DE", "de"),
            ("de-AT", "de"),
            ("es-ES", "es"),
            ("es-MX", "es-419"),
            ("pt-BR", "pt-BR"),
            ("pt-PT", "pt-PT"),
            ("zh-Hans-CN", "zh-CN"),
            ("zh-Hant-HK", "zh-TW"),
            ("ja-JP", "ja"),
            ("nn-NO", "nb"),
            ("xx-YY", "en-US"),
        ] {
            assert_eq!(chromium_locale(system), locale, "{system}");
        }
    }
}
