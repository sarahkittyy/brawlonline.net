//! The launcher's update engine, which follows electron-updater 6.8.9's `autoUpdater` as the
//! launcher sets it up (app_updater.rs), so the feed, the cache folder and the installers stay those
//! of earlier launchers: the
//! [`UpdateEngine`] and the install step. `AppUpdater.js` (the check, the decision, the download),
//! `BaseUpdater.js` (install, the install on quit), `NsisUpdater.js` / `AppImageUpdater.js` (the
//! file of the feed, the install), `DownloadedUpdateHelper.js` (the `pending` folder) and
//! `providers/GenericProvider.js` (the feed's request). See README.md, "The update engine".

use ppo_common::fs_stat::PathStat as _;
pub mod http;
pub mod install;
pub mod js_value;
pub mod mac;
pub mod rules;
pub mod semver;
pub mod yaml;

use crate::app_updater::{EngineCheck, EngineConfig, EngineDownload, ProgressInfo, UpdateEngine, UpdaterLog};
use crate::error::{MainError, MainResult};
use futures::future::{BoxFuture, FutureExt, Shared};
use http::{CancellationToken, DownloadOptions, HttpExecutor};
use install::{InstallEvents, InstallOps};
use js_value::{is_equal, json_stringify, JsObject, JsValue};
use ppo_common::node_error::NodeError;
use ppo_dolphin_base::node_path;
use rules::{CodedError, DownloadProgress, ResolvedFile};
use semver::SemVer;
use sha2::{Digest, Sha512};
use std::sync::{Arc, Mutex};
use url::Url;

/// Who the engine runs for (electron-updater's `ElectronAppAdapter`, `process`).
#[derive(Clone)]
pub struct EngineEnv {
    /// `process.platform`.
    pub platform: String,
    /// `process.arch`.
    pub arch: String,
    /// `app.getVersion()`.
    pub version: String,
    /// `app.getName()` (the product name, "Brawl Online").
    pub app_name: String,
    /// `app.isPackaged`.
    pub is_packaged: bool,
    /// `app.getPath("userData")`: where `.updaterId` is.
    pub user_data: String,
    /// `getAppCacheDir()`: see [`app_cache_dir`].
    pub base_cache_path: String,
    /// `appUpdateConfigPath`: `<resources>/app-update.yml`, or `<app path>/dev-app-update.yml`
    /// when not packaged.
    pub app_update_config_path: String,
    /// `process.resourcesPath` (elevate.exe).
    pub resources_path: String,
    /// `os.release()`.
    pub os_release: String,
    /// Chromium's Accept-Language ("en-US" for the launcher's English locale).
    pub accept_language: String,
    /// `Date.now`.
    pub now: Arc<dyn Fn() -> f64 + Send + Sync>,
    /// `crypto.randomBytes(n)`.
    pub random_bytes: Arc<dyn Fn(usize) -> Vec<u8> + Send + Sync>,
    /// electron-log through app_updater.rs's logger (`autoUpdater.logger`).
    pub log: UpdaterLog,
}

/// `getAppCacheDir()` from `process.platform`, the environment and `os.homedir()`.
pub fn app_cache_dir(platform: &str, env: &dyn Fn(&str) -> Option<String>, home: &str) -> String {
    match platform {
        "win32" => env("LOCALAPPDATA").filter(|v| !v.is_empty()).unwrap_or_else(|| node_path::join(&[home, "AppData", "Local"])),
        "darwin" => node_path::join(&[home, "Library", "Caches"]),
        _ => env("XDG_CACHE_HOME").filter(|v| !v.is_empty()).unwrap_or_else(|| node_path::join(&[home, ".cache"])),
    }
}

/// What the app does for the engine.
pub trait EngineApp: Send + Sync {
    /// The `before-quit-for-update` event (the app listens).
    fn before_quit_for_update(&self);
    /// `app.quit()`.
    fn quit(&self);
    /// `new Notification({ title, body }).show()`.
    fn show_notification(&self, title: &str, body: &str);
}

/// electron-updater's events, for whoever listens (setup.rs's `UpdateEvents`).
pub trait EngineListener: Send + Sync {
    fn checking_for_update(&self) {}
    fn update_available(&self, _info: &JsValue) {}
    fn update_not_available(&self, _info: &JsValue) {}
    fn download_progress(&self, _progress: &DownloadProgress) {}
    /// The feed's info with `downloadedFile`.
    fn update_downloaded(&self, _info: &JsValue) {}
    fn update_cancelled(&self, _info: &JsValue) {}
    /// The error and the text electron-updater emits with it (its stack, or "Cannot check for
    /// updates: " and the stack for a check that failed).
    fn error(&self, _error: &CodedError, _message: &str) {}
    fn appimage_filename_updated(&self, _path: &str) {}
}

impl EngineListener for crate::setup::UpdateEvents {
    fn update_available(&self, info: &JsValue) {
        self.update_available(&info.get("version").to_js_string());
    }
    fn update_not_available(&self, _info: &JsValue) {
        self.update_not_available();
    }
    fn download_progress(&self, p: &DownloadProgress) {
        self.download_progress(&ProgressInfo { total: p.total, transferred: p.transferred, percent: p.percent });
    }
    fn update_downloaded(&self, info: &JsValue) {
        self.update_downloaded(&info.get("version").to_js_string());
    }
}

/// update_signature.rs's check: (publisher names, file) to the reason it fails, if it does.
pub type SignatureCheck = Arc<dyn Fn(Vec<String>, String) -> BoxFuture<'static, MainResult<Option<String>>> + Send + Sync>;

type DownloadFuture = Shared<BoxFuture<'static, Result<Vec<String>, CodedError>>>;
type CheckFuture = Shared<BoxFuture<'static, Result<Option<CheckResult>, CodedError>>>;

/// `UpdateCheckResult`.
#[derive(Clone)]
pub struct CheckResult {
    pub is_update_available: bool,
    pub update_info: JsValue,
    pub download: Option<(u64, DownloadFuture)>,
    pub token: Option<CancellationToken>,
}

#[derive(Default)]
struct Helper {
    cache_dir: String,
    file: Option<String>,
    package_file: Option<String>,
    version_info: Option<JsValue>,
    file_info: Option<JsValue>,
    downloaded_file_info: Option<JsValue>,
}

impl Helper {
    fn pending(&self) -> String {
        node_path::join(&[&self.cache_dir, "pending"])
    }
}

#[derive(Default)]
struct State {
    config: Option<EngineConfig>,
    auto_install_on_app_quit: bool,
    check: Option<CheckFuture>,
    download: Option<(u64, DownloadFuture)>,
    next_download_id: u64,
    update_info_and_provider: Option<JsValue>,
    staging_id: Option<String>,
    config_on_disk: Option<Result<JsValue, CodedError>>,
    helper: Option<Helper>,
    quit_and_install_called: bool,
    quit_handler_added: bool,
    /// macOS (Squirrel.Mac's part, mac.rs): the update unpacked and checked, waiting for the quit.
    mac_staged: Option<mac::Staged>,
    /// macOS: its unpacking and check, while it runs or once it has succeeded.
    mac_staging: Option<MacStaging>,
    /// macOS: the update was staged at once (MacUpdater asks Squirrel for it when
    /// `autoInstallOnAppQuit` is on), so any quit installs it, as Squirrel's ShipIt does.
    mac_install_on_quit: bool,
}

type MacStaging = Shared<BoxFuture<'static, Result<mac::Staged, CodedError>>>;

struct Inner {
    env: EngineEnv,
    app: Arc<dyn EngineApp>,
    ops: Arc<dyn InstallOps>,
    http: HttpExecutor,
    signature: SignatureCheck,
    listener: Mutex<Option<Arc<dyn EngineListener>>>,
    install_hook: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    current_version: Result<SemVer, String>,
    state: Mutex<State>,
    /// `checkForUpdatesAndNotify`'s `void it.downloadPromise.then(...)`: a promise nobody handles
    /// per call, rejected when the download fails ([`AutoUpdater::report_unhandled`]).
    unhandled: Mutex<Vec<(u64, DownloadFuture)>>,
}

/// electron-updater's `autoUpdater` (NsisUpdater on Windows, AppImageUpdater on Linux,
/// MacUpdater's check on macOS).
#[derive(Clone)]
pub struct AutoUpdater(Arc<Inner>);

fn main_error(e: &CodedError) -> MainError {
    MainError { message: e.message.clone(), code: e.code.clone() }
}

/// `decodeURIComponent(text)`.
pub fn decode_uri_component(text: &str) -> Result<String, CodedError> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
            match hex {
                Some(b) => {
                    out.push(b);
                    i += 3;
                    continue;
                }
                None => return Err(CodedError { name: "URIError".into(), message: "URI malformed".into(), code: None }),
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|_| CodedError { name: "URIError".into(), message: "URI malformed".into(), code: None })
}

/// `a === b` for the values of a feed and update-info.json.
fn strict_eq(a: &JsValue, b: &JsValue) -> bool {
    match (a, b) {
        (JsValue::Undefined, JsValue::Undefined) | (JsValue::Null, JsValue::Null) => true,
        (JsValue::Bool(x), JsValue::Bool(y)) => x == y,
        (JsValue::Number(x), JsValue::Number(y)) => x == y,
        (JsValue::String(x), JsValue::String(y)) => x == y,
        _ => false,
    }
}

fn file_urls(info: &JsValue) -> String {
    // asArray(updateInfo.files).map(it => it.url).join(", ")
    let files = match info.get("files") {
        JsValue::Array(a) => a.clone(),
        v if v.is_nullish() => vec![],
        v => vec![v.clone()],
    };
    files.iter().map(|f| f.get("url").join_part()).collect::<Vec<_>>().join(", ")
}

fn empty_dir(dir: &str) {
    match std::fs::read_dir(dir) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let p = entry.path();
                // (libuv's calls, ppo-common's `node_fs::rm_blocking`; a failure is ignored as before)
                let options = ppo_common::node_fs::RmOptions { recursive: true, force: true, ..Default::default() };
                let _ = ppo_common::node_fs::rm_blocking(&p, options);
            }
        }
        Err(_) => {
            let _ = ppo_common::fs_stat::create_dir_all(dir);
        }
    }
}

fn hash_file(file: &str) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(file)?;
    let mut hash = Sha512::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = f.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(http::base64_engine::encode(&hash.finalize()))
}

impl AutoUpdater {
    /// `ops`: the system's ([`install::SystemOps`]) or a test's; `signature`: None for
    /// update_signature.rs's check through PowerShell.
    pub fn new(env: EngineEnv, app: Arc<dyn EngineApp>, ops: Arc<dyn InstallOps>, signature: Option<SignatureCheck>) -> Self {
        let signature = signature.unwrap_or_else(|| {
            let (log, now) = (env.log.clone(), env.now.clone());
            Arc::new(move |names: Vec<String>, file: String| {
                let (log, now) = (log.clone(), now.clone());
                async move {
                    let logger = crate::update_signature::SignatureLogger { info: log.info.clone(), warn: log.warn.clone() };
                    let run: &crate::update_signature::ShellRunner = &crate::update_signature::run_in_shell;
                    crate::update_signature::verify_update_signature(&names, &file, &logger, run, &*now).await
                }
                .boxed()
            })
        });
        let current_version = SemVer::from_str(&env.version);
        let http = HttpExecutor::new(&env.accept_language);
        Self(Arc::new(Inner {
            env,
            app,
            ops,
            http,
            signature,
            listener: Mutex::new(None),
            install_hook: Mutex::new(None),
            current_version,
            state: Mutex::new(State { auto_install_on_app_quit: true, ..State::default() }),
            unhandled: Mutex::new(Vec::new()),
        }))
    }

    pub fn set_listener(&self, listener: Arc<dyn EngineListener>) {
        *self.0.listener.lock().unwrap() = Some(listener);
    }

    /// app_updater.rs's wrapper of `install`: called first in every install (AppUpdater's
    /// `mark_install_started`).
    pub fn set_install_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.0.install_hook.lock().unwrap() = Some(Arc::new(hook));
    }

    /// `autoUpdater.autoInstallOnAppQuit = value` (ppo-settings' setup.rs).
    pub fn set_auto_install_on_app_quit(&self, value: bool) {
        self.0.state.lock().unwrap().auto_install_on_app_quit = value;
    }

    fn listener(&self) -> Option<Arc<dyn EngineListener>> {
        self.0.listener.lock().unwrap().clone()
    }

    fn info(&self, m: &str) {
        self.0.env.log.engine_info(m)
    }
    fn warn(&self, m: &str) {
        (self.0.env.log.warn)(m)
    }
    fn log_error(&self, m: &str) {
        (self.0.env.log.error)(m)
    }
    fn debug(&self, m: &str) {
        (self.0.env.log.debug)(m)
    }

    fn config(&self) -> EngineConfig {
        self.0.state.lock().unwrap().config.clone().unwrap_or(EngineConfig {
            auto_install_on_app_quit: true,
            auto_download: true,
            disable_web_installer: false,
            disable_differential_download: false,
            feed_url: String::new(),
            force_dev_update_config: false,
        })
    }

    /// `emit("error", e)`: AppUpdater's own listener logs it.
    fn dispatch_error(&self, e: &CodedError) {
        self.emit_error(e, &e.stack());
    }

    /// `emit("error", e, message)`.
    fn emit_error(&self, e: &CodedError, message: &str) {
        self.log_error(&format!("Error: {}", e.stack()));
        if let Some(l) = self.listener() {
            l.error(e, message);
        }
    }

    fn is_updater_active(&self) -> bool {
        let force = self.config().force_dev_update_config;
        if self.0.env.platform == "linux" {
            let env = self.0.ops.env();
            let has = |k: &str| env.iter().any(|(n, _)| n == k);
            if !has("APPIMAGE") && !force {
                if !has("SNAP") {
                    self.warn("APPIMAGE env is not defined, current application is not an AppImage");
                } else {
                    self.info("SNAP env is defined, updater is disabled");
                }
                return false;
            }
        }
        if !(self.0.env.is_packaged || force) {
            self.info("Skip checkForUpdates because application is not packed and dev update config is not forced");
            return false;
        }
        true
    }

    /// `checkForUpdates()`.
    pub fn check(&self) -> BoxFuture<'static, Result<Option<CheckResult>, CodedError>> {
        if !self.is_updater_active() {
            return async { Ok(None) }.boxed();
        }
        let mut state = self.0.state.lock().unwrap();
        if let Some(running) = state.check.clone() {
            drop(state);
            self.info("Checking for update (already in progress)");
            return running.boxed();
        }
        self.info("Checking for update");
        let this = self.clone();
        let future: CheckFuture = async move {
            let result = this.do_check_for_updates().await;
            this.0.state.lock().unwrap().check = None;
            if let Err(e) = &result {
                this.emit_error(e, &format!("Cannot check for updates: {}", e.stack()));
            }
            result
        }
        .boxed()
        .shared();
        state.check = Some(future.clone());
        drop(state);
        // Started at once, as a promise is.
        let started = future.clone();
        tokio::spawn(async move {
            let _ = started.await;
        });
        future.boxed()
    }

    fn get_or_create_staging_user_id(&self) -> String {
        if let Some(id) = self.0.state.lock().unwrap().staging_id.clone() {
            return id;
        }
        let file = node_path::join(&[&self.0.env.user_data, ".updaterId"]);
        let read = match std::fs::read(&file) {
            Ok(bytes) => {
                let id = String::from_utf8_lossy(&bytes).into_owned();
                if rules::uuid_check(&id) {
                    Some(id)
                } else {
                    self.warn(&format!("Staging user id file exists, but content was invalid: {id}"));
                    None
                }
            }
            Err(e) => {
                let e = NodeError::from_io_read_file(&e, &file);
                if e.code != "ENOENT" {
                    self.warn(&format!("Couldn't read staging user ID, creating a blank one: Error: {}", e.message));
                }
                None
            }
        };
        let id = read.unwrap_or_else(|| {
            let id = rules::uuid_v5(&(self.0.env.random_bytes)(4096));
            self.info(&format!("Generated new staging user ID: {id}"));
            let written = ppo_common::fs_stat::create_dir_all(node_path::dirname(&file)).and_then(|_| std::fs::write(&file, id.as_bytes()));
            if let Err(e) = written {
                self.warn(&format!("Couldn't write out staging user ID: Error: {}", NodeError::from_io(&e, "open", &file).message));
            }
            id
        });
        self.0.state.lock().unwrap().staging_id = Some(id.clone());
        id
    }

    /// The channel file's URL for this check (`Date.now()` in its `noCache`).
    pub fn channel_url(&self) -> Result<(String, Url), CodedError> {
        let base = rules::new_base_url(&self.config().feed_url).map_err(CodedError::type_error)?;
        let env = &self.0.env;
        // An x64 launcher under Rosetta moves to the Apple silicon build.
        let arch = if env.platform == "darwin" && env.arch == "x64" && mac::under_rosetta() { "arm64" } else { &env.arch };
        let file = format!("{}.yml", rules::channel_name(&env.platform, arch));
        let url = rules::new_url_from_base(&file, &base, true, (self.0.env.now)()).map_err(CodedError::type_error)?;
        Ok((file, url))
    }

    async fn get_latest_version(&self) -> Result<JsValue, CodedError> {
        let staging_id = self.get_or_create_staging_user_id();
        let (file, url) = self.channel_url()?;
        let headers = vec![("x-user-staging-id".to_string(), staging_id)];
        // GenericProvider tries ECONNREFUSED again up to 3 times, but Chromium's net errors have no
        // `code`: it never does.
        let raw = match self.0.http.request(&url, &headers, &CancellationToken::default()).await {
            Ok(raw) => raw,
            Err(e) if e.code.as_deref() == Some("HTTP_ERROR_404") => {
                return Err(CodedError::new(format!("Cannot find channel \"{file}\" update info: {}", e.stack()), "ERR_UPDATER_CHANNEL_FILE_NOT_FOUND"))
            }
            Err(e) => return Err(e),
        };
        let Some(raw) = raw else {
            return Err(CodedError::new(
                format!("Cannot parse update info from {file} in the latest release artifacts ({url}): rawData: null"),
                "ERR_UPDATER_INVALID_UPDATE_INFO",
            ));
        };
        yaml::load(&raw).map_err(|e| {
            CodedError::new(
                format!("Cannot parse update info from {file} in the latest release artifacts ({url}): YAMLException: {}, rawData: {raw}", e.0),
                "ERR_UPDATER_INVALID_UPDATE_INFO",
            )
        })
    }

    /// `isUpdateAvailable(updateInfo)` with `os.release()` and the staging id given.
    pub fn is_update_available(&self, info: &JsValue) -> Result<bool, CodedError> {
        if info.is_nullish() {
            let what = if matches!(info, JsValue::Null) { "null" } else { "undefined" };
            return Err(CodedError::type_error(format!("Cannot read properties of {what} (reading 'version')")));
        }
        let version = info.get("version");
        let Some(latest) = SemVer::parse(version) else {
            return Err(CodedError::new(
                format!(
                    "This file could not be downloaded, or the latest version (from update server) does not have a valid semver version: \"{}\"",
                    version.to_js_string()
                ),
                "ERR_UPDATER_INVALID_VERSION",
            ));
        };
        let current = self.0.current_version.as_ref().map_err(|m| CodedError::new(m.clone(), "ERR_UPDATER_INVALID_VERSION"))?;
        if latest.compare(current) == std::cmp::Ordering::Equal {
            return Ok(false);
        }
        if !self.check_if_update_supported(info) {
            return Ok(false);
        }
        if !self.is_staging_match(info) {
            return Ok(false);
        }
        Ok(latest.compare(current) == std::cmp::Ordering::Greater)
    }

    fn check_if_update_supported(&self, info: &JsValue) -> bool {
        let minimum = info.get("minimumSystemVersion");
        let os = &self.0.env.os_release;
        if minimum.truthy() {
            match semver::lt(&JsValue::String(os.clone()), minimum) {
                Ok(true) => {
                    self.info(&format!(
                        "Current OS version {os} is less than the minimum OS version required {} for version {os}",
                        minimum.to_js_string()
                    ));
                    return false;
                }
                Ok(false) => {}
                Err(message) => self.warn(&format!(
                    "Failed to compare current OS version({os}) with minimum OS version({}): {message}",
                    minimum.to_js_string()
                )),
            }
        }
        true
    }

    fn is_staging_match(&self, info: &JsValue) -> bool {
        let raw = info.get("stagingPercentage");
        if raw.is_nullish() {
            return true;
        }
        let Some(percentage) = rules::parse_int(raw) else {
            self.warn(&format!("Staging percentage is NaN: {}", raw.to_js_string()));
            return true;
        };
        let staging = percentage / 100.0;
        let id = self.get_or_create_staging_user_id();
        let share = rules::staging_share(&id);
        self.info(&format!(
            "Staging percentage: {}, percentage: {}, user id: {id}",
            ppo_common::js::number_to_string(staging),
            ppo_common::js::number_to_string(share)
        ));
        share < staging
    }

    async fn do_check_for_updates(&self) -> Result<Option<CheckResult>, CodedError> {
        if let Some(l) = self.listener() {
            l.checking_for_update();
        }
        let info = self.get_latest_version().await?;
        if !self.is_update_available(&info)? {
            let current = self.0.current_version.as_ref().map(|v| v.version.clone()).unwrap_or_default();
            self.info(&format!(
                "Update for version {current} is not available (latest version: {}, downgrade is disallowed).",
                info.get("version").to_js_string()
            ));
            if let Some(l) = self.listener() {
                l.update_not_available(&info);
            }
            return Ok(Some(CheckResult { is_update_available: false, update_info: info, download: None, token: None }));
        }
        self.0.state.lock().unwrap().update_info_and_provider = Some(info.clone());
        self.info(&format!("Found version {} (url: {})", info.get("version").to_js_string(), file_urls(&info)));
        if let Some(l) = self.listener() {
            l.update_available(&info);
        }
        let token = CancellationToken::default();
        let download = if self.config().auto_download { Some(self.download_update(token.clone())?) } else { None };
        Ok(Some(CheckResult { is_update_available: true, update_info: info, download, token: Some(token) }))
    }

    /// `downloadUpdate(cancellationToken)`: the part before its promise (finding the file) can
    /// throw.
    pub fn download_update(&self, token: CancellationToken) -> Result<(u64, DownloadFuture), CodedError> {
        let Some(info) = self.0.state.lock().unwrap().update_info_and_provider.clone() else {
            let e = CodedError::plain("Please check update first");
            self.dispatch_error(&e);
            return Err(e);
        };
        if let Some(running) = self.0.state.lock().unwrap().download.clone() {
            self.info("Downloading update (already in progress)");
            return Ok(running);
        }
        self.info(&format!("Downloading update from {}", file_urls(&info)));
        let base = rules::new_base_url(&self.config().feed_url).map_err(CodedError::type_error)?;
        let files = rules::resolve_files(&info, &base, &self.0.env.arch)?;
        let (extension, file_info) = match self.0.env.platform.as_str() {
            "linux" => ("AppImage", rules::find_file(&files, "AppImage", Some(&["rpm", "deb", "pacman"]), &self.0.env.arch)?),
            "darwin" => {
                // MacUpdater.doDownloadUpdate: the zip of the feed for this Mac's architecture, which
                // Squirrel.Mac's part (mac.rs) then unpacks, checks and installs.
                let is_arm64_mac = mac::is_arm64_mac(&self.0.env.arch, &|m| self.info(m), &|m| self.warn(m), &|m| self.debug(m));
                let files = rules::filter_files_for_arch(&files, is_arm64_mac);
                match rules::find_file(&files, "zip", Some(&["pkg", "dmg"]), &self.0.env.arch)? {
                    Some(file) => ("zip", Some(file)),
                    None => {
                        let listed = JsValue::Array(
                            files
                                .iter()
                                .map(|f| {
                                    let mut o = JsObject::default();
                                    o.set("url", JsValue::String(f.url.to_string()));
                                    o.set("info", f.info.clone());
                                    JsValue::Object(o)
                                })
                                .collect(),
                        );
                        return Err(CodedError::new(format!("ZIP file not provided: {}", rules::safe_stringify_json(&listed)), "ERR_UPDATER_ZIP_FILE_NOT_FOUND"));
                    }
                }
            }
            _ => ("exe", rules::find_file(&files, "exe", None, &self.0.env.arch)?),
        };
        let Some(file_info) = file_info else {
            return Err(CodedError::type_error("Cannot read properties of undefined (reading 'url')"));
        };
        let this = self.clone();
        let id = {
            let mut state = self.0.state.lock().unwrap();
            state.next_download_id += 1;
            state.next_download_id
        };
        let future: DownloadFuture = async move {
            let result = this.execute_download(info.clone(), file_info, extension, token).await;
            this.0.state.lock().unwrap().download = None;
            match result {
                Err(e) if e.is_cancellation() => {
                    // A CancellationError's name is "Error" to whoever catches it.
                    Err(CodedError { name: "Error".into(), ..e })
                }
                Err(e) => {
                    this.dispatch_error(&e);
                    Err(e)
                }
                ok => ok,
            }
        }
        .boxed()
        .shared();
        self.0.state.lock().unwrap().download = Some((id, future.clone()));
        let started = future.clone();
        tokio::spawn(async move {
            let _ = started.await;
        });
        Ok((id, future))
    }

    fn config_on_disk(&self) -> Result<JsValue, CodedError> {
        if let Some(c) = self.0.state.lock().unwrap().config_on_disk.clone() {
            return c;
        }
        let path = &self.0.env.app_update_config_path;
        let loaded = match std::fs::read(path) {
            Ok(bytes) => yaml::load(&String::from_utf8_lossy(&bytes)).map_err(|e| CodedError { name: "YAMLException".into(), message: e.0, code: None }),
            Err(e) => Err(NodeError::from_io_read_file(&e, path).into()),
        };
        self.0.state.lock().unwrap().config_on_disk = Some(loaded.clone());
        loaded
    }

    fn get_or_create_download_helper(&self) -> Result<String, CodedError> {
        if let Some(h) = self.0.state.lock().unwrap().helper.as_ref() {
            return Ok(h.cache_dir.clone());
        }
        let dir_name = self.config_on_disk()?.get("updaterCacheDirName").clone();
        if dir_name.is_nullish() {
            self.log_error("updaterCacheDirName is not specified in app-update.yml Was app build using at least electron-builder 20.34.0?");
        }
        let name = match &dir_name {
            JsValue::String(s) if !s.is_empty() => s.clone(),
            v if v.truthy() => return Err(CodedError::type_error(format!("The \"path\" argument must be of type string. Received {}", v.to_js_string()))),
            _ => self.0.env.app_name.clone(),
        };
        let cache_dir = node_path::join(&[&self.0.env.base_cache_path, &name]);
        self.debug(&format!("updater cache dir: {cache_dir}"));
        let mut state = self.0.state.lock().unwrap();
        if state.helper.is_none() {
            state.helper = Some(Helper { cache_dir: cache_dir.clone(), ..Helper::default() });
        }
        Ok(cache_dir)
    }

    fn with_helper<T>(&self, f: impl FnOnce(&mut Helper) -> T) -> T {
        let mut state = self.0.state.lock().unwrap();
        f(state.helper.get_or_insert_with(Helper::default))
    }

    fn clean_pending(&self) {
        empty_dir(&self.with_helper(|h| h.pending()));
    }

    /// `validateDownloadedPath(updateFile, updateInfo, fileInfo)`.
    fn validate_downloaded_path(&self, update_file: &str, info: &JsValue, file_info: &JsValue) -> Result<Option<String>, CodedError> {
        let same_run = self.with_helper(|h| {
            if h.version_info.is_some() && h.file.as_deref() == Some(update_file) && h.file_info.is_some() {
                Some(is_equal(h.version_info.as_ref().unwrap(), info) && is_equal(h.file_info.as_ref().unwrap(), file_info))
            } else {
                None
            }
        });
        if let Some(equal) = same_run {
            return Ok((equal && std::path::Path::new(update_file).fs_exists()).then(|| update_file.to_string()));
        }
        let Some(cached) = self.get_valid_cached_update_file(file_info)? else { return Ok(None) };
        self.info(&format!("Update has already been downloaded to {update_file})."));
        self.with_helper(|h| h.file = Some(cached.clone()));
        Ok(Some(cached))
    }

    fn get_valid_cached_update_file(&self, file_info: &JsValue) -> Result<Option<String>, CodedError> {
        let pending = self.with_helper(|h| h.pending());
        let info_file = node_path::join(&[&pending, "update-info.json"]);
        if !std::path::Path::new(&info_file).fs_exists() {
            return Ok(None);
        }
        let cached = match std::fs::read(&info_file) {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                // fs-extra's readJson strips a byte order mark.
                let text = text.strip_prefix('\u{FEFF}').unwrap_or(&text).to_string();
                match ppo_settings::js_json::parse(&text) {
                    Ok(_) => match serde_json::from_str::<serde_json::Value>(&text) {
                        Ok(v) => Ok(JsValue::from_json(&v)),
                        Err(e) => Err((None, e.to_string())),
                    },
                    Err(message) => Err((None, format!("{info_file}: {message}"))),
                }
            }
            Err(e) => {
                let e = NodeError::from_io_read_file(&e, &info_file);
                Err((Some(e.code.clone()), e.message))
            }
        };
        let cached = match cached {
            Ok(c) => c,
            Err((code, message)) => {
                let mut line = "No cached update info available".to_string();
                if code.as_deref() != Some("ENOENT") {
                    self.clean_pending();
                    line.push_str(&format!(" (error on read: {message})"));
                }
                self.info(&line);
                return Ok(None);
            }
        };
        if matches!(cached.get("fileName"), JsValue::Null) {
            self.warn("Cached update info is corrupted: no fileName, directory for cached update will be cleaned");
            self.clean_pending();
            return Ok(None);
        }
        let expected = file_info.get("sha512");
        if !strict_eq(expected, cached.get("sha512")) {
            self.info(&format!(
                "Cached update sha512 checksum doesn't match the latest available update. New update must be downloaded. Cached: {}, expected: {}. Directory for cached update will be cleaned",
                cached.get("sha512").to_js_string(),
                expected.to_js_string()
            ));
            self.clean_pending();
            return Ok(None);
        }
        let JsValue::String(name) = cached.get("fileName") else {
            return Err(CodedError::type_error(format!(
                "The \"path\" argument must be of type string. Received {}",
                cached.get("fileName").to_js_string()
            )));
        };
        let update_file = node_path::join(&[&pending, name]);
        if !std::path::Path::new(&update_file).fs_exists() {
            self.info("Cached update file doesn't exist");
            return Ok(None);
        }
        let sha512 = hash_file(&update_file).map_err(|e| CodedError::from(NodeError::from_io(&e, "open", &update_file)))?;
        if expected.as_str() != Some(sha512.as_str()) {
            self.warn(&format!(
                "Sha512 checksum doesn't match the latest available update. New update must be downloaded. Cached: {sha512}, expected: {}",
                expected.to_js_string()
            ));
            self.clean_pending();
            return Ok(None);
        }
        self.with_helper(|h| h.downloaded_file_info = Some(cached));
        Ok(Some(update_file))
    }

    /// `createTempUpdateFile(name, cacheDir)`.
    fn create_temp_update_file(&self, name: &str, dir: &str) -> String {
        let mut counter = 0;
        let mut result = node_path::join(&[dir, name]);
        for _ in 0..3 {
            match ppo_common::node_fs::unlink_sync(std::path::Path::new(&result)) {
                Ok(()) => return result,
                Err(e) if e.code == "ENOENT" => return result,
                Err(e) => {
                    self.warn(&format!("Error on remove temp update file: Error: {}", e.message));
                    result = node_path::join(&[dir, &format!("{counter}-{name}")]);
                    counter += 1;
                }
            }
        }
        result
    }

    /// `executeDownload(taskOptions)` with NsisUpdater's / AppImageUpdater's task and BaseUpdater's done.
    async fn execute_download(&self, info: JsValue, file: ResolvedFile, extension: &str, token: CancellationToken) -> Result<Vec<String>, CodedError> {
        let version = info.get("version").to_js_string();
        let cache_dir = self.get_or_create_download_helper()?;
        let pending = node_path::join(&[&cache_dir, "pending"]);
        ppo_common::fs_stat::create_dir_all(&pending).map_err(|e| CodedError::from(NodeError::from_io(&e, "mkdir", &pending)))?;
        let url_path = decode_uri_component(file.url.path())?;
        let update_file_name = if url_path.to_lowercase().ends_with(&format!(".{}", extension.to_lowercase())) {
            node_path::basename(&url_path)
        } else {
            node_path::basename(&file.info.get("url").to_js_string())
        };
        let mut update_file = node_path::join(&[&pending, &update_file_name]);
        let package_file = file.package_info.as_ref().map(|p| {
            let path = p.get("path").to_js_string();
            let ext = std::path::Path::new(&path).extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_else(|| ".7z".into());
            node_path::join(&[&pending, &format!("package-{version}{ext}")])
        });

        if self.0.env.platform == "darwin" {
            // A new download replaces whatever was staged from an earlier one.
            let mut state = self.0.state.lock().unwrap();
            state.mac_staged = None;
            state.mac_staging = None;
            state.mac_install_on_quit = false;
        }
        if let Some(cached) = self.validate_downloaded_path(&update_file, &info, &file.info)? {
            update_file = cached;
            let files = self.done(&info, &file, &update_file, package_file, &update_file_name, false)?;
            return self.after_done(&info, &update_file, files).await;
        }
        let temp = self.create_temp_update_file(&format!("temp-{update_file_name}"), &pending);
        let outcome = self.task(&info, &file, &temp, package_file.as_deref(), &token).await;
        let outcome = match outcome {
            Ok(()) => self.rename_with_retry(&temp, &update_file).await,
            Err(e) => Err(e),
        };
        if let Err(e) = outcome {
            self.remove_file_if_any(&update_file);
            if e.is_cancellation() {
                self.info("cancelled");
                if let Some(l) = self.listener() {
                    l.update_cancelled(&info);
                }
            }
            return Err(e);
        }
        self.info(&format!("New version {version} has been downloaded to {update_file}"));
        let files = self.done(&info, &file, &update_file, package_file, &update_file_name, true)?;
        self.after_done(&info, &update_file, files).await
    }

    /// The updater's own `done` after the download helper's: BaseUpdater's (Windows, Linux) is in
    /// [`Self::done`]; MacUpdater's is `updateDownloaded`, which answers `[]` once Squirrel.Mac has
    /// the update (here: once it is staged, mac.rs).
    async fn after_done(&self, info: &JsValue, update_file: &str, files: Vec<String>) -> Result<Vec<String>, CodedError> {
        if self.0.env.platform != "darwin" {
            return Ok(files);
        }
        self.mac_update_downloaded(info, update_file).await?;
        Ok(Vec::new())
    }

    /// MacUpdater.updateDownloaded: "update-downloaded" is emitted; with `autoInstallOnAppQuit`
    /// Squirrel.Mac is asked for the update at once (its download from MacUpdater's proxy, the
    /// unpacking, the signature check: here [`mac::stage`]) and the answer waits for it, so a failure
    /// there rejects the download; without, the update is staged when it is installed.
    async fn mac_update_downloaded(&self, info: &JsValue, update_file: &str) -> Result<(), CodedError> {
        let mut event = match info {
            JsValue::Object(o) => o.clone(),
            _ => JsObject::default(),
        };
        event.set("downloadedFile", JsValue::String(update_file.to_string()));
        if let Some(l) = self.listener() {
            l.update_downloaded(&JsValue::Object(event));
        }
        let auto = {
            let mut state = self.0.state.lock().unwrap();
            state.mac_install_on_quit = state.auto_install_on_app_quit;
            state.auto_install_on_app_quit
        };
        if !auto {
            return Ok(());
        }
        self.mac_staging(update_file.to_string()).await.map(|_| ())
    }

    /// The staging of `zip` (mac.rs `stage`), started once and shared by whoever waits for it.
    /// Squirrel's error is logged at warn and emitted (MacUpdater's `nativeUpdater.on("error")`).
    fn mac_staging(&self, zip: String) -> MacStaging {
        let mut state = self.0.state.lock().unwrap();
        if let Some(running) = state.mac_staging.clone() {
            return running;
        }
        let this = self.clone();
        let future: MacStaging = async move {
            let cache_dir = this.with_helper(|h| h.cache_dir.clone());
            let target = mac::running_bundle(&this.0.env.resources_path);
            this.info(&format!("Staging the update {zip} to replace {}", target.display()));
            let result = tokio::task::spawn_blocking(move || mac::stage(std::path::Path::new(&zip), std::path::Path::new(&cache_dir), &target))
                .await
                .unwrap_or_else(|e| Err(CodedError::plain(e.to_string())));
            let mut state = this.0.state.lock().unwrap();
            match &result {
                Ok(staged) => {
                    state.mac_staged = Some(staged.clone());
                    drop(state);
                    this.info(&format!("The update is staged: {}", staged.app.display()));
                }
                Err(e) => {
                    state.mac_staging = None;
                    drop(state);
                    this.warn(&e.stack());
                    this.emit_error(e, &e.stack());
                }
            }
            result
        }
        .boxed()
        .shared();
        state.mac_staging = Some(future.clone());
        drop(state);
        let started = future.clone();
        tokio::spawn(async move {
            let _ = started.await;
        });
        future
    }

    /// MacUpdater.handleUpdateDownloaded with `autoRunAppAfterInstall`: Squirrel's quitAndInstall
    /// (the installer started to put the new app in place and open it once the launcher has ended),
    /// `before-quit-for-update`, the quit.
    fn mac_install_and_quit(&self, staged: &mac::Staged) {
        let cache_dir = self.with_helper(|h| h.cache_dir.clone());
        self.info(&format!("Installing {} over {} after the quit, then opening it", staged.app.display(), staged.target.display()));
        if let Err(e) = mac::spawn_install(&*self.0.ops, staged, true, std::path::Path::new(&cache_dir)) {
            self.0.state.lock().unwrap().quit_and_install_called = false;
            self.dispatch_error(&e);
            return;
        }
        let app = self.0.app.clone();
        tokio::spawn(async move {
            app.before_quit_for_update();
            app.quit();
        });
    }

    fn remove_file_if_any(&self, update_file: &str) {
        self.with_helper(|h| {
            h.file = None;
            h.package_file = None;
            h.version_info = None;
            h.file_info = None;
        });
        self.clean_pending();
        let _ = ppo_common::node_fs::unlink_sync(std::path::Path::new(update_file));
    }

    async fn rename_with_retry(&self, from: &str, to: &str) -> Result<(), CodedError> {
        let mut retries = 60;
        loop {
            match ppo_common::node_fs::rename_sync(std::path::Path::new(from), std::path::Path::new(to)) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    if e.code == "EBUSY" && retries > 0 {
                        retries -= 1;
                        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                        continue;
                    }
                    if e.code != "EBUSY" {
                        self.warn(&format!("Cannot rename temp file to final file: {}", e.message));
                    }
                    return Err(e.into());
                }
            }
        }
    }

    async fn task(&self, info: &JsValue, file: &ResolvedFile, destination: &str, package_file: Option<&str>, token: &CancellationToken) -> Result<(), CodedError> {
        let config = self.config();
        let version = info.get("version").to_js_string();
        if self.0.env.platform == "darwin" {
            // MacUpdater's task: a differential download from the cached update.zip when there is
            // one and it is not disabled (the launcher disables it), else the whole zip.
            let cached = node_path::join(&[&self.with_helper(|h| h.cache_dir.clone()), "update.zip"]);
            if !std::path::Path::new(&cached).fs_exists() {
                self.info("Unable to locate previous update.zip for differential download (is this first install?), falling back to full download");
            }
        } else if self.0.env.platform == "linux" {
            if !self.0.ops.env().iter().any(|(k, _)| k == "APPIMAGE") {
                return Err(CodedError::new("APPIMAGE env is not defined", "ERR_UPDATER_OLD_FILE_NOT_FOUND"));
            }
        } else {
            let is_web_installer = file.package_info.is_some() && package_file.is_some();
            if is_web_installer && config.disable_web_installer {
                return Err(CodedError::new(format!("Unable to download new version {version}. Web Installers are disabled"), "ERR_UPDATER_WEB_INSTALLER_DISABLED"));
            }
            if !is_web_installer && !config.disable_web_installer {
                self.warn("disableWebInstaller is set to false, you should set it to true if you do not plan on using a web installer. This will default to true in a future version.");
            }
        }
        // Differential downloads are off in the launcher (disableDifferentialDownload): the full file.
        let listener = self.listener();
        let options = DownloadOptions {
            headers: vec![("accept".to_string(), "*/*".to_string())],
            sha2: file.info.get("sha2").clone(),
            sha512: file.info.get("sha512").clone(),
            on_progress: listener.map(|l| Arc::new(move |p: DownloadProgress| l.download_progress(&p)) as Arc<dyn Fn(DownloadProgress) + Send + Sync>),
            token: token.clone(),
            now: self.0.env.now.clone(),
        };
        self.0.http.download(&file.url, destination, &options).await?;
        if self.0.env.platform == "darwin" {
            // No signature check here: the new app's code signature is checked when it is staged.
            return Ok(());
        }
        if self.0.env.platform == "linux" {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(destination, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| CodedError::from(NodeError::from_io(&e, "chmod", destination)))?;
            }
            return Ok(());
        }
        // NsisUpdater.verifySignature: publisherName of app-update.yml.
        let publisher = match self.config_on_disk() {
            Ok(c) => c.get("publisherName").clone(),
            Err(e) if e.code.as_deref() == Some("ENOENT") => JsValue::Null,
            Err(e) => return Err(e),
        };
        if !publisher.is_nullish() {
            let names: Vec<String> = match &publisher {
                JsValue::Array(a) => a.iter().map(JsValue::to_js_string).collect(),
                v => vec![v.to_js_string()],
            };
            let status = (self.0.signature)(names, destination.to_string()).await.map_err(|e| CodedError { name: "Error".into(), message: e.message, code: e.code })?;
            if let Some(status) = status {
                self.remove_file_if_any(destination);
                return Err(CodedError::new(format!("New version {version} is not signed by the application owner: {status}"), "ERR_UPDATER_INVALID_SIGNATURE"));
            }
        }
        Ok(())
    }

    fn done(&self, info: &JsValue, file: &ResolvedFile, update_file: &str, package_file: Option<String>, name: &str, save: bool) -> Result<Vec<String>, CodedError> {
        let mut downloaded = JsObject::default();
        downloaded.set("fileName", JsValue::String(name.to_string()));
        downloaded.set("sha512", file.info.get("sha512").clone());
        downloaded.set("isAdminRightsRequired", JsValue::Bool(matches!(file.info.get("isAdminRightsRequired"), JsValue::Bool(true))));
        let downloaded = JsValue::Object(downloaded);
        let pending = self.with_helper(|h| {
            h.file = Some(update_file.to_string());
            h.package_file = package_file.clone();
            h.version_info = Some(info.clone());
            h.file_info = Some(file.info.clone());
            h.downloaded_file_info = Some(downloaded.clone());
            h.pending()
        });
        if save {
            // fs-extra's outputJson: JSON.stringify and a line end.
            let info_file = node_path::join(&[&pending, "update-info.json"]);
            let text = json_stringify(&downloaded, "", &|_, _| None).unwrap_or_default() + "\n";
            ppo_common::fs_stat::create_dir_all(&pending)
                .and_then(|_| std::fs::write(&info_file, text))
                .map_err(|e| CodedError::from(NodeError::from_io(&e, "open", &info_file)))?;
        }
        // BaseUpdater's done (MacUpdater has its own: `after_done`).
        if self.0.env.platform != "darwin" {
            let mut event = match info {
                JsValue::Object(o) => o.clone(),
                _ => JsObject::default(),
            };
            event.set("downloadedFile", JsValue::String(update_file.to_string()));
            if let Some(l) = self.listener() {
                l.update_downloaded(&JsValue::Object(event));
            }
            self.add_quit_handler();
        }
        let cache_dir = self.with_helper(|h| h.cache_dir.clone());
        let current = node_path::join(&[&pending, "current.blockmap"]);
        if std::path::Path::new(&current).fs_exists() {
            let blockmap = node_path::join(&[&cache_dir, "current.blockmap"]);
            let _ = ppo_common::node_fs::copy_file_sync(std::path::Path::new(&current), std::path::Path::new(&blockmap), 0);
        }
        Ok(match package_file {
            Some(p) => vec![update_file.to_string(), p],
            None => vec![update_file.to_string()],
        })
    }

    fn add_quit_handler(&self) {
        let mut state = self.0.state.lock().unwrap();
        if state.quit_handler_added || !state.auto_install_on_app_quit {
            return;
        }
        state.quit_handler_added = true;
    }

    /// The app's "quit" event with its exit code (BaseUpdater's quit handler, once added).
    pub fn on_app_quit(&self, exit_code: i32) {
        if self.0.env.platform == "darwin" {
            // Squirrel.Mac: an update staged at its download (autoInstallOnAppQuit) is installed
            // when the app ends, whatever its exit code; one asked for by quitAndInstall already is.
            let (called, staged, on_quit) = {
                let s = self.0.state.lock().unwrap();
                (s.quit_and_install_called, s.mac_staged.clone(), s.mac_install_on_quit)
            };
            if let (false, Some(staged), true) = (called, staged, on_quit) {
                let cache_dir = self.with_helper(|h| h.cache_dir.clone());
                self.info(&format!("Installing {} over {} after the quit", staged.app.display(), staged.target.display()));
                if let Err(e) = mac::spawn_install(&*self.0.ops, &staged, false, std::path::Path::new(&cache_dir)) {
                    self.dispatch_error(&e);
                }
            }
            return;
        }
        let (added, called, auto) = {
            let s = self.0.state.lock().unwrap();
            (s.quit_handler_added, s.quit_and_install_called, s.auto_install_on_app_quit)
        };
        if !added {
            return;
        }
        if called {
            self.info("Update installer has already been triggered. Quitting application.");
            return;
        }
        if !auto {
            self.info("Update will not be installed on quit because autoInstallOnAppQuit is set to false.");
            return;
        }
        if exit_code != 0 {
            self.info(&format!("Update will be not installed on quit because application is quitting with exit code {exit_code}"));
            return;
        }
        self.info("Auto install update on quit");
        self.install(true, false);
    }

    /// `install(isSilent, isForceRunAfter)` (with app_updater.rs's mark first).
    pub fn install(&self, is_silent: bool, is_force_run_after: bool) -> bool {
        if let Some(hook) = self.0.install_hook.lock().unwrap().clone() {
            hook();
        }
        if self.0.state.lock().unwrap().quit_and_install_called {
            self.warn("install call ignored: quitAndInstallCalled is set to true");
            return false;
        }
        let (installer, package_file, admin) = self.with_helper(|h| {
            (h.file.clone(), h.package_file.clone(), h.downloaded_file_info.as_ref().map(|i| i.get("isAdminRightsRequired").truthy()))
        });
        let (Some(installer), Some(admin)) = (installer, admin) else {
            self.dispatch_error(&CodedError::plain("No update filepath provided, can't quit and install"));
            return false;
        };
        self.0.state.lock().unwrap().quit_and_install_called = true;
        self.info(&format!("Install: isSilent: {is_silent}, isForceRunAfter: {is_force_run_after}"));
        let this = self.clone();
        let info = |m: &str| this.info(m);
        let warn = |m: &str| this.warn(m);
        let error = |e: &CodedError| this.dispatch_error(e);
        let renamed = |p: &str| {
            if let Some(l) = this.listener() {
                l.appimage_filename_updated(p);
            }
        };
        let events = InstallEvents { info: &info, warn: &warn, error: &error, appimage_filename_updated: &renamed };
        let ops = &*self.0.ops;
        if self.0.env.platform == "linux" {
            let env = ops.env();
            let answer = install::keep_appimage_name(ops, &warn, Some(&installer), &env, |path| install::appimage_do_install(ops, &events, path, is_force_run_after));
            return match answer {
                Ok(b) => b,
                Err(e) => {
                    self.dispatch_error(&e);
                    false
                }
            };
        }
        install::nsis_do_install(ops, &events, Some(&installer), package_file.as_deref(), &self.0.env.resources_path, is_silent, is_force_run_after, admin)
    }
}

impl UpdateEngine for AutoUpdater {
    fn configure(&self, config: EngineConfig) {
        let mut state = self.0.state.lock().unwrap();
        state.auto_install_on_app_quit = config.auto_install_on_app_quit;
        state.config = Some(config);
    }

    fn has_install(&self) -> bool {
        self.0.env.platform != "darwin"
    }

    fn check_for_updates(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        let check = self.check();
        async move {
            let result = check.await.map_err(|e| main_error(&e))?;
            Ok(result.map(to_engine_check))
        }
        .boxed()
    }

    fn check_for_updates_and_notify(&self) -> BoxFuture<'static, MainResult<Option<EngineCheck>>> {
        let check = self.check();
        let this = self.clone();
        async move {
            let result = check.await.map_err(|e| main_error(&e))?;
            match result.as_ref().and_then(|r| r.download.clone()) {
                None => this.debug("checkForUpdatesAndNotify called, downloadPromise is null"),
                Some((id, download)) => {
                    let version = result.as_ref().map(|r| r.update_info.get("version").to_js_string()).unwrap_or_default();
                    // `void it.downloadPromise.then(notify)`: a rejection of the download rejects a
                    // promise nobody handles, which the log's error handler logs once the download's watcher
                    // has reacted (`report_unhandled_rejections`, called by app_updater.rs' watcher
                    // of this download, which every download the launcher's checks get has).
                    this.0.unhandled.lock().unwrap().push((id, download.clone()));
                    let this = this.clone();
                    tokio::spawn(async move {
                        if download.await.is_ok() {
                            let (title, body) = rules::format_download_notification(&version, &this.0.env.app_name);
                            this.0.app.show_notification(&title, &body);
                        }
                    });
                }
            }
            Ok(result.map(to_engine_check))
        }
        .boxed()
    }

    fn quit_and_install(&self, is_silent: bool, is_force_run_after: bool) {
        if self.0.env.platform == "darwin" {
            // MacUpdater.quitAndInstall: with the update staged, install and quit at once; else as
            // soon as it is (staged now if autoInstallOnAppQuit had not staged it already).
            let (called, staged) = {
                let mut s = self.0.state.lock().unwrap();
                let was = s.quit_and_install_called;
                s.quit_and_install_called = true;
                (was, s.mac_staged.clone())
            };
            if called {
                self.warn("install call ignored: quitAndInstallCalled is set to true");
                return;
            }
            if let Some(staged) = staged {
                self.mac_install_and_quit(&staged);
                return;
            }
            let Some(zip) = self.with_helper(|h| h.file.clone()) else {
                self.0.state.lock().unwrap().quit_and_install_called = false;
                self.dispatch_error(&CodedError::plain("No update filepath provided, can't quit and install"));
                return;
            };
            let staging = self.mac_staging(zip);
            let this = self.clone();
            tokio::spawn(async move {
                match staging.await {
                    Ok(staged) => this.mac_install_and_quit(&staged),
                    Err(_) => this.0.state.lock().unwrap().quit_and_install_called = false,
                }
            });
            return;
        }
        self.info("Install on explicit quitAndInstall");
        // autoRunAppAfterInstall is true.
        let installed = self.install(is_silent, if is_silent { is_force_run_after } else { true });
        if installed {
            let app = self.0.app.clone();
            tokio::spawn(async move {
                app.before_quit_for_update();
                app.quit();
            });
        } else {
            self.0.state.lock().unwrap().quit_and_install_called = false;
        }
    }

    fn report_unhandled_rejections(&self, download_id: u64) {
        self.report_unhandled(download_id);
    }

    fn close_connections(&self) -> BoxFuture<'static, Result<(), String>> {
        self.0.http.close_all_connections();
        async { Ok(()) }.boxed()
    }
}

impl AutoUpdater {
    /// The unhandled rejections of download `id` that have come (its `.then`s of
    /// `checkForUpdatesAndNotify` once it failed): the log's error handler (electron-log's
    /// `log.errorHandler.startCatching()`) writes `logFn("Unhandled rejection", error)` with the
    /// default logger's `error`, unscoped, the Error as its stack. Those of a download that ended well
    /// are dropped, those of one still running kept.
    fn report_unhandled(&self, id: u64) {
        let mut due: Vec<CodedError> = Vec::new();
        self.0.unhandled.lock().unwrap().retain(|(of, download)| {
            if *of != id {
                return true;
            }
            match download.peek() {
                None => true,
                Some(Ok(_)) => false,
                Some(Err(e)) => {
                    due.push(e.clone());
                    false
                }
            }
        });
        for e in due {
            self.log_error(&format!("Unhandled rejection {}", e.stack()));
        }
    }
}

fn to_engine_check(result: CheckResult) -> EngineCheck {
    EngineCheck {
        is_update_available: result.is_update_available,
        download: result.download.map(|(id, future)| {
            let token = result.token.clone().unwrap_or_default();
            EngineDownload {
                id,
                promise: future.map(|r| r.map(|_| ()).map_err(|e| e.message)).boxed().shared(),
                cancel: Arc::new(move || token.cancel()),
            }
        }),
    }
}
