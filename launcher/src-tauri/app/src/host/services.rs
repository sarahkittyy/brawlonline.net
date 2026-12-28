//! Everything the crates' setups ask of the app, in the shapes they take: who the app is and its
//! folders, the process's values, the app's readiness, opening paths and addresses, the trash, the
//! stored sessions' cipher, the hand-over windows, the message box, the search pictures, and the
//! traits `ppo-main` asks for (`AppForMain`, `EngineApp`, `InstallOps`).
//!
//! Made once with the `Host` (host.rs `Host::services`); the app handle is given when Tauri has
//! made the app (`set_app`). install_modules.rs hands these to the crates' `setup` calls.

use crate::host::art::{AppArtHost, OwnFiles};
use crate::host::hand_over::AppHandOverWindows;
use crate::host::message_box::MessageBox;
use crate::host::process::{self, Env};
use crate::host::ready::WhenReady;
use crate::host::Host;
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_core::{AppInfo, Platform, Scope};
use ppo_main::drawing_info::DisplayLike;
use ppo_main::error::MainResult;
use ppo_main::setup::{AppForMain, SaveDialogOptions, SaveDialogResult};
use ppo_main::update_engine::install::{InstallOps, SystemOps};
use ppo_main::update_engine::rules::CodedError;
use ppo_main::update_engine::EngineApp;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, Weak};
use tauri::{AppHandle, Manager};

/// The launcher's own lines: no scope.
const LOG: Scope = Scope::new("");

/// Opening a path, as `ppo-dolphin-mods` and `ppo-dolphin-games` take it.
pub type OpenPath = Arc<dyn Fn(String) -> BoxFuture<'static, String> + Send + Sync>;

pub struct HostServices {
    /// Who the app is, as the modules read it (`ppo_platform::startup`'s).
    pub app_info: AppInfo,
    /// The command line (for its switches' values).
    pub argv: Vec<String>,
    /// Test mode is on (an unpackaged run, or PPO_TEST_MODE=1).
    pub test_mode_active: bool,
    /// The checkout's `launcher` folder (a run from the checkout).
    pub launcher_dir: PathBuf,
    /// NODE_ENV is "production", as the build has it (env.rs).
    pub node_env_production: bool,
    /// The app's readiness.
    pub ready: WhenReady,
    app: OnceLock<AppHandle>,
    host: OnceLock<Weak<Host>>,
    art: OnceLock<Arc<AppArtHost>>,
    /// The update engine is about to quit for its install: the next quit is the update's.
    quit_for_update: AtomicBool,
}

impl HostServices {
    pub fn new(app_info: AppInfo, argv: Vec<String>, test_mode_active: bool, launcher_dir: PathBuf, node_env_production: bool) -> Self {
        Self {
            app_info,
            argv,
            test_mode_active,
            launcher_dir,
            node_env_production,
            ready: WhenReady::new(),
            app: OnceLock::new(),
            host: OnceLock::new(),
            art: OnceLock::new(),
            quit_for_update: AtomicBool::new(false),
        }
    }

    /// Tauri has made the app: windows can be made from now on. (Not yet ready.)
    pub fn set_app(&self, app: AppHandle, host: &Arc<Host>) {
        let _ = self.app.set(app);
        let _ = self.host.set(Arc::downgrade(host));
    }

    pub fn app_handle(&self) -> Option<&AppHandle> {
        self.app.get()
    }

    fn host(&self) -> Option<Arc<Host>> {
        self.host.get().and_then(Weak::upgrade)
    }

    /// The process's environment.
    pub fn env(&self) -> Env {
        process::process_env()
    }

    /// The platform in Node's names ("win32", "darwin", "linux").
    pub fn platform(&self) -> String {
        process::platform().to_string()
    }

    /// The profile folder.
    pub fn user_data(&self) -> String {
        self.app_info.paths.user_data.to_string_lossy().into_owned()
    }

    /// An installed launcher (env.rs `is_packaged`).
    pub fn is_packaged(&self) -> bool {
        self.app_info.packaged
    }

    /// The launcher's locale (ppo_platform `locale::app_locale`).
    pub fn locale(&self) -> String {
        self.app_info.locale.clone()
    }

    /// The working folder.
    pub fn cwd(&self) -> String {
        self.app_info.paths.cwd.to_string_lossy().into_owned()
    }

    /// NODE_ENV is "development" (`ppo-replays`' in-memory database): the build's value in a
    /// packaged build, the variable in a run from the checkout (env.rs).
    pub fn is_development(&self) -> bool {
        crate::env::development_settings(self.app_info.packaged).0
    }

    /// EmissaryRecomp's test switches apply: test mode, or a run from the checkout.
    pub fn emissary_testing(&self) -> bool {
        self.test_mode_active || !self.app_info.packaged
    }

    /// An x64 launcher under Arm64 translation (process.rs).
    pub fn under_arm64_translation(&self) -> bool {
        process::running_under_arm64_translation()
    }

    /// What the replay database names in "Running migrations in ..." (process.rs).
    pub fn migrations_folder(&self) -> PathBuf {
        process::migrations_folder(self.app_info.packaged, self.node_env_production, &self.app_info.paths.resources, &self.launcher_dir)
    }

    /// Opening a path with the system's program for it.
    pub fn open_path(&self) -> OpenPath {
        Arc::new(|path| crate::host::shell_ops::open_path(path).boxed())
    }

    /// An address in the player's browser (`ppo-brawlback`'s `OpenUrl`).
    pub fn open_external(&self) -> ppo_brawlback::auth::OpenUrl {
        Arc::new(|url| crate::host::shell_ops::open_external(url).boxed())
    }

    /// A file to the Recycle Bin or trash (`ppo-replays`' `TrashItem`).
    pub fn trash_item(&self) -> ppo_replays::database_replay_provider::database_replay_provider::TrashItem {
        Arc::new(|path| crate::host::shell_ops::trash_item(path).boxed())
    }

    /// The stored sessions' cipher for `ppo-brawlback`: none on macOS in test mode (no keychain
    /// there), else the profile's os_crypt key (`ppo-accounts`' `SafeStorage`, which on Windows
    /// reads or makes the key in `Local State`, in the format Chromium's safeStorage keeps it, so
    /// the sessions earlier launcher versions stored stay readable).
    pub fn safe_storage(&self) -> Option<Arc<dyn ppo_accounts::session_store::Cipher>> {
        if self.test_mode_active && self.app_info.platform == Platform::Mac {
            return None;
        }
        Some(Arc::new(ppo_accounts::safe_storage::SafeStorage::for_app(&self.app_info.name, &self.app_info.paths.user_data)))
    }

    /// The hand-over windows (`ppo-brawlback`'s `HandOverWindows`). Needs the app.
    pub fn hand_over_windows(&self) -> Option<Arc<dyn ppo_brawlback::transition_window::HandOverWindows>> {
        let (app, host) = (self.app.get()?, self.host()?);
        Some(Arc::new(AppHandOverWindows::new(app.clone(), &host)))
    }

    /// The download and pictures of `ppo-dolphin`'s search game art.
    pub fn art_host(&self) -> Arc<AppArtHost> {
        self.art
            .get_or_init(|| {
                let agent = crate::window::user_agent(&self.app_info.name, &self.app_info.version);
                let host = self.host.get().cloned().unwrap_or_default();
                let own_files: OwnFiles = Arc::new(move |url| {
                    crate::protocols::serve(&*host.upgrade()?, url.as_str(), url.scheme(), url.host_str(), url.path())
                });
                Arc::new(AppArtHost::new(&agent, &self.app_info.locale, own_files))
            })
            .clone()
    }

    /// A message box. `on_window`: on the launcher's window (the focused one, else the first),
    /// else a box of its own.
    pub fn show_message_box(&self, options: MessageBox, on_window: bool) -> BoxFuture<'static, u32> {
        let owner = if on_window { self.app.get().and_then(owner_window) } else { None };
        crate::host::message_box::show_message_box(options, self.app_info.name.clone(), owner).boxed()
    }

    /// "Hardware acceleration is off (Settings > Advanced)", a warning before the start lines, when
    /// the setting is off. (The web view's own `--disable-gpu` is set by
    /// webview_windows.rs.)
    pub fn log_hardware_acceleration(&self, hardware_acceleration: bool) {
        if !hardware_acceleration {
            LOG.warn("Hardware acceleration is off (Settings > Advanced)");
        }
    }

    /// `ppo-main`'s `AppForMain`.
    pub fn app_for_main(self: &Arc<Self>) -> Arc<dyn AppForMain> {
        Arc::new(MainApp(self.clone()))
    }

    /// `ppo-main`'s update engine's `EngineApp`.
    pub fn engine_app(self: &Arc<Self>) -> Arc<dyn EngineApp> {
        Arc::new(UpdaterApp(self.clone()))
    }

    /// `ppo-main`'s update engine's `InstallOps`: the real system's, with the shell's open of a
    /// path for a missing installer.
    pub fn install_ops(&self) -> Arc<dyn InstallOps> {
        Arc::new(AppInstallOps)
    }
}

/// The launcher window a box belongs to: the focused one, else the main one, else any.
fn owner_window(app: &AppHandle) -> Option<isize> {
    let windows = app.webview_windows();
    let window = windows
        .values()
        .find(|w| w.is_focused().unwrap_or(false))
        .cloned()
        .or_else(|| crate::window::main_window(app))
        .or_else(|| windows.values().next().cloned())?;
    native_handle(&window)
}

#[cfg(windows)]
fn native_handle(window: &tauri::WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|hwnd| hwnd.0 as isize)
}

#[cfg(not(windows))]
fn native_handle(_window: &tauri::WebviewWindow) -> Option<isize> {
    None
}

struct MainApp(Arc<HostServices>);

impl AppForMain for MainApp {
    fn platform(&self) -> String {
        self.0.platform()
    }
    fn arch(&self) -> String {
        process::arch().to_string()
    }
    fn version(&self) -> String {
        self.0.app_info.version.clone()
    }
    fn is_packaged(&self) -> bool {
        self.0.is_packaged()
    }
    fn user_data(&self) -> String {
        self.0.user_data()
    }
    fn logs_path(&self) -> String {
        self.0.app_info.paths.logs.to_string_lossy().into_owned()
    }
    fn downloads_path(&self) -> String {
        self.0.app_info.paths.downloads.to_string_lossy().into_owned()
    }
    fn temp_dir(&self) -> String {
        ppo_common::node_os::tmpdir()
    }
    fn home_dir(&self) -> String {
        self.0.app_info.paths.home.to_string_lossy().into_owned()
    }
    fn operating_system(&self) -> String {
        ppo_platform::bootstrap::operating_system_name(process::platform(), &ppo_platform::bootstrap::os_release())
    }
    fn date_string(&self) -> String {
        crate::host::system::date_string()
    }
    /// The web view's engine and version, for system.txt.
    fn webview_version(&self) -> String {
        webview_version().unwrap_or_else(|| "unknown".to_string())
    }
    fn cpus(&self) -> (Option<String>, usize) {
        crate::host::system::cpus()
    }
    fn total_memory(&self) -> f64 {
        crate::host::system::total_memory()
    }
    /// No GPU list (the web view tells none): null, which system.txt writes as an unknown GPU.
    fn gpu_device(&self) -> BoxFuture<'static, Value> {
        async { Value::Null }.boxed()
    }
    fn gpu_feature_status(&self) -> Option<Value> {
        None
    }
    fn env(&self, name: &str) -> Option<String> {
        (self.0.env())(name)
    }
    fn switch_value(&self, name: &str) -> String {
        process::switch_value(&self.0.argv, name)
    }
    fn displays(&self) -> Option<(Vec<DisplayLike>, Option<DisplayLike>)> {
        let window = self.0.app.get().and_then(|app| app.webview_windows().values().find(|w| w.is_visible().unwrap_or(false)).cloned());
        crate::host::system::displays(window.as_ref().and_then(native_handle))
    }
    fn power_state(&self) -> Option<String> {
        #[cfg(windows)]
        return Some(ppo_main::power_info::windows_power_line());
        #[cfg(not(windows))]
        (self.platform() == "linux").then(ppo_main::power_info::linux_power_line)
    }
    fn graphics_setup(&self) -> Option<String> {
        (self.platform() == "linux").then(ppo_main::drawing_info::linux_graphics_setup)
    }
    fn show_save_dialog(&self, options: SaveDialogOptions) -> BoxFuture<'static, MainResult<SaveDialogResult>> {
        async move { Ok(crate::host::save_dialog::show_save_dialog(options).await) }.boxed()
    }
    fn show_item_in_folder(&self, path: &str) {
        crate::host::shell_ops::show_item_in_folder(path);
    }
}

/// The web view's version: the WebView2 runtime's ("158.0.3418.4").
fn webview_version() -> Option<String> {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
        let mut version = windows::core::PWSTR::null();
        // SAFETY: an out string freed by take_pwstr.
        unsafe { GetAvailableCoreWebView2BrowserVersionString(windows::core::PCWSTR::null(), &mut version) }.ok()?;
        Some(webview2_com::take_pwstr(version))
    }
    // Linux: WebKitGTK's ("WebKitGTK 2.52.6").
    #[cfg(target_os = "linux")]
    {
        Some(crate::linux::system::webkit_version())
    }
    // macOS: the system's WebKit ("WebKit 621.1.15").
    #[cfg(target_os = "macos")]
    {
        crate::mac::system::webkit_version()
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

struct UpdaterApp(Arc<HostServices>);

impl EngineApp for UpdaterApp {
    /// The quit that follows does not wait for the game's Dolphin.
    fn before_quit_for_update(&self) {
        self.0.quit_for_update.store(true, Ordering::SeqCst);
    }

    /// The launcher's quit.
    fn quit(&self) {
        let (Some(app), Some(host)) = (self.0.app.get(), self.0.host()) else { return };
        let for_update = self.0.quit_for_update.load(Ordering::SeqCst);
        crate::life::quit(app, &host, crate::shutdown::QuitInfo { exit_code: 0, for_update });
    }

    fn show_notification(&self, title: &str, body: &str) {
        crate::host::notification::show_notification(title, body);
    }
}

struct AppInstallOps;

impl InstallOps for AppInstallOps {
    fn spawn_detached(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        SystemOps.spawn_detached(cmd, args, env)
    }
    fn unlink_sync(&self, path: &str) -> Result<(), CodedError> {
        SystemOps.unlink_sync(path)
    }
    fn rename_sync(&self, from: &str, to: &str) -> Result<(), CodedError> {
        SystemOps.rename_sync(from, to)
    }
    fn exec_file_sync(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        SystemOps.exec_file_sync(cmd, args, env)
    }
    /// The shell's open of a path (its answer is not looked at).
    fn open_path(&self, path: &str) {
        let path = path.to_string();
        std::thread::spawn(move || crate::host::shell_ops::open_path_now(&path));
    }
    fn env(&self) -> Vec<(String, String)> {
        SystemOps.env()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn services(packaged: bool, test_mode: bool) -> Arc<HostServices> {
        let mut info = AppInfo::for_tests(std::env::temp_dir().join("ppo-host-services"));
        info.packaged = packaged;
        Arc::new(HostServices::new(info, vec!["brawl-online.exe".into(), "--x=1".into()], test_mode, PathBuf::from("L"), false))
    }

    #[test]
    fn values_of_app_and_process_come_from_the_app_s_info() {
        let s = services(false, true);
        assert!(s.user_data().ends_with("userData"));
        assert!(!s.is_packaged());
        assert_eq!(s.locale(), "en-US");
        assert!(s.emissary_testing());
        assert!(services(true, true).emissary_testing());
        assert!(!services(true, false).emissary_testing());
        assert_eq!(s.migrations_folder(), PathBuf::from("L").join("src").join("database").join("migrations"));
        let main = s.app_for_main();
        assert_eq!(main.switch_value("x"), "1");
        assert_eq!(main.version(), "0.1.0");
        assert!(main.operating_system().starts_with(if cfg!(windows) { "Windows" } else { "" }));
    }

    #[test]
    fn safe_storage_is_none_only_on_macos_in_test_mode() {
        // (On Windows `for_app` reads or makes the key of the profile's Local State: not asked here.)
        let s = services(false, true);
        if s.app_info.platform == Platform::Mac {
            assert!(s.safe_storage().is_none());
        }
    }

    #[tokio::test]
    async fn the_update_s_quit_is_noted_for_the_quit_that_follows() {
        let s = services(true, false);
        let engine = s.engine_app();
        assert!(!s.quit_for_update.load(Ordering::SeqCst));
        engine.before_quit_for_update();
        assert!(s.quit_for_update.load(Ordering::SeqCst));
        // No app yet: the quit does nothing rather than fail.
        engine.quit();
    }

    #[tokio::test]
    async fn when_ready_is_shared_by_every_use() {
        let s = services(false, false);
        let wait = (s.ready.as_fn())();
        s.ready.set();
        tokio::time::timeout(std::time::Duration::from_secs(5), wait).await.unwrap();
    }
}
