//! Where the Dolphin executable, the plugin, the netplay folder and the launcher's
//! folders inside it are.
//!
//! `platform` only chooses names: the paths are joined by the system's own
//! rules (`path.join`), whatever platform is asked about.

use ppo_core::Platform;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::types::DolphinLaunchType;

/// Dolphin's binary name inside a build folder (`Binaries/`), per OS.
pub fn dolphin_executable_name(platform: Platform) -> String {
    match platform {
        Platform::Windows => "Dolphin.exe".to_owned(),
        Platform::Mac => node_path::join(&["Dolphin.app", "Contents", "MacOS", "Dolphin"]),
        Platform::Linux => "project-plus-dolphin".to_owned(),
    }
}

/// The executable inside the Dolphin bundle the launcher ships and installs into the netplay
/// folder (see bundled_dolphin). On Linux the bundle is an AppDir-style tree
/// (`usr/bin`, `usr/lib`) made by linuxdeploy, with `Sys` next to the binary.
pub fn installed_dolphin_executable(platform: Platform) -> String {
    if platform == Platform::Linux {
        node_path::join(&["usr", "bin", &dolphin_executable_name(platform)])
    } else {
        dolphin_executable_name(platform)
    }
}

/// What the paths are worked out from: the platform, the environment and the launcher's folders.
#[derive(Clone, Copy)]
pub struct DolphinPathEnv<'a> {
    /// `process.env`: a variable's value, `None` when it is not set.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub is_development: bool,
    /// The launcher repository (process.cwd() when running `npm start`).
    pub dev_repo_root: &'a str,
    /// The netplay folder (`netplayFolder`).
    pub netplay_folder: &'a str,
    /// `None`: this system's.
    pub platform: Option<Platform>,
}

/// `process.env` as [`DolphinPathEnv::env`] reads it.
pub fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// A variable's value trimmed, when it is set to more than white space.
fn from_env(env: &dyn Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    let value = env(name)?;
    let trimmed = ppo_common::js::trim(&value);
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Folder name under userData for a launch type, as in Slippi (`netplay`, `playback`).
pub fn launch_type_folder(launch_type: DolphinLaunchType) -> &'static str {
    if launch_type == DolphinLaunchType::Netplay {
        "netplay"
    } else {
        "playback"
    }
}

/// Default Dolphin executable when none is configured in Settings:
///
/// 1. `PPO_DOLPHIN_PATH` if set.
/// 2. Development: our Dolphin fork's build next to the launcher repo,
///    `<repo>/../dolphin/build/release/x64/Binaries/Dolphin.exe`
///    (D:\code\pm_rollback\dolphin\build\release\x64\Binaries\Dolphin.exe on the dev machine).
/// 3. Otherwise the bundled build the launcher installs into the netplay folder (Slippi's layout).
///
/// The playback Dolphin defaults to the netplay one: we ship a single build.
pub fn default_dolphin_executable(_launch_type: DolphinLaunchType, ctx: &DolphinPathEnv<'_>) -> String {
    let platform = ctx.platform.unwrap_or_else(Platform::current);
    if let Some(from_env) = from_env(ctx.env, "PPO_DOLPHIN_PATH") {
        return from_env;
    }
    let installed_in_netplay = node_path::join(&[ctx.netplay_folder, &installed_dolphin_executable(platform)]);
    if ctx.is_development {
        let binaries = if platform == Platform::Windows {
            node_path::join(&["build", "release", "x64", "Binaries"])
        } else {
            node_path::join(&["build", "Binaries"])
        };
        let dev_path = node_path::resolve(&[ctx.dev_repo_root, "..", "dolphin", &binaries, &dolphin_executable_name(platform)]);
        if std::path::Path::new(&dev_path).is_file() {
            return dev_path;
        }
        if std::path::Path::new(&installed_in_netplay).is_file() {
            return installed_in_netplay;
        }
        #[cfg(windows)]
        {
            if let Some(appdata) = from_env(ctx.env, "APPDATA") {
                let prod_netplay = node_path::join(&[&appdata, "Brawl Online", "netplay", &installed_dolphin_executable(platform)]);
                if std::path::Path::new(&prod_netplay).is_file() {
                    return prod_netplay;
                }
            }
            if let Some(program_files) = from_env(ctx.env, "ProgramFiles") {
                let installed_resources = node_path::join(&[&program_files, "Brawl Online", "resources", "dolphin", &dolphin_executable_name(platform)]);
                if std::path::Path::new(&installed_resources).is_file() {
                    return installed_resources;
                }
            }
        }
        return dev_path;
    }
    installed_in_netplay
}

/// Development and tests only: a Dolphin User folder to seed a new User folder from (P+'s
/// `Launcher/` DOLs, `Wii/sd.raw`, ...), `PPO_DOLPHIN_USER_TEMPLATE`, or in development
/// `<repo>/../run/template-user`. Otherwise the launcher downloads P+'s files from P+'s official
/// release (pplus_release).
pub fn default_user_template(ctx: &DolphinPathEnv<'_>) -> Option<String> {
    if let Some(from_env) = from_env(ctx.env, "PPO_DOLPHIN_USER_TEMPLATE") {
        return Some(from_env);
    }
    if ctx.is_development {
        return Some(node_path::resolve(&[ctx.dev_repo_root, "..", "run", "template-user"]));
    }
    None
}

/// Our game plugin's file name on a card; P+'s Syriinge loads every `/Project+/pf/plugins/*.rel`
/// (and the plugin's loader reads itself again by this name, whichever variant it is).
pub const PLUGIN_FILE_NAME: &str = "PPOnline.rel";
/// Where the plugin goes on the P+ SD card (see docs/game-code.md section 2).
pub const PLUGIN_SD_PATH: &str = "/Project+/pf/plugins/PPOnline.rel";

/// Where the game plugin is, with its manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginLocation {
    /// The plugin binary.
    pub binary: String,
    /// A manifest shipped with it (`{"file", "size", "sha256"}`) that the binary must match, or
    /// `None` where none is expected (development builds, `PPO_PLUGIN_PATH`).
    pub manifest: Option<String>,
}

/// Where the game plugin (`PPOnline.rel`) installed on the SD card on Play comes from:
///
/// 1. `PPO_PLUGIN_PATH` if set (no manifest).
/// 2. Development: game-code's build output next to the launcher repo,
///    `<repo>/../game-code/PPOnline/PPOnline.rel` (no manifest).
/// 3. Packaged: `<resources>/plugins/PPOnline.rel` with its manifest `<resources>/plugins/PPOnline.json`,
///    shipped as the package's extra resources (see PPLUS_PORTING.md, "Shipping the plugin").
///
/// One plugin for every build of the game (game-code/PPOnline/include/variant.h; until 2026-12-06
/// one per kind of build).
pub fn default_plugin_location(ctx: &DolphinPathEnv<'_>, resources_path: &str) -> PluginLocation {
    let file = PLUGIN_FILE_NAME;
    if let Some(from_env) = from_env(ctx.env, "PPO_PLUGIN_PATH") {
        return PluginLocation { binary: from_env, manifest: None };
    }
    if ctx.is_development {
        let dev_plugin = node_path::resolve(&[ctx.dev_repo_root, "..", "game-code", "PPOnline", file]);
        if std::path::Path::new(&dev_plugin).is_file() {
            return PluginLocation { binary: dev_plugin, manifest: None };
        }
        #[cfg(windows)]
        if let Some(program_files) = from_env(ctx.env, "ProgramFiles") {
            let installed_dir = node_path::join(&[&program_files, "Brawl Online", "resources", "plugins"]);
            let installed_binary = node_path::join(&[&installed_dir, file]);
            if std::path::Path::new(&installed_binary).is_file() {
                let manifest_path = node_path::join(&[&installed_dir, "PPOnline.json"]);
                let manifest = std::path::Path::new(&manifest_path).is_file().then_some(manifest_path);
                return PluginLocation { binary: installed_binary, manifest };
            }
        }
        return PluginLocation { binary: dev_plugin, manifest: None };
    }
    let dir = node_path::join(&[resources_path, "plugins"]);
    let manifest_name = format!("{}.json", file.strip_suffix(".rel").unwrap_or(file));
    PluginLocation { binary: node_path::join(&[&dir, file]), manifest: Some(node_path::join(&[&dir, &manifest_name])) }
}

/// The netplay folder: the bundled Dolphin, its User folder, P+'s files and the patched SD card
/// (about 4 GB). `<userData>/netplay` (Slippi's layout) unless Settings > Dolphin moved it
/// (`gameFilesFolder`, see move_game_files).
pub fn netplay_folder(user_data_dir: &str, game_files_folder: Option<&str>) -> String {
    match game_files_folder {
        Some(folder) => folder.to_owned(),
        None => default_netplay_folder(user_data_dir),
    }
}

/// The netplay folder's default, `<userData>/netplay`.
pub fn default_netplay_folder(user_data_dir: &str) -> String {
    node_path::join(&[user_data_dir, launch_type_folder(DolphinLaunchType::Netplay)])
}

/// The folder a launcher update replaces as a whole, or `None` where there is none: on Windows the
/// install folder (the old version's uninstaller runs `RMDir /r $INSTDIR` on every update, so
/// anything put inside it is deleted), on macOS the app bundle. The AppImage is read-only.
pub fn launcher_install_folder(platform: Platform, is_packaged: bool, exe_path: &str) -> Option<String> {
    if !is_packaged {
        return None;
    }
    match platform {
        Platform::Windows => Some(node_path::Flavor::Win32.dirname(exe_path)),
        Platform::Mac => exe_path.rfind(".app/").map(|app_index| exe_path[..app_index + 4].to_owned()),
        Platform::Linux => None,
    }
}

/// The launcher-managed copy of the user's P+ SD card with the plugin installed:
/// `<netplay folder>/pponline-sd/sd.raw`, plus `manifest.json` next to it.
pub fn patched_sd_card_folder(netplay_dir: &str) -> String {
    node_path::join(&[netplay_dir, "pponline-sd"])
}

/// Launcher-owned P+ data: the Brawl save template and the marker (`<netplay folder>/pplus`).
pub fn project_plus_store_folder(netplay_dir: &str) -> String {
    node_path::join(&[netplay_dir, "pplus"])
}
