//! The launcher's menus (main/menu.ts `MenuBuilder` in the Electron launcher) and what their items do.
//!
//! Windows and Linux: File, View and Window in a menu bar that is hidden until Alt is pressed
//! (`autoHideMenuBar`); its accelerators work all the same. macOS: the application menu.

#[cfg(target_os = "macos")]
use crate::env::PRODUCT_NAME;
use crate::host::Host;
use anyhow::Result;
use serde_json::json;
use std::sync::Arc;
#[cfg(target_os = "macos")]
use tauri::menu::PredefinedMenuItem;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, Submenu};
use tauri::{AppHandle, Manager};

const LOG: ppo_core::Scope = ppo_core::Scope::new("");

/// What a menu item (or its accelerator) does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// File > Open (Ctrl+O; "Open Replay", Cmd+O): asks for a file and plays it as a replay.
    OpenReplay,
    /// File > Close (Ctrl+W).
    CloseWindow,
    /// View > Toggle Full Screen (F11; Ctrl+Cmd+F).
    ToggleFullScreen,
    /// View > Reload (Ctrl+R; Cmd+R). In development only.
    Reload,
    /// View > Toggle Developer Tools (Alt+Ctrl+I; Alt+Cmd+I). In development only.
    ToggleDevTools,
    /// Window > Always on Top for Streams (a checkbox).
    AlwaysOnTopForStreams,
    /// Brawl Online > Preferences (Cmd+,). macOS.
    Preferences,
    /// Brawl Online > Open App Settings Folder. macOS.
    OpenAppSettingsFolder,
    /// Brawl Online > Quit (Cmd+Q). macOS.
    Quit,
    /// Window > Brawl Online (Cmd+0): the window again after it was closed. macOS.
    ReopenWindow,
}

impl Action {
    const ALL: [Action; 10] = [
        Action::OpenReplay,
        Action::CloseWindow,
        Action::ToggleFullScreen,
        Action::Reload,
        Action::ToggleDevTools,
        Action::AlwaysOnTopForStreams,
        Action::Preferences,
        Action::OpenAppSettingsFolder,
        Action::Quit,
        Action::ReopenWindow,
    ];

    fn id(self) -> &'static str {
        match self {
            Action::OpenReplay => "file-open",
            Action::CloseWindow => "file-close",
            Action::ToggleFullScreen => "view-full-screen",
            Action::Reload => "view-reload",
            Action::ToggleDevTools => "view-developer-tools",
            Action::AlwaysOnTopForStreams => "window-always-on-top",
            Action::Preferences => "app-preferences",
            Action::OpenAppSettingsFolder => "app-settings-folder",
            Action::Quit => "app-quit",
            // menu.ts gives this one its id.
            Action::ReopenWindow => "macos-window-toggle",
        }
    }

    pub fn from_id(id: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|action| action.id() == id)
    }
}

/// A key press that is one of the menu's accelerators, for where the web view has the keyboard and
/// the menu never sees the key (Windows: webview_windows.rs). `key` is the virtual key's name:
/// a letter, "F11".
#[cfg_attr(not(windows), allow(dead_code))]
pub fn accelerator(development: bool, key: &str, control: bool, alt: bool, shift: bool) -> Option<Action> {
    match (key, control, alt, shift) {
        ("O", true, false, false) => Some(Action::OpenReplay),
        ("W", true, false, false) => Some(Action::CloseWindow),
        ("F11", false, false, false) => Some(Action::ToggleFullScreen),
        ("R", true, false, false) if development => Some(Action::Reload),
        ("I", true, true, false) if development => Some(Action::ToggleDevTools),
        // electron-debug, which main.ts loads in development: F12 and Ctrl+Shift+I open the
        // developer tools, F5 reloads.
        ("F12", false, false, false) | ("I", true, false, true) if development => Some(Action::ToggleDevTools),
        ("F5", false, false, false) if development => Some(Action::Reload),
        _ => None,
    }
}

/// The letters that open a menu with Alt held (the `&` of each label in `buildDefaultTemplate`).
#[cfg_attr(not(windows), allow(dead_code))]
pub const MNEMONICS: [char; 3] = ['F', 'V', 'W'];

fn item(app: &AppHandle, action: Action, label: &str, accelerator: Option<&str>) -> Result<MenuItem<tauri::Wry>> {
    Ok(MenuItem::with_id(app, action.id(), label, true, accelerator)?)
}

fn always_on_top(app: &AppHandle, host: &Host) -> Result<CheckMenuItem<tauri::Wry>> {
    Ok(CheckMenuItem::with_id(
        app,
        Action::AlwaysOnTopForStreams.id(),
        "Always on Top for Streams",
        true,
        host.browser_windows.is_always_on_top(),
        None::<&str>,
    )?)
}

/// `buildDefaultTemplate`: the menu bar of the main window on Windows and Linux.
#[cfg(not(target_os = "macos"))]
pub fn build(app: &AppHandle, host: &Arc<Host>) -> Result<Menu<tauri::Wry>> {
    let file = Submenu::with_items(
        app,
        "&File",
        true,
        &[
            &item(app, Action::OpenReplay, "&Open", Some("Ctrl+O"))?,
            &item(app, Action::CloseWindow, "&Close", Some("Ctrl+W"))?,
        ],
    )?;
    let full_screen = item(app, Action::ToggleFullScreen, "Toggle &Full Screen", Some("F11"))?;
    let view = if host.env.development {
        Submenu::with_items(
            app,
            "&View",
            true,
            &[
                &item(app, Action::Reload, "&Reload", Some("Ctrl+R"))?,
                &full_screen,
                &item(app, Action::ToggleDevTools, "Toggle &Developer Tools", Some("Alt+Ctrl+I"))?,
            ],
        )?
    } else {
        Submenu::with_items(app, "&View", true, &[&full_screen])?
    };
    let window = Submenu::with_items(app, "&Window", true, &[&always_on_top(app, host)?])?;
    Ok(Menu::with_items(app, &[&file, &view, &window])?)
}

/// `buildDarwinTemplate`: the application menu on macOS.
#[cfg(target_os = "macos")]
pub fn build(app: &AppHandle, host: &Arc<Host>) -> Result<Menu<tauri::Wry>> {
    let separator = || PredefinedMenuItem::separator(app);
    let about = Submenu::with_items(
        app,
        PRODUCT_NAME,
        true,
        &[
            &PredefinedMenuItem::about(app, Some(&format!("About {PRODUCT_NAME}")), None)?,
            &separator()?,
            &item(app, Action::Preferences, "Preferences", Some("Cmd+,"))?,
            &item(app, Action::OpenAppSettingsFolder, "Open App Settings Folder", None)?,
            &separator()?,
            &PredefinedMenuItem::services(app, Some("Services"))?,
            &separator()?,
            &PredefinedMenuItem::hide(app, Some(&format!("Hide {PRODUCT_NAME}")))?,
            &PredefinedMenuItem::hide_others(app, Some("Hide Others"))?,
            &PredefinedMenuItem::show_all(app, Some("Show All"))?,
            &separator()?,
            &item(app, Action::Quit, "Quit", Some("Cmd+Q"))?,
        ],
    )?;
    let file = Submenu::with_items(app, "File", true, &[&item(app, Action::OpenReplay, "Open Replay", Some("Cmd+O"))?])?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, Some("Undo"))?,
            &PredefinedMenuItem::redo(app, Some("Redo"))?,
            &separator()?,
            &PredefinedMenuItem::cut(app, Some("Cut"))?,
            &PredefinedMenuItem::copy(app, Some("Copy"))?,
            &PredefinedMenuItem::paste(app, Some("Paste"))?,
            &PredefinedMenuItem::select_all(app, Some("Select All"))?,
        ],
    )?;
    let full_screen = item(app, Action::ToggleFullScreen, "Toggle Full Screen", Some("Ctrl+Cmd+F"))?;
    let view = if host.env.development {
        Submenu::with_items(
            app,
            "View",
            true,
            &[
                &item(app, Action::Reload, "Reload", Some("Cmd+R"))?,
                &item(app, Action::ToggleDevTools, "Toggle Developer Tools", Some("Alt+Cmd+I"))?,
                &separator()?,
                &full_screen,
            ],
        )?
    } else {
        Submenu::with_items(app, "View", true, &[&full_screen])?
    };
    // Hidden and disabled until every window is closed (main.ts `window-all-closed`): Tauri's
    // items cannot be hidden, so it is added to the menu then and taken out when it is used.
    let window = Submenu::with_id_and_items(
        app,
        WINDOW_MENU,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, Some("Minimize"))?,
            &PredefinedMenuItem::close_window(app, Some("Close"))?,
            &separator()?,
            &PredefinedMenuItem::bring_all_to_front(app, Some("Bring All to Front"))?,
            &separator()?,
            &always_on_top(app, host)?,
        ],
    )?;
    // Slippi's Help menu only links its Discord server; there is no equivalent yet.
    Ok(Menu::with_items(app, &[&about, &file, &edit, &view, &window])?)
}

#[cfg(target_os = "macos")]
const WINDOW_MENU: &str = "window-menu";

/// macOS, every window closed: the Window menu gets the item that opens the window again
/// (main.ts `window-all-closed`: `macos-window-toggle` made visible and enabled).
#[cfg(target_os = "macos")]
pub fn offer_window_again(app: &AppHandle, offered: bool) {
    let Some(menu) = app.menu() else { return };
    let Some(window) = menu.get(WINDOW_MENU).and_then(|item| item.as_submenu().cloned()) else { return };
    let existing = window.get(Action::ReopenWindow.id());
    match (offered, existing) {
        (true, None) => {
            if let Ok(again) = item(app, Action::ReopenWindow, PRODUCT_NAME, Some("Cmd+0")) {
                let _ = window.append(&again);
            }
        }
        (false, Some(existing)) => {
            let _ = window.remove(&existing);
        }
        _ => {}
    }
}

/// Does what a menu item does. From the menu, or from its accelerator's key.
pub fn run(app: &AppHandle, host: &Arc<Host>, action: Action) {
    let main = crate::window::main_window(app);
    match action {
        Action::OpenReplay => {
            // `dialog.showOpenDialog({ properties: ["openFile"] })`, then main.ts `playReplayAndShowStats`.
            let host = host.clone();
            tauri::async_runtime::spawn(async move {
                let options = crate::dialog::OpenDialogOptions { properties: vec!["openFile".into()], ..Default::default() };
                let answer = crate::dialog::show_open_dialog(options).await;
                if let Some(file) = answer.file_paths.first().filter(|_| !answer.canceled) {
                    // menu.ts leaves the promise to itself: a failure is electron-log's "Unhandled rejection".
                    if let Err(err) = host.open_replay_file(file).await {
                        LOG.error(err.as_unhandled_rejection());
                    }
                }
            });
        }
        Action::CloseWindow => {
            if let Some(main) = main {
                let _ = main.close();
            }
        }
        Action::ToggleFullScreen => {
            if let Some(main) = main {
                let _ = main.set_fullscreen(!main.is_fullscreen().unwrap_or(false));
            }
        }
        Action::Reload => {
            if let Some(main) = main {
                let _ = main.reload();
            }
        }
        Action::ToggleDevTools => {
            if let Some(main) = main {
                if main.is_devtools_open() {
                    main.close_devtools();
                } else {
                    main.open_devtools();
                }
            }
        }
        Action::AlwaysOnTopForStreams => {
            // The menu has already ticked or cleared the item: follow it (and tick it for a key).
            let item = main
                .as_ref()
                .and_then(|main| main.menu())
                .or_else(|| app.menu())
                .and_then(|menu| find_check_item(&menu, Action::AlwaysOnTopForStreams.id()));
            let checked = item.and_then(|item| item.is_checked().ok()).unwrap_or(!host.browser_windows.is_always_on_top());
            host.browser_windows.set_always_on_top(app, checked);
        }
        Action::Preferences => {
            // main.ts `openPreferences`: the window again if it was closed, then the page's Settings
            // (told at once, as in the original: a page that is still loading does not hear it).
            crate::window::reopen_main();
            host.deliver("openSettingsModal", &[json!({})]);
        }
        Action::OpenAppSettingsFolder => {
            // `shell.openPath(app.getPath("userData"))`
            let _ = open::that_detached(&host.env.user_data_dir);
        }
        Action::Quit => crate::quit(app, host),
        Action::ReopenWindow => {
            #[cfg(target_os = "macos")]
            offer_window_again(app, false);
            crate::window::reopen_main();
        }
    }
}

fn find_check_item(menu: &Menu<tauri::Wry>, id: &str) -> Option<CheckMenuItem<tauri::Wry>> {
    for kind in menu.items().ok()? {
        if let Some(submenu) = kind.as_submenu() {
            if let Some(found) = submenu.get(id).and_then(|item| item.as_check_menuitem().cloned()) {
                return Some(found);
            }
        }
    }
    None
}

/// main.ts `waitForMainWindow`: until the window's page has loaded, for 20 s at most; a wait of
/// 10 s or more counts as failed even when the page did load.
pub async fn wait_for_main_window() -> Result<(), &'static str> {
    let mut tries = 0;
    while !crate::window::did_finish_load() && tries < 200 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        tries += 1;
    }
    if tries >= 100 {
        return Err("Timed out waiting for mainWindow to exist.");
    }
    LOG.info(format!("Found mainWindow after {tries} tries."));
    Ok(())
}

/// The handler of every menu item of the app's.
pub fn on_menu_event(app: &AppHandle, id: &str) {
    let host = app.state::<Arc<Host>>().inner().clone();
    if let Some(action) = Action::from_id(id) {
        run(app, &host, action);
    } else {
        host.browser_windows.on_menu_event(app, id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_has_its_own_id() {
        for action in Action::ALL {
            assert_eq!(Action::from_id(action.id()), Some(action));
        }
        assert_eq!(Action::from_id("nothing"), None);
    }

    #[test]
    fn the_menus_accelerators_are_menu_tss() {
        let key = |development, key, control, alt, shift| accelerator(development, key, control, alt, shift);
        assert_eq!(key(false, "O", true, false, false), Some(Action::OpenReplay));
        assert_eq!(key(false, "W", true, false, false), Some(Action::CloseWindow));
        assert_eq!(key(false, "F11", false, false, false), Some(Action::ToggleFullScreen));
        // Reload and the developer tools exist in development only.
        for (name, control, alt, shift) in [("R", true, false, false), ("I", true, true, false), ("F12", false, false, false), ("F5", false, false, false), ("I", true, false, true)] {
            assert_eq!(key(false, name, control, alt, shift), None, "{name}");
            assert!(key(true, name, control, alt, shift).is_some(), "{name}");
        }
        // With another modifier held it is another key.
        assert_eq!(key(false, "O", true, false, true), None);
        assert_eq!(key(false, "W", true, true, false), None);
        assert_eq!(key(false, "F11", true, false, false), None);
        assert_eq!(key(false, "P", true, false, false), None);
    }
}
