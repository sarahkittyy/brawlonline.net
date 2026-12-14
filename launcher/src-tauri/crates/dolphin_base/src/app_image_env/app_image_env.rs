//! launcher/src/dolphin/app_image_env/app_image_env.ts
//!
//! When the Slippi Launcher is packaged as an AppImage, the AppImage runtime and AppRun
//! script set environment variables (APPDIR, APPIMAGE, LD_LIBRARY_PATH, QT_PLUGIN_PATH,
//! etc.) that point into the launcher's temporary FUSE mount at /tmp/.mount_SlippiXXX/.
//!
//! When the launcher spawns a Dolphin AppImage as a child process, these env vars leak
//! into Dolphin's environment. Dolphin then resolves libraries, Qt plugins, and icons
//! from the launcher's mount point instead of its own, causing two distinct problems:
//!
//!   1. Slow file picker — Dolphin's Qt file dialog searches thousands of nonexistent
//!      icon paths under the launcher's mount, making it extremely slow to open.
//!   2. Mainline fails to launch — QT_PLUGIN_PATH pointing to the launcher's Qt
//!      plugins can prevent Dolphin from finding its bundled xcb platform plugin.
//!
//! This module cleans the inherited environment before spawning Dolphin by:
//!   - Deleting single-value AppImage vars (APPDIR, APPIMAGE, etc.)
//!   - Filtering out AppImage mount path segments from colon-separated path vars
//!     (LD_LIBRARY_PATH, QT_PLUGIN_PATH, PATH, etc.) while preserving user-set values.
//!
//! The ideal root fix would be for the AppImage ecosystem to stop using environment
//! variables for library/plugin discovery (using patchelf rpath or ld-linux
//! --library-path instead), but that change has been stalled upstream since 2017.
//! In the meantime, this sanitization is the pragmatic fix on the launcher side.
//!
//! Steam's overlay: Steam starts a non-Steam game with gameoverlayrenderer.so in
//! LD_PRELOAD, which crashes Electron's sandboxed zygote in the AppImage. The AppImage's
//! launcher binary is a wrapper (.erb/scripts/linux-steam-wrapper.js) that takes the
//! overlay out and saves the original LD_PRELOAD in PPO_STEAM_LD_PRELOAD; Dolphin gets
//! that value back, so it has the Steam overlay as a Steam game does.

use ppo_core::Platform;

const APP_IMAGE_ENV_VARS: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];

pub const STEAM_LD_PRELOAD_VAR: &str = "PPO_STEAM_LD_PRELOAD";

const APP_IMAGE_PATH_VARS: [&str; 6] =
    ["LD_LIBRARY_PATH", "QT_PLUGIN_PATH", "QT_QPA_PLATFORM_PLUGIN_PATH", "QML2_IMPORT_PATH", "PATH", "XDG_DATA_DIRS"];

fn is_app_image_path(segment: &str, app_dir: &str) -> bool {
    if !app_dir.is_empty() && segment.contains(app_dir) {
        return true;
    }
    segment.contains("/tmp/.mount_")
}

fn filter_path_var(val: &str, app_dir: &str) -> Option<String> {
    if val.is_empty() {
        return Some(String::new());
    }
    let filtered: Vec<&str> = val.split(':').filter(|part| !is_app_image_path(part, app_dir)).collect();
    (!filtered.is_empty()).then(|| filtered.join(":"))
}

/// A process's environment as Node has it (`process.env`): the variables in their order.
pub type Env = Vec<(String, String)>;

/// This process's environment (`process.env`): on Windows without the hidden names (`=C:` and the
/// like) that the system's block holds and Node's `process.env` leaves out (ppo-common's).
pub fn process_env() -> Env {
    ppo_common::node_spawn::process_env()
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn process_env_leaves_out_the_hidden_names() {
        // The block of a process started from a console has `=C:`-like names; std's list gives them.
        let hidden = std::env::vars_os().filter(|(k, _)| k.to_string_lossy().starts_with('=')).count();
        let env = super::process_env();
        assert!(env.iter().all(|(k, _)| !k.starts_with('=')));
        assert_eq!(env.len() + hidden, std::env::vars_os().count());
    }
}

/// The environment to start Dolphin with: this process's, without what the launcher's AppImage put in it.
pub fn sanitize_app_image_env() -> Env {
    sanitize_app_image_env_of(Platform::current(), process_env())
}

/// `sanitizeAppImageEnv` for a platform (`process.platform`) and an environment (`process.env`).
pub fn sanitize_app_image_env_of(platform: Platform, process_env: Env) -> Env {
    if platform != Platform::Linux {
        return process_env;
    }

    let app_dir = process_env.iter().find(|(key, _)| key == "APPDIR").map(|(_, value)| value.clone()).unwrap_or_default();
    let mut env: Env = process_env.into_iter().filter(|(key, _)| !APP_IMAGE_ENV_VARS.contains(&key.as_str())).collect();

    for var_name in APP_IMAGE_PATH_VARS {
        if let Some(at) = env.iter().position(|(key, _)| key == var_name) {
            match filter_path_var(&env[at].1, &app_dir) {
                Some(cleaned) => env[at].1 = cleaned,
                None => {
                    env.remove(at);
                }
            }
        }
    }

    let steam_preload = env.iter().position(|(key, _)| key == STEAM_LD_PRELOAD_VAR).map(|at| env.remove(at).1);
    if let Some(steam_preload) = steam_preload.filter(|value| !value.is_empty()) {
        match env.iter_mut().find(|(key, _)| key == "LD_PRELOAD") {
            Some(entry) => entry.1 = steam_preload,
            None => env.push(("LD_PRELOAD".to_string(), steam_preload)),
        }
    }

    env
}
