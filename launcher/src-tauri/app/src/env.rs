//! Where the launcher's files are, for this run.

use std::path::PathBuf;

/// How calls from the page are answered (`PPO_BACKEND`). `Rust` is the default; the other two start
/// the old main process (the sidecar) beside this one, as a tool for comparing the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// `PPO_BACKEND=mixed`: the modules are the old main process's (this process sets none up), and
    /// the channels this process registers itself (the window's, `takeBrawlLinks`, electron-log's)
    /// are answered here.
    Mixed,
    /// `PPO_BACKEND=node`: the old main process for everything it has; Rust only for what belongs
    /// to the window.
    Node,
    /// Rust alone, the default: the old main process is not started.
    Rust,
}

#[derive(Debug, Clone)]
pub struct AppEnv {
    pub backend: Backend,
    /// The `launcher` folder of the checkout (a development run).
    pub launcher_dir: PathBuf,
    /// The page: dist/renderer.
    pub renderer_dir: PathBuf,
    /// The page bridge: dist/tauri/bridge.js.
    pub bridge_script: PathBuf,
    /// The windowless Electron main process: dist/sidecar, and the Electron that runs it.
    pub sidecar_dir: PathBuf,
    pub electron: PathBuf,
    /// util.ts `getAssetPath()`: the window's icons. The checkout's `assets`, or the install's
    /// `resources\assets` (electron-builder.json's extraResources) in a build for the installer.
    pub assets_dir: PathBuf,
    /// Electron's `userData`: settings, sessions, the replay database, logs.
    pub user_data_dir: PathBuf,
    /// The extracted game assets the page shows as game-asset://cache/ (game_assets/setup.ts cacheRoot).
    pub asset_cache_root: PathBuf,
    /// `--remote-debugging-port` for the page: PPO_REMOTE_DEBUGGING_PORT in test mode, else 9222 in
    /// development (main.ts).
    pub remote_debugging_port: Option<u16>,
    /// main.ts `isDevelopment`: NODE_ENV=development or DEBUG_PROD=true (see `read` for when they
    /// are read). Developer tools, the
    /// "Inspect element" menu, Reload in the View menu, no minimum window size.
    pub development: bool,
    /// START_MINIMIZED (any value): the window starts minimized instead of shown.
    pub start_minimized: bool,
    /// Electron's `app.isPackaged`: an installed launcher, not a run from the checkout (`is_packaged`).
    pub packaged: bool,
    /// Electron's `app.getName()`.
    app_name: String,
    /// common/test_mode.ts `active`: an unpackaged run, or PPO_TEST_MODE=1.
    pub test_mode: bool,
    /// electron-log's file level as main.ts sets it ("info" in development and test mode, else "warn").
    pub file_log_level: &'static str,
    /// Electron's `app.getPath("exe")`.
    pub exe: PathBuf,
    /// Electron's `app` as the modules read it (folders, locale, platform), from main.ts's first steps.
    pub app_info: ppo_core::AppInfo,
    /// `process.env.NODE_ENV === "production"` (see `development_settings` for when it is read).
    pub node_env_production: bool,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Electron's `app.isPackaged`: an installed launcher, not a run from the checkout. Electron tells
/// by its program's name ("electron" when run from a checkout); here the build says it
/// (`PPO_PACKAGED=1` when the installer's build is made: work package 23). A build that is not one
/// can be told to behave as one (`PPO_PRETEND_PACKAGED=1`), to try what only an installed launcher
/// does: the single instance lock, the profile folder's name.
pub fn is_packaged() -> bool {
    is_packaged_build() || std::env::var("PPO_PRETEND_PACKAGED").as_deref() == Ok("1")
}

/// A build made for the installer (`PPO_PACKAGED=1` at build time: packaging/win/package.mjs). It
/// runs from an install folder with no checkout and no Electron beside it: the page and its bridge
/// are in `resources\dist`, the icons in `resources\assets`, and the old main process (the sidecar)
/// is not shipped, so every call is answered in Rust whatever `PPO_BACKEND` says. A build that only
/// pretends (`PPO_PRETEND_PACKAGED=1`) keeps the checkout's files and the chosen backend.
pub fn is_packaged_build() -> bool {
    option_env!("PPO_PACKAGED") == Some("1")
}

/// What the Electron launcher's build wrote into its code as it was when built
/// (.erb/configs/webpack.config.main.prod.ts EnvironmentPlugin): NODE_ENV, DEBUG_PROD and
/// START_MINIMIZED. An installed launcher does not read them from the player's environment, and
/// its release build has none of them set. So here: a packaged build has what it was built with,
/// a run from the checkout reads them as `npm start` does.
fn build_setting(packaged: bool, at_run: &str, at_build: Option<&'static str>) -> Option<String> {
    if packaged {
        at_build.map(str::to_string)
    } else {
        std::env::var(at_run).ok()
    }
}

/// `process.env.NODE_ENV === "development"` and `process.env.DEBUG_PROD === "true"`, for
/// `ppo_platform::startup::StartInput`.
pub fn development_settings(packaged: bool) -> (bool, bool) {
    (
        build_setting(packaged, "NODE_ENV", option_env!("NODE_ENV")).as_deref() == Some("development"),
        build_setting(packaged, "DEBUG_PROD", option_env!("DEBUG_PROD")).as_deref() == Some("true"),
    )
}

/// `PPO_BACKEND`, which is asked for before the rest is known: `Rust` unless it says `node` or
/// `mixed`. Always `Rust` in a build made for the installer (`is_packaged_build`): it has no
/// sidecar to fall back on.
pub fn backend() -> Backend {
    backend_of(is_packaged_build(), std::env::var("PPO_BACKEND").ok().as_deref())
}

fn backend_of(packaged_build: bool, asked: Option<&str>) -> Backend {
    if packaged_build {
        return Backend::Rust;
    }
    match asked {
        Some("node") => Backend::Node,
        Some("mixed") => Backend::Mixed,
        _ => Backend::Rust,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_is_the_default_backend() {
        assert_eq!(backend_of(false, None), Backend::Rust);
        assert_eq!(backend_of(false, Some("")), Backend::Rust);
        assert_eq!(backend_of(false, Some("rust")), Backend::Rust);
        assert_eq!(backend_of(false, Some("something")), Backend::Rust);
        assert_eq!(backend_of(false, Some("node")), Backend::Node);
        assert_eq!(backend_of(false, Some("mixed")), Backend::Mixed);
        assert_eq!(backend_of(true, Some("node")), Backend::Rust);
        assert_eq!(backend_of(true, Some("mixed")), Backend::Rust);
    }
}

impl AppEnv {
    /// `prepared`: what main.ts's first steps worked out (`ppo_platform::startup`): who the app is,
    /// its profile folder, test mode.
    pub fn read(prepared: &ppo_platform::startup::Prepared) -> Self {
        let launcher_dir = env_path("PPO_LAUNCHER_DIR")
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")));
        let launcher_dir = std::path::absolute(&launcher_dir).unwrap_or(launcher_dir);
        let (dist, assets_dir) = if is_packaged_build() {
            let resources = &prepared.app.paths.resources;
            (resources.join("dist"), resources.join("assets"))
        } else {
            (launcher_dir.join("release").join("app").join("dist"), launcher_dir.join("assets"))
        };
        let user_data_dir = prepared.app.paths.user_data.clone();
        let asset_cache_root = env_path("PPO_ASSET_CACHE").unwrap_or_else(|| user_data_dir.join("game-assets"));
        let electron_dist = launcher_dir.join("node_modules").join("electron").join("dist");
        let electron = if cfg!(windows) {
            electron_dist.join("electron.exe")
        } else if cfg!(target_os = "macos") {
            electron_dist.join("Electron.app").join("Contents").join("MacOS").join("Electron")
        } else {
            electron_dist.join("electron")
        };
        let packaged = prepared.app.packaged;
        let start_minimized = build_setting(packaged, "START_MINIMIZED", option_env!("START_MINIMIZED")).is_some_and(|v| !v.is_empty());
        Self {
            backend: backend(),
            renderer_dir: dist.join("renderer"),
            bridge_script: dist.join("tauri").join("bridge.js"),
            sidecar_dir: dist.join("sidecar"),
            assets_dir,
            electron,
            launcher_dir,
            user_data_dir,
            asset_cache_root,
            remote_debugging_port: prepared.remote_debugging_port,
            development: prepared.is_development,
            start_minimized,
            packaged,
            app_name: prepared.app.name.clone(),
            test_mode: prepared.test_mode.active,
            file_log_level: prepared.log_file_level.name(),
            exe: prepared.app.paths.exe.clone(),
            app_info: prepared.app.clone(),
            node_env_production: build_setting(packaged, "NODE_ENV", option_env!("NODE_ENV")).as_deref() == Some("production"),
        }
    }

    /// Electron's `app.getName()`: the product's name, with "-dev" when run from the checkout
    /// (main.ts `app.setName`). It is the window's title and part of the page's user agent.
    pub fn app_name(&self) -> String {
        self.app_name.clone()
    }
}

/// common/product.ts PRODUCT_NAME.
#[cfg(target_os = "macos")]
pub const PRODUCT_NAME: &str = "Brawl Online";
