//! Where the launcher's files are, for this run.

use std::path::PathBuf;

/// How calls from the page are answered while the port is under way (`PPO_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Rust where the endpoint is ported, the old main process for the rest. The default.
    Mixed,
    /// The old main process for everything it has; Rust only for what belongs to the window.
    Node,
    /// Rust alone: the old main process is not started, an endpoint that is not ported fails.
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
    /// Electron's `userData`: settings, sessions, the replay database, logs.
    pub user_data_dir: PathBuf,
    /// The extracted game assets the page shows as game-asset://cache/ (game_assets/setup.ts cacheRoot).
    pub asset_cache_root: PathBuf,
    /// `--remote-debugging-port` for the page (PPO_REMOTE_DEBUGGING_PORT), for end-to-end tests.
    pub remote_debugging_port: Option<u16>,
    /// main.ts `isDevelopment`: NODE_ENV=development or DEBUG_PROD=true (see `read` for when they
    /// are read). Developer tools, the
    /// "Inspect element" menu, Reload in the View menu, no minimum window size.
    pub development: bool,
    /// START_MINIMIZED (any value): the window starts minimized instead of shown.
    pub start_minimized: bool,
    /// Electron's `app.isPackaged`: an installed launcher, not a run from the checkout.
    // TODO(port): from ppo-platform (AppInfo). No installer builds this yet.
    pub packaged: bool,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// Electron's `app.getPath("appData")`.
fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        env_path("APPDATA").unwrap_or_else(|| PathBuf::from("."))
    }
    #[cfg(target_os = "macos")]
    {
        env_path("HOME").unwrap_or_else(|| PathBuf::from(".")).join("Library").join("Application Support")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        env_path("XDG_CONFIG_HOME").unwrap_or_else(|| env_path("HOME").unwrap_or_else(|| PathBuf::from(".")).join(".config"))
    }
}

impl AppEnv {
    pub fn read() -> Self {
        let launcher_dir = env_path("PPO_LAUNCHER_DIR")
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")));
        let launcher_dir = std::path::absolute(&launcher_dir).unwrap_or(launcher_dir);
        let dist = launcher_dir.join("release").join("app").join("dist");
        // Its own profile while it is being built: neither the installed launcher's nor the Electron
        // development one's ("Brawl Online-dev").
        let user_data_dir = env_path("PPO_USER_DATA_DIR").unwrap_or_else(|| app_data_dir().join("Brawl Online-tauri-dev"));
        let user_data_dir = std::path::absolute(&user_data_dir).unwrap_or(user_data_dir);
        let asset_cache_root = env_path("PPO_ASSET_CACHE").unwrap_or_else(|| user_data_dir.join("game-assets"));
        let electron_dist = launcher_dir.join("node_modules").join("electron").join("dist");
        let electron = if cfg!(windows) {
            electron_dist.join("electron.exe")
        } else if cfg!(target_os = "macos") {
            electron_dist.join("Electron.app").join("Contents").join("MacOS").join("Electron")
        } else {
            electron_dist.join("electron")
        };
        let backend = match std::env::var("PPO_BACKEND").unwrap_or_default().as_str() {
            "node" => Backend::Node,
            "rust" => Backend::Rust,
            _ => Backend::Mixed,
        };
        // The Electron launcher's build writes NODE_ENV, DEBUG_PROD and START_MINIMIZED into its
        // code as they are when it is built (.erb/configs/webpack.config.main.prod.ts
        // EnvironmentPlugin): an installed launcher does not read them from the player's
        // environment, and its release build has none of them set. So here: a packaged build has
        // what it was built with, a run from the checkout reads them as `npm start` does.
        let packaged = false;
        let setting = |at_run: &str, at_build: Option<&'static str>| {
            if packaged {
                at_build.map(str::to_string)
            } else {
                std::env::var(at_run).ok()
            }
        };
        let development = setting("NODE_ENV", option_env!("NODE_ENV")).as_deref() == Some("development")
            || setting("DEBUG_PROD", option_env!("DEBUG_PROD")).as_deref() == Some("true");
        let start_minimized = setting("START_MINIMIZED", option_env!("START_MINIMIZED")).is_some_and(|v| !v.is_empty());
        Self {
            backend,
            renderer_dir: dist.join("renderer"),
            bridge_script: dist.join("tauri").join("bridge.js"),
            sidecar_dir: dist.join("sidecar"),
            electron,
            launcher_dir,
            user_data_dir,
            asset_cache_root,
            remote_debugging_port: std::env::var("PPO_REMOTE_DEBUGGING_PORT").ok().and_then(|v| v.parse().ok()),
            development,
            start_minimized,
            packaged,
        }
    }

    /// Electron's `app.getName()`: the product's name, with "-dev" when run from the checkout
    /// (main.ts `app.setName`). It is the window's title and part of the page's user agent.
    // TODO(port): from ppo-platform (AppInfo).
    pub fn app_name(&self) -> String {
        if self.packaged {
            PRODUCT_NAME.to_string()
        } else {
            format!("{PRODUCT_NAME}-dev")
        }
    }
}

/// common/product.ts PRODUCT_NAME.
pub const PRODUCT_NAME: &str = "Brawl Online";
