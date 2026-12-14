//! What the page's bridge asks of the operating system directly (Electron's `shell`, and the
//! preload's own file checks): launcher/src/tauri/bridge/electron.ts.

use ppo_ipc::{IpcError, Registry};
use serde::Deserialize;

/// Endpoints that are this process's whatever `PPO_BACKEND` says: they act on the window itself,
/// which the old main process does not have.
pub fn owns(channel: &str) -> bool {
    WINDOW_CHANNELS.contains(&channel)
}

/// The launcher's endpoints that act on the window (main/setup.ts, main/app_scheme.ts), and main.ts's own
/// (`takeBrawlLinks`: the links arrive in this process).
const WINDOW_CHANNELS: &[&str] = &["takeLegacyLocalStorage", "showOpenDialog", "openInNewBrowserWindow", "onDragStart", "takeBrawlLinks"];

#[derive(Deserialize)]
struct PathArg {
    path: String,
}

#[derive(Deserialize)]
struct UrlArg {
    url: String,
}

/// utils/ipc.ts SuccessPayload.
#[derive(serde::Serialize)]
struct Success {
    success: bool,
}

pub fn register(registry: &mut Registry) {
    // main/app_scheme.ts LegacyLocalStorage: the preload asks this once per start, at app://launcher/,
    // for the localStorage to write into its empty storage: the Electron profile's at this web view
    // profile's first start, and a launcher before app://'s file:// one (legacy_storage.rs).
    registry.handle_sync("takeLegacyLocalStorage", || {
        Ok(match crate::window::app() {
            Some((_, host)) => crate::legacy_storage::take(&host.env.user_data_dir),
            None => serde_json::Value::Null,
        })
    });

    // main/setup.ts `ipc_showOpenDialog`: Electron's OpenDialogOptions in, `{ canceled, filePaths }` out.
    registry.handle("showOpenDialog", |options: crate::dialog::OpenDialogOptions| async move {
        Ok(crate::dialog::show_open_dialog(options).await)
    });
    // main/setup.ts `ipc_openInNewBrowserWindow`.
    registry.handle("openInNewBrowserWindow", |arg: UrlArg| async move {
        let Some((app, host)) = crate::window::app() else {
            return Err(IpcError::new("Error: the launcher has not started"));
        };
        host.browser_windows.open(app, host, arg.url).await.map_err(IpcError::new)?;
        Ok(Success { success: true })
    });
    // main/setup.ts `ipcMain.on("onDragStart", (event, files) => event.sender.startDrag({ files, icon }))`:
    // the files leave the window as a drag of files, which another program takes as dropped files.
    registry.on_send("onDragStart", |args| {
        let files: Vec<String> = args.first().and_then(|list| serde_json::from_value(list.clone()).ok()).unwrap_or_default();
        if let Some((app, _)) = crate::window::app() {
            crate::file_drag::start(app, files);
        }
    });
    // The bridge's own: Ctrl with the mouse wheel over the page (Electron's `zoom-changed`;
    // launcher/src/tauri/bridge/zoom_wheel.ts). `true` is towards bigger.
    registry.on_send("ppo:zoomWheel", |args| {
        if let Some(zoom_in) = args.first().and_then(|v| v.as_bool()) {
            if crate::window::control_is_held() {
                crate::window::zoom_wheel(zoom_in);
            }
        }
    });

    // The bridge's own (launcher/src/tauri/bridge/like_electron.ts): the window's rectangle as
    // Chromium gives it to the page (`screenX`, `outerWidth`...), a key the page left alone that may
    // be a menu's accelerator, and the page's first paint with something in it (`ready-to-show`).
    registry.handle_sync("ppo:windowRect", || Ok(crate::window::main_window_rect().map_or(serde_json::Value::Null, |rect| serde_json::json!(rect))));
    registry.on_send("ppo:menuKey", |args| {
        if let Some(key) = args.first().and_then(|key| serde_json::from_value::<crate::menu::PageKey>(key.clone()).ok()) {
            crate::window::menu_key(key);
        }
    });
    registry.on_send("ppo:firstPaint", |_| crate::window::first_paint());

    // The bridge's own: a File on its way to the web view (dropped_files.rs). The call itself does nothing.
    registry.on_send(crate::dropped_files::POSTED_CHANNEL, |_| {});

    registry.handle("ppo:fs.pathExists", |arg: PathArg| async move {
        Ok(tokio::fs::metadata(&arg.path).await.is_ok())
    });
    // Electron's shell.openPath resolves to "" when the path opened, else to the failure's text.
    registry.handle("ppo:shell.openPath", |arg: PathArg| async move {
        Ok(match open::that_detached(&arg.path) {
            Ok(()) => String::new(),
            Err(err) => err.to_string(),
        })
    });
    registry.handle("ppo:shell.openExternal", |arg: UrlArg| async move {
        open::that_detached(&arg.url).map_err(|err| IpcError::new(err.to_string()))
    });
    registry.handle("ppo:shell.showItemInFolder", |arg: PathArg| async move {
        show_item_in_folder(&arg.path);
        Ok(())
    });
}

fn show_item_in_folder(path: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{path}")).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let folder = std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let _ = open::that_detached(folder);
    }
}
