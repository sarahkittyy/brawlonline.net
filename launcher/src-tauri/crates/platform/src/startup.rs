//! The steps at the top of `main/main.ts`, before the modules are installed, in its order:
//!
//! 1. the app's name (`<product>-dev` unpackaged) and, on Windows, its AppUserModelID;
//! 2. GTK's input method on SteamOS and gamescope (linux_input_method);
//! 3. a staging build's environment (staging_env);
//! 4. test mode (common/test_mode): its userData folder, the logs under it;
//! 5. the userData folder left from an earlier product name (legacy_user_data);
//! 6. the log (electron-log's file level: info in development and test mode, else warn);
//! 7. the flags, the remote debugging port.
//!
//! [`prepare`] works all of it out from what it is given (and makes the folders Electron made at
//! the same moments); [`start`] does it for this process: it also sets the environment variables
//! and installs the log.

use crate::app_info::{app_info_from, AppIdentity};
use crate::flags::{get_config_flags, ConfigFlags};
use crate::legacy_user_data::{legacy_user_data_names, migrate_legacy_user_data, LegacyUserDataResult};
use crate::linux_input_method::{choose_gtk_input_method, InputMethodChoice};
use crate::log::{self, Log, LogOptions};
use crate::paths::{self, SystemPaths};
use crate::staging_env::{staging_env_file, staging_env_variables};
use ppo_common::product::LEGACY_PRODUCT_NAMES;
use ppo_common::test_mode::{read_test_mode, TestModeError, TestModeOptions};
use ppo_core::{AppInfo, Platform, Scope};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const LOG: Scope = Scope::new("");

/// What the binary and its build say.
#[derive(Debug, Clone)]
pub struct StartInput {
    pub identity: AppIdentity,
    /// `process.argv`: the executable first.
    pub argv: Vec<String>,
    /// `process.env.NODE_ENV === "development"`: the old build fixed NODE_ENV to "production" in a
    /// release, so false there.
    pub node_env_development: bool,
    /// `process.env.DEBUG_PROD === "true"` (the old build fixed it to false).
    pub debug_prod: bool,
}

/// What main.ts knows once its first steps are done.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub app: AppInfo,
    pub test_mode: TestModeOptions,
    /// main.ts's `isDevelopment`: NODE_ENV is "development" or DEBUG_PROD is "true".
    pub is_development: bool,
    pub gtk_input_method: InputMethodChoice,
    /// The variables staging-env.json sets (none in a release).
    pub staging_env: Vec<(String, String)>,
    /// What staging-env.json could not be read for, as main.ts prints it.
    pub staging_env_error: Option<String>,
    pub legacy_user_data: LegacyUserDataResult,
    pub flags: ConfigFlags,
    /// `--remote-debugging-port`: PPO_REMOTE_DEBUGGING_PORT in test mode, else 9222 in development.
    pub remote_debugging_port: Option<u16>,
    /// main.log.
    pub log_file: PathBuf,
    pub log_file_level: ppo_core::log::Level,
    /// Whether electron-log's `ipc` transport was on: not packaged and not development
    /// ([`crate::log::ipc::transport_on`]). The app then gives the log a sender
    /// ([`crate::log::Log::set_ipc`]).
    pub log_ipc: bool,
}

/// `path.resolve(dir)`: absolute from `cwd`, with "." and ".." taken out.
fn resolve(cwd: &Path, dir: &str) -> PathBuf {
    let joined = if Path::new(dir).is_absolute() { PathBuf::from(dir) } else { cwd.join(dir) };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// What of the system [`prepare`] is told (so that it can be tried with any).
pub struct System<'a> {
    pub platform: Platform,
    pub paths: SystemPaths,
    /// `app.getLocale()`.
    pub locale: String,
    /// `process.cwd()`.
    pub cwd: PathBuf,
    /// `process.env`.
    pub env: &'a dyn Fn(&str) -> Option<String>,
    /// The text of /etc/os-release (Linux).
    pub os_release_file: Option<String>,
}

pub fn prepare(input: &StartInput, system: System) -> Result<Prepared, TestModeError> {
    let packaged = input.identity.packaged;
    let mut app = app_info_from(&input.identity, system.platform, system.paths, system.locale, system.cwd);
    let is_development = input.node_env_development || input.debug_prod;

    // SteamOS and Gaming Mode: GTK's simple input method, as the session's doubles every key typed
    // (see linux_input_method). Before any window, so the web view's GTK input context sees it.
    let gtk_input_method = choose_gtk_input_method(app.platform.node_name(), system.env, system.os_release_file.as_deref());

    // A staging build (tools/staging) carries its environment in <resources>/staging-env.json.
    let mut staging_env: Vec<(String, String)> = Vec::new();
    let mut staging_env_error = None;
    if let Some(file) = staging_env_file(packaged, &app.paths.resources).filter(|file| file.exists()) {
        let variables = match std::fs::read_to_string(&file) {
            Ok(text) => staging_env_variables(&text, system.env),
            Err(err) => Err(format!("staging-env.json: Error: {}", crate::node_error::message(&err, "open", &file, None))),
        };
        match variables {
            Ok(variables) => staging_env = variables,
            Err(message) => staging_env_error = Some(message),
        }
    }
    let staged = staging_env.clone();
    let env = move |name: &str| (system.env)(name).or_else(|| staged.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone()));

    // Test switches (unpackaged runs, or PPO_TEST_MODE=1; see common/test_mode). The userData
    // override must come before anything reads userData: the log file, settings, sessions, the
    // replay database and the web view's profile all live there, so two launchers with
    // different PPO_USER_DATA_DIRs run side by side without sharing state.
    let test_mode = read_test_mode(&env, packaged)?;
    let mut log_file = None;
    if let Some(dir) = &test_mode.user_data_dir {
        let user_data_dir = resolve(&app.paths.cwd, dir);
        let _ = std::fs::create_dir_all(&user_data_dir);
        // The logs too: on macOS they would go to ~/Library/Logs/<product>, shared with the real install.
        let logs_dir = user_data_dir.join("logs");
        // app.setAppLogsPath makes the folder.
        let _ = std::fs::create_dir_all(&logs_dir);
        log_file = Some(logs_dir.join("main.log"));
        app.paths.user_data = user_data_dir;
        app.paths.logs = logs_dir;
    }

    // The userData folder is named after the product. A profile left from an earlier name is renamed
    // to the current one; if that fails (an old launcher still holds files open), this run uses it as is.
    let legacy_user_data = if test_mode.user_data_dir.is_some() {
        LegacyUserDataResult::None
    } else {
        // Electron makes the userData folder when it is asked where it is (app.getPath("userData")),
        // which main.ts does to pass it to the migration: so the folder is there before the
        // migration looks for it. See PORT_NOTES.md, "Looks wrong in the original".
        let _ = std::fs::create_dir_all(&app.paths.user_data);
        migrate_legacy_user_data(&app.paths.user_data, &legacy_user_data_names(LEGACY_PRODUCT_NAMES, packaged))
    };
    if let LegacyUserDataResult::Kept { from, .. } = &legacy_user_data {
        app.paths.user_data = from.clone();
        app.paths.logs = paths::default_logs(app.platform, &app.paths.home, from, &app.name);
    }

    let log_file = log_file.unwrap_or_else(|| log::default_log_file(&app));
    let flags = get_config_flags(input.argv.clone(), &env, input.node_env_development);
    // Remote debugging (React DevTools, and the DevTools protocol for end-to-end tests):
    // PPO_REMOTE_DEBUGGING_PORT in test mode, else 9222 in development.
    let remote_debugging_port = test_mode.remote_debugging_port.or(is_development.then_some(9222));

    Ok(Prepared {
        // Test mode logs at info level too, so a test can read the Dolphin command line from main.log.
        log_file_level: log::file_level(is_development, test_mode.active),
        app,
        test_mode,
        is_development,
        gtk_input_method,
        staging_env,
        staging_env_error,
        legacy_user_data,
        flags,
        remote_debugging_port,
        log_file,
        log_ipc: log::ipc::transport_on(packaged, is_development),
    })
}

impl Prepared {
    /// The lines main.ts logs about these steps, which it does once the modules are installed.
    pub fn log_start_lines(&self) {
        if let InputMethodChoice::Set { module, previous } = &self.gtk_input_method {
            LOG.info(format!("GTK_IM_MODULE={module} (was {})", previous.as_deref().unwrap_or("unset")));
        }
        match &self.legacy_user_data {
            LegacyUserDataResult::Moved { from, to } => {
                LOG.info(format!("Moved the userData folder from {} to {}", from.display(), to.display()));
            }
            LegacyUserDataResult::Kept { from, to, error } => {
                LOG.warn(format!("Could not move {} to {} ({error}); using it as is", from.display(), to.display()));
            }
            LegacyUserDataResult::None => {}
        }
        if self.test_mode.active {
            let port = self.remote_debugging_port.map_or_else(|| "off".to_string(), |port| port.to_string());
            LOG.info(format!("Test mode: userData {}, remote debugging port {port}", self.app.paths.user_data.display()));
        }
    }
}

/// Windows names notifications after the Start Menu shortcut with the process's AppUserModelID;
/// the installer's shortcut carries APP_ID (`app.setAppUserModelId(APP_ID)`).
#[cfg(windows)]
pub fn set_app_user_model_id(id: &str) {
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated string that lives for the call.
    unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
}

/// The launcher's start, for this process. The log is installed with [`ppo_core::log::set_sink`].
///
/// `write_log_file`: false while the old main process runs beside this one and writes main.log
/// itself (see [`LogOptions::write_file`]).
///
/// Call it first thing, before any other thread exists: it sets environment variables.
pub fn start(input: &StartInput, write_log_file: bool) -> Result<(Prepared, Arc<Log>), TestModeError> {
    #[cfg(windows)]
    set_app_user_model_id(ppo_common::product::APP_ID);

    let os_release_file = if cfg!(target_os = "linux") { std::fs::read_to_string("/etc/os-release").ok() } else { None };
    let prepared = prepare(
        input,
        System {
            platform: Platform::current(),
            paths: paths::system_paths(),
            locale: crate::locale::app_locale(),
            cwd: std::env::current_dir().unwrap_or_default(),
            env: &|name| std::env::var(name).ok(),
            os_release_file,
        },
    )?;
    if let InputMethodChoice::Set { module, .. } = &prepared.gtk_input_method {
        std::env::set_var("GTK_IM_MODULE", module);
    }
    if let Some(message) = &prepared.staging_env_error {
        eprintln!("{message}");
    }
    for (key, value) in &prepared.staging_env {
        std::env::set_var(key, value);
    }
    let log = log::install(&LogOptions {
        file: prepared.log_file.clone(),
        write_file: write_log_file,
        file_level: prepared.log_file_level,
        console: true,
    });
    // log.errorHandler.startCatching()
    log::install_panic_hook(log.clone());
    Ok((prepared, log))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::ConfigFlags;
    use ppo_core::log::Level;

    fn system_paths(root: &Path) -> SystemPaths {
        SystemPaths {
            home: root.join("home"),
            app_data: root.join("appData"),
            temp: root.join("temp"),
            desktop: root.join("home").join("Desktop"),
            documents: root.join("home").join("Documents"),
            downloads: root.join("home").join("Downloads"),
            videos: root.join("home").join("Videos"),
            exe: root.join("install").join("Brawl Online.exe"),
        }
    }

    fn input(packaged: bool) -> StartInput {
        StartInput {
            identity: AppIdentity { packaged, version: "0.2.48".into(), resources: None },
            argv: vec!["exe".into()],
            node_env_development: false,
            debug_prod: false,
        }
    }

    fn run(root: &Path, input: &StartInput, platform: Platform, env: &dyn Fn(&str) -> Option<String>) -> Prepared {
        prepare(
            input,
            System { platform, paths: system_paths(root), locale: "en-US".into(), cwd: root.join("cwd"), env, os_release_file: None },
        )
        .unwrap()
    }

    #[test]
    fn a_release_uses_the_product_s_folder_and_logs_warnings() {
        let root = crate::test_support::scratch("startup-release");
        let p = run(&root, &input(true), Platform::Windows, &|_| None);
        assert_eq!(p.app.name, "Brawl Online");
        assert_eq!(p.app.paths.user_data, root.join("appData").join("Brawl Online"));
        // Electron made the folder when main.ts asked for it.
        assert!(p.app.paths.user_data.is_dir());
        assert_eq!(p.log_file, root.join("appData").join("Brawl Online").join("logs").join("main.log"));
        assert_eq!(p.log_file_level, Level::Warn);
        assert!(!p.test_mode.active && !p.is_development);
        assert_eq!(p.remote_debugging_port, None);
        assert_eq!(p.flags, ConfigFlags { enable_i18n: true });
        assert_eq!(p.legacy_user_data, LegacyUserDataResult::None);
        let mac = run(&root, &input(true), Platform::Mac, &|_| None);
        assert_eq!(mac.log_file, root.join("home").join("Library/Logs").join("Brawl Online").join("main.log"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_mode_moves_user_data_and_the_log_and_logs_info() {
        let root = crate::test_support::scratch("startup-test-mode");
        let profile = root.join("cwd").join("profile");
        let env = |name: &str| match name {
            "PPO_USER_DATA_DIR" => Some("sub/../profile".to_string()),
            "PPO_REMOTE_DEBUGGING_PORT" => Some("9301".to_string()),
            _ => None,
        };
        let p = run(&root, &input(false), Platform::Mac, &env);
        assert_eq!(p.app.name, "Brawl Online-dev");
        assert!(p.test_mode.active);
        assert_eq!(p.app.paths.user_data, profile);
        assert_eq!(p.app.paths.logs, profile.join("logs"));
        assert!(profile.join("logs").is_dir());
        assert_eq!(p.log_file, profile.join("logs").join("main.log"));
        assert_eq!(p.log_file_level, Level::Info);
        assert_eq!(p.remote_debugging_port, Some(9301));
        // The default folder was not asked for, so it was not made.
        assert!(!root.join("appData").join("Brawl Online-dev").exists());

        // A packaged launcher ignores the switches without PPO_TEST_MODE=1.
        let p = run(&root, &input(true), Platform::Windows, &env);
        assert!(!p.test_mode.active);
        assert_eq!(p.app.paths.user_data, root.join("appData").join("Brawl Online"));
        // Development: remote debugging on 9222, the log at info.
        let dev = StartInput { node_env_development: true, ..input(false) };
        let p = run(&root, &dev, Platform::Windows, &|_| None);
        assert_eq!((p.remote_debugging_port, p.log_file_level, p.is_development), (Some(9222), Level::Info, true));
        // A malformed switch stops the start, as the original's uncaught TestModeError did.
        let bad = |name: &str| (name == "PPO_HARNESS_PORT").then(|| "abc".to_string());
        let system = System { platform: Platform::Windows, paths: system_paths(&root), locale: "en-US".into(), cwd: root.clone(), env: &bad, os_release_file: None };
        assert!(prepare(&input(false), system).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_staging_build_reads_its_environment_before_test_mode() {
        let root = crate::test_support::scratch("startup-staging");
        let resources = root.join("install").join("resources");
        std::fs::create_dir_all(&resources).unwrap();
        let profile = root.join("staging profile");
        let text = serde_json::json!({ "PPO_TEST_MODE": "1", "PPO_USER_DATA_DIR": profile, "OTHER": "x" }).to_string();
        std::fs::write(resources.join("staging-env.json"), text).unwrap();
        let p = run(&root, &input(true), Platform::Windows, &|_| None);
        assert!(p.test_mode.active);
        assert_eq!(p.app.paths.user_data, profile);
        assert_eq!(p.staging_env.len(), 2);
        // A variable already set wins.
        let other = root.join("other profile");
        let other_text = other.to_string_lossy().into_owned();
        let p = run(&root, &input(true), Platform::Windows, &move |name| (name == "PPO_USER_DATA_DIR").then(|| other_text.clone()));
        assert_eq!(p.app.paths.user_data, other);
        // An unpackaged launcher reads no staging-env.json.
        let p = run(&root, &input(false), Platform::Windows, &|_| None);
        assert!(p.staging_env.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_legacy_folder_stays_because_electron_made_the_new_one_first() {
        // As the original behaves under Electron 34 (see PORT_NOTES.md): app.getPath("userData")
        // makes the folder, so migrateLegacyUserData always finds it there.
        let root = crate::test_support::scratch("startup-legacy");
        std::fs::create_dir_all(root.join("appData").join("PlusOnline")).unwrap();
        let p = run(&root, &input(true), Platform::Windows, &|_| None);
        assert_eq!(p.legacy_user_data, LegacyUserDataResult::None);
        assert!(root.join("appData").join("PlusOnline").is_dir());
        assert_eq!(p.app.paths.user_data, root.join("appData").join("Brawl Online"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn steamos_gets_the_simple_input_method() {
        let root = crate::test_support::scratch("startup-gtk");
        let system = System {
            platform: Platform::Linux,
            paths: system_paths(&root),
            locale: "en-US".into(),
            cwd: root.clone(),
            env: &|name| (name == "GTK_IM_MODULE").then(|| "ibus".to_string()),
            os_release_file: Some("ID=steamos\n".into()),
        };
        let p = prepare(&input(true), system).unwrap();
        assert_eq!(p.gtk_input_method, InputMethodChoice::Set { module: "simple".into(), previous: Some("ibus".into()) });
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolves_as_path_resolve_does() {
        let cwd = Path::new("base").join("cwd");
        assert_eq!(resolve(&cwd, "a/./b/../c"), cwd.join("a").join("c"));
        assert_eq!(resolve(&cwd, "../x"), Path::new("base").join("x"));
    }
}
