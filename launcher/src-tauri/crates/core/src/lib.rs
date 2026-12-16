//! What every module of the launcher is given at start, as plain values: [`AppInfo`] (name,
//! version, folders) is made once at start and handed to each module, and [`Scope`] is a module's
//! named log.
//!
//! No Tauri and no async here: every crate of the launcher depends on this one.

pub mod log;

pub use log::Scope;

use std::path::PathBuf;

/// The three systems the launcher runs on. Their names on the page and in requests are Node's
/// `process.platform` names ([`Platform::node_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::Mac
        } else {
            Platform::Linux
        }
    }

    /// `process.platform`: "win32", "darwin" or "linux".
    pub fn node_name(self) -> &'static str {
        match self {
            Platform::Windows => "win32",
            Platform::Mac => "darwin",
            Platform::Linux => "linux",
        }
    }
}

/// `process.arch`: "x64" or "arm64".
pub fn node_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// The folders the launcher uses. The names in quotes are the page's names for them (as in
/// `app.getPath(name)`).
#[derive(Debug, Clone, Default)]
pub struct AppPaths {
    /// "userData": settings, sessions, the replay database.
    pub user_data: PathBuf,
    /// "appData": the folder userData is in by default (%APPDATA%, ~/Library/Application Support, ~/.config).
    pub app_data: PathBuf,
    /// "logs": where main.log is.
    pub logs: PathBuf,
    /// "temp": the system's temporary folder.
    pub temp: PathBuf,
    pub home: PathBuf,
    pub desktop: PathBuf,
    pub documents: PathBuf,
    pub downloads: PathBuf,
    pub videos: PathBuf,
    /// "exe": the launcher's own executable.
    pub exe: PathBuf,
    /// The resources folder of a packaged launcher (the folder with `assets`, `dolphin`, ...).
    pub resources: PathBuf,
    /// The working folder at start.
    pub cwd: PathBuf,
}

/// The launcher's name, version, locale, system and folders.
#[derive(Debug, Clone)]
pub struct AppInfo {
    /// The product name, with "-dev" when not packaged.
    pub name: String,
    /// The launcher's version.
    pub version: String,
    /// An installed launcher, not a development run.
    pub packaged: bool,
    /// The system's locale, e.g. "en-US".
    pub locale: String,
    pub platform: Platform,
    pub paths: AppPaths,
}

impl AppInfo {
    /// For tests: a development launcher whose every folder is under `root`.
    pub fn for_tests(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            name: "Brawl Online-dev".into(),
            version: "0.1.0".into(),
            packaged: false,
            locale: "en-US".into(),
            platform: Platform::current(),
            paths: AppPaths {
                user_data: root.join("userData"),
                app_data: root.clone(),
                logs: root.join("userData").join("logs"),
                temp: root.join("temp"),
                home: root.join("home"),
                desktop: root.join("home").join("Desktop"),
                documents: root.join("home").join("Documents"),
                downloads: root.join("home").join("Downloads"),
                videos: root.join("home").join("Videos"),
                exe: root.join("app").join("Brawl Online.exe"),
                resources: root.join("app").join("resources"),
                cwd: root.join("cwd"),
            },
        }
    }
}
