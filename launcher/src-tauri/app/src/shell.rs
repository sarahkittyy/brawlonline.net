//! What the page's bridge asks of the operating system directly (Electron's `shell`, and the
//! preload's own file checks): launcher/src/tauri/bridge/electron.ts.

use ppo_ipc::{IpcError, Registry};
use serde::Deserialize;

/// Endpoints that are this process's whatever `PPO_BACKEND` says: they act on the window itself,
/// which the old main process does not have.
pub fn owns(channel: &str) -> bool {
    WINDOW_CHANNELS.contains(&channel)
}

/// The launcher's endpoints that act on the window (main/setup.ts, main/app_scheme.ts).
const WINDOW_CHANNELS: &[&str] = &["takeLegacyLocalStorage"];

#[derive(Deserialize)]
struct PathArg {
    path: String,
}

#[derive(Deserialize)]
struct UrlArg {
    url: String,
}

pub fn register(registry: &mut Registry) {
    // main/app_scheme.ts LegacyLocalStorage: the preload asks this once per start, at app://launcher/,
    // for the localStorage a launcher before app:// kept at file://. Nothing to hand over here: the
    // web view's profile is new. What an Electron profile kept (PORT_NOTES.md "What the page
    // stores") is to be carried over through this same question.
    // TODO(port): the Electron profile's localStorage, at the first start of this launcher.
    registry.handle_sync("takeLegacyLocalStorage", || Ok(serde_json::Value::Null));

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
