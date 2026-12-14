//! local_installation.ts: `LocalDolphinInstallation`, a Dolphin build already on disk.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use crate::brawl_save::nand_root_for;
use crate::error::{InstallError, InstallResult};
use crate::execute_command::execute_command;
use crate::fsx;
use crate::pplus_release::not_project_plus_card;
use crate::BoxFuture;
use futures::future::{FutureExt, Shared};
use ppo_common::copy_file::{copy_file_with_progress, CopyOptions};
use ppo_common::js;
use ppo_common::product::{DOLPHIN_ONLINE_DIR, PPLUS_NETPLAY_LAUNCHER_DOL};
use ppo_core::Scope;
use ppo_dolphin_base::app_image_env::app_image_env::sanitize_app_image_env;
use ppo_dolphin_base::brawl_online_build::SILENT_DOLPHIN_VERSION;
use ppo_dolphin_base::config::config::{
    add_game_path, get_chat_key, get_online_settings, set_chat_key, set_default_iso, set_online_settings, PartialSyncedDolphinSettings,
    SyncedDolphinSettings,
};
use ppo_dolphin_base::config::ini_file::IniFile;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::types::{DolphinInstallation, DolphinLaunchType, DownloadAndInstallOptions, ValidateOptions};
use ppo_dolphin_base::DolphinResult;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const LOG: Scope = Scope::new("dolphin/localInstallation");

// taken from https://semver.org/#is-there-a-suggested-regular-expression-regex-to-check-a-semver-string
const SEMVER_REGEX: &str = r"(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-((?:0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?";

/// Folders of a template User folder that are never copied (logs, caches, P+ HD textures).
const TEMPLATE_SKIP: [&str; 7] = ["Cache", "Logs", "Load", "Dump", "ScreenShots", "StateSaves", "Shaders"];

/// A listener of a seed's progress (`ByteProgress`: `(done, total)`).
pub type SeedProgress = Arc<dyn Fn(u64, u64) + Send + Sync>;

type SeedFuture = Shared<BoxFuture<'static, InstallResult<()>>>;

/// One seed in flight: its result, its listeners and the last progress it reported.
struct Seed {
    promise: Mutex<Option<SeedFuture>>,
    listeners: Mutex<Vec<(u64, SeedProgress)>>,
    last: Mutex<Option<(u64, u64)>>,
}

/// Seeds in flight, by User folder. Start-up asks for the User folder from two places at once (the
/// Dolphin set-up and the theme extraction); both wait for the same copy and both get its progress.
fn seeds() -> &'static Mutex<HashMap<String, Arc<Seed>>> {
    static SEEDS: OnceLock<Mutex<HashMap<String, Arc<Seed>>>> = OnceLock::new();
    SEEDS.get_or_init(Default::default)
}

fn next_listener_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// A Dolphin build already on disk (our Dolphin fork), used for both netplay and playback.
/// Replaces Slippi's Ishiiruka/mainline installations, which download Slippi's builds into
/// userData.
///
/// - Executable: from Settings, defaulting to the dev build or the netplay folder (see paths).
/// - User folder: `<install>/User` when the build is portable (`portable.txt` next to the binary,
///   Dolphin's own rule and Slippi's Windows layout), else `<data_folder>/User`: the netplay folder
///   (`<userData>/netplay` or where Settings moved it) or `<userData>/playback`. Dolphin is always
///   started with `-u <User folder>`, so the location is explicit.
#[derive(Debug, Clone)]
pub struct LocalDolphinInstallation {
    pub installation_folder: String,
    dolphin_launch_type: DolphinLaunchType,
    executable_path: String,
    user_folder: String,
    user_template: Option<String>,
    /// settings/default_settings.ts `rootSlpPath`, which config.ts `getOnlineSettings` reads for
    /// a Dolphin.ini without `ReplayDir` (see PORT_NOTES.md, Needs from others).
    default_root_slp_path: String,
}

impl LocalDolphinInstallation {
    pub fn new(
        dolphin_launch_type: DolphinLaunchType,
        executable_path: &str,
        data_folder: &str,
        user_template: Option<&str>,
        portable: bool,
    ) -> Self {
        let installation_folder = installation_folder_of(executable_path);
        let user_folder =
            if portable { node_path::join(&[&installation_folder, "User"]) } else { node_path::join(&[data_folder, "User"]) };
        Self {
            installation_folder,
            dolphin_launch_type,
            executable_path: executable_path.to_owned(),
            user_folder,
            user_template: user_template.map(str::to_owned),
            default_root_slp_path: String::new(),
        }
    }

    /// The default replay folder `get_settings` answers for a Dolphin.ini without `ReplayDir`.
    pub fn with_default_root_slp_path(mut self, default_root_slp_path: impl Into<String>) -> Self {
        self.default_root_slp_path = default_root_slp_path.into();
        self
    }

    /// True if `portable.txt` sits next to the binary (Dolphin then uses `<install>/User`).
    pub async fn is_portable(executable_path: &str) -> bool {
        fsx::exists(&node_path::join(&[&installation_folder_of(executable_path), "portable.txt"])).await
    }

    pub fn user_folder(&self) -> &str {
        &self.user_folder
    }

    pub fn sys_folder(&self) -> String {
        sys_folder_for(&self.executable_path, &self.installation_folder, ppo_core::Platform::current())
    }

    /// P+'s netplay launcher DOL inside the User folder.
    pub fn netplay_launcher_dol(&self) -> String {
        node_path::join(&[&self.user_folder, "Launcher", PPLUS_NETPLAY_LAUNCHER_DOL])
    }

    /// The user's P+ SD card in the User folder. Only read: Play boots a patched copy (sd_card).
    pub fn sd_card_image(&self) -> String {
        node_path::join(&[&self.user_folder, "Wii", "sd.raw"])
    }

    pub async fn find_dolphin_executable(&self) -> InstallResult<String> {
        if !fsx::exists(&self.executable_path).await {
            return Err(InstallError::new(format!(
                "No {} Dolphin found at: {}. Set the Dolphin executable in Settings > Dolphin.",
                self.dolphin_launch_type.as_str(),
                self.executable_path
            )));
        }
        Ok(self.executable_path.clone())
    }

    /// Command line arguments that select this installation's User folder.
    pub fn user_args(&self) -> Vec<String> {
        vec!["-u".to_owned(), self.user_folder.clone()]
    }

    /// Makes sure the User folder exists. A new one is seeded from the template (if configured, in
    /// development) so P+'s launcher DOLs and SD card are in place. That copies ~2 GB, so it
    /// reports the bytes copied. Each file is copied to `<name>.partial` and renamed, so an
    /// interrupted seed leaves no truncated file, and the next start copies what is still missing.
    pub async fn ensure_user_folder(&self, on_progress: Option<SeedProgress>) -> InstallResult<()> {
        fsx::mkdir_p(&self.user_folder).await?;
        let Some(template) = self.user_template.clone() else {
            return Ok(());
        };
        let key = node_path::resolve(&[&self.user_folder]);
        let seed = {
            let mut all = seeds().lock().unwrap();
            match all.get(&key) {
                Some(seed) => seed.clone(),
                None => {
                    let seed = Arc::new(Seed { promise: Mutex::new(None), listeners: Mutex::default(), last: Mutex::default() });
                    let (this, key_in, seed_in) = (self.clone(), key.clone(), seed.clone());
                    let task = tokio::spawn(async move {
                        let report: SeedProgress = {
                            let seed = seed_in.clone();
                            Arc::new(move |done, total| {
                                *seed.last.lock().unwrap() = Some((done, total));
                                let listeners: Vec<SeedProgress> = seed.listeners.lock().unwrap().iter().map(|(_, l)| l.clone()).collect();
                                for listener in listeners {
                                    listener(done, total);
                                }
                            })
                        };
                        let result = this.seed_from_template(&template, report).await;
                        // (.finally(() => seeds.delete(key)))
                        seeds().lock().unwrap().remove(&key_in);
                        result
                    });
                    let promise: BoxFuture<'static, InstallResult<()>> =
                        Box::pin(async move { task.await.unwrap_or_else(|err| Err(InstallError::new(err.to_string()))) });
                    *seed.promise.lock().unwrap() = Some(promise.shared());
                    all.insert(key.clone(), seed.clone());
                    seed
                }
            }
        };
        let mut id = None;
        if let Some(on_progress) = on_progress {
            let listener_id = next_listener_id();
            seed.listeners.lock().unwrap().push((listener_id, on_progress.clone()));
            id = Some(listener_id);
            let last = *seed.last.lock().unwrap();
            if let Some((done, total)) = last {
                on_progress(done, total);
            }
        }
        let promise = seed.promise.lock().unwrap().clone().expect("the seed's promise");
        let result = promise.await;
        if let Some(id) = id {
            seed.listeners.lock().unwrap().retain(|(listener_id, _)| *listener_id != id);
        }
        result
    }

    async fn seed_from_template(&self, template: &str, on_progress: SeedProgress) -> InstallResult<()> {
        if fsx::exists(&self.netplay_launcher_dol()).await && fsx::exists(&self.sd_card_image()).await {
            return Ok(());
        }
        if !fsx::exists(template).await {
            LOG.warn(format!("Dolphin User template not found: {template}"));
            return Ok(());
        }
        LOG.info(format!("Seeding Dolphin User folder {} from {template}", self.user_folder));
        let started = js::date_now();
        // Every template file that is not in the User folder yet (existing files are never replaced).
        struct File {
            from: String,
            to: String,
            size: u64,
        }
        fn walk(from: String, to: String, files: &mut Vec<File>) -> BoxFuture<'_, InstallResult<()>> {
            Box::pin(async move {
                let st = fsx::lstat(&from).await?;
                if st.is_dir() {
                    fsx::mkdir_p(&to).await?;
                    for child in fsx::readdir(&from).await? {
                        walk(node_path::join(&[&from, &child]), node_path::join(&[&to, &child]), files).await?;
                    }
                } else if st.is_file() && !fsx::exists(&to).await {
                    files.push(File { from, to, size: st.len() });
                }
                Ok(())
            })
        }
        let mut files = Vec::new();
        for entry in fsx::readdir(template).await? {
            if !TEMPLATE_SKIP.contains(&entry.as_str()) {
                walk(node_path::join(&[template, &entry]), node_path::join(&[&self.user_folder, &entry]), &mut files).await?;
            }
        }
        let total: u64 = files.iter().map(|f| f.size).sum();
        let reported = Arc::new(Mutex::new(0u64));
        let report = {
            let reported = reported.clone();
            move |done: u64| {
                // Monotonic and capped, also if a template file changes size while it is copied.
                let now = {
                    let mut reported = reported.lock().unwrap();
                    *reported = done.max(*reported).min(total);
                    *reported
                };
                on_progress(now, total);
            }
        };
        report(0);
        let mut done = 0u64;
        for f in &files {
            let partial = format!("{}.partial", f.to);
            let report_in = report.clone();
            let base = done;
            copy_file_with_progress::<InstallError>(
                &f.from,
                &partial,
                CopyOptions {
                    on_progress: Some(Box::new(move |d, _| {
                        report_in(base + d);
                        Ok(())
                    })),
                    ..CopyOptions::default()
                },
            )
            .await?;
            fsx::rename(&partial, &f.to).await?;
            done += f.size;
            report(done);
        }
        LOG.info(format!(
            "Seeded {} files ({total} bytes) in {} s",
            files.len(),
            js::to_fixed((js::date_now() - started) / 1000.0, 1)
        ));
        Ok(())
    }

    /// Fails with a player-facing error if P+'s files are missing from the User folder.
    pub async fn assert_project_plus_files(&self) -> InstallResult<()> {
        let sd = self.sd_card_image();
        let mut missing: Vec<String> = Vec::new();
        if !fsx::exists(&self.netplay_launcher_dol()).await {
            missing.push(node_path::join(&["Launcher", PPLUS_NETPLAY_LAUNCHER_DOL]));
        }
        if !fsx::exists(&sd).await {
            missing.push(node_path::join(&["Wii", "sd.raw"]));
        }
        if !missing.is_empty() {
            return Err(InstallError::new(format!(
                "Project+ files are missing from the Dolphin User folder ({}): {}. They are downloaded from Project+'s official release when the launcher starts; check your connection and restart the launcher.",
                self.user_folder,
                missing.join(", ")
            )));
        }
        if not_project_plus_card(&sd).await.is_some() {
            return Err(InstallError::new(format!(
                "The SD card {sd} is not Project+'s. The launcher gets Project+'s card from Project+'s official release when it starts; check your connection and restart the launcher."
            )));
        }
        Ok(())
    }

    /// "Hard reset": removes Dolphin's configuration and caches from the User folder. The P+ files
    /// (`Wii/` with the SD card and saves, `Launcher/`) are kept, since they hold the user's data
    /// and cannot be re-downloaded by the launcher.
    pub async fn reset_user_folder(&self) -> InstallResult<()> {
        for name in ["Config", "GameSettings", "Cache", "Logs", DOLPHIN_ONLINE_DIR] {
            fsx::rm_rf(&node_path::join(&[&self.user_folder, name])).await?;
        }
        self.ensure_user_folder(None).await
    }

    pub async fn clear_cache(&self) -> InstallResult<()> {
        let cache_folder = node_path::join(&[&self.user_folder, "Cache"]);
        fsx::rm_rf(&cache_folder).await
    }

    pub async fn import_config(&self, from_path: &str) -> InstallResult<()> {
        let new_user_folder = self.user_folder.clone();
        fsx::mkdir_p(&self.user_folder).await?;
        let old_user_folder = node_path::join(&[from_path, "User"]);

        if !fsx::exists(&old_user_folder).await {
            return Ok(());
        }

        fsx::copy_tree(&old_user_folder, &new_user_folder, true).await?;

        // we shouldn't keep the old cache folder since it might be out of date
        self.clear_cache().await
    }

    /// No download yet: only checks that the configured build exists.
    pub async fn validate(&self, on_complete: &(dyn Fn() + Send + Sync)) -> InstallResult<()> {
        self.find_dolphin_executable().await?;
        self.ensure_user_folder(None).await?;
        on_complete();
        Ok(())
    }

    pub async fn download_and_install(&self) -> InstallResult<()> {
        Err(InstallError::new("Dolphin downloads are not available yet. Set the Dolphin executable in Settings > Dolphin."))
    }

    fn dolphin_ini_path(&self) -> String {
        node_path::join(&[&self.user_folder, "Config", "Dolphin.ini"])
    }

    pub async fn add_game_path(&self, game_dir: &str) -> InstallResult<()> {
        let ini = self.dolphin_ini_path();
        IniFile::modify(&ini, |mut ini_file| async move { add_game_path(&mut ini_file, game_dir).await })
            .await
            .map_err(|err| InstallError::io(&err, "open", &ini))
    }

    /// Sets `[Core] DefaultISO`, which P+'s launcher DOL boots after applying its codes.
    pub async fn set_default_iso(&self, iso_path: &str) -> InstallResult<()> {
        let ini = self.dolphin_ini_path();
        IniFile::modify(&ini, |mut ini_file| async move { set_default_iso(&mut ini_file, iso_path).await })
            .await
            .map_err(|err| InstallError::io(&err, "open", &ini))
    }

    /// The NAND Dolphin uses with this User folder (`[General] NANDRootPath`, else `<User>/Wii`).
    pub async fn nand_root(&self) -> String {
        let ini_file = IniFile::init(&self.dolphin_ini_path()).await;
        let configured = ini_file.get_section("General").map(|section| section.get("NANDRootPath", ""));
        nand_root_for(&self.user_folder, configured.as_deref())
    }

    pub async fn get_settings(&self) -> SyncedDolphinSettings {
        let mut ini_file = IniFile::init(&self.dolphin_ini_path()).await;
        get_online_settings(&mut ini_file, &self.default_root_slp_path)
    }

    pub async fn update_settings(&self, options: &PartialSyncedDolphinSettings) -> InstallResult<()> {
        let ini = self.dolphin_ini_path();
        IniFile::modify(&ini, |mut ini_file| async move { set_online_settings(&mut ini_file, options).await })
            .await
            .map_err(|err| InstallError::io(&err, "open", &ini))
    }

    /// The key that opens the chat box (dolphin/config/config.ts getChatKey).
    pub async fn get_chat_key(&self) -> String {
        let hotkeys_ini = node_path::join(&[&self.user_folder, "Config", "Hotkeys.ini"]);
        get_chat_key(&IniFile::init(&self.dolphin_ini_path()).await, &IniFile::init(&hotkeys_ini).await)
    }

    pub async fn set_chat_key(&self, expression: &str) -> InstallResult<()> {
        let ini = self.dolphin_ini_path();
        IniFile::modify(&ini, |mut ini_file| async move { set_chat_key(&mut ini_file, expression).await })
            .await
            .map_err(|err| InstallError::io(&err, "open", &ini))
    }

    pub async fn get_dolphin_version(&self) -> Option<String> {
        let dolphin_path = self.find_dolphin_executable().await.ok()?;
        let dolphin_env = sanitize_app_image_env();
        let out = execute_command(&dolphin_path, &["--version".to_owned()], Some(&dolphin_env)).await.ok()?;
        Some(dolphin_version_of(&out))
    }

    pub async fn find_play_key(&self) -> InstallResult<String> {
        let online_dir = node_path::join(&[&self.user_folder, DOLPHIN_ONLINE_DIR]);
        fsx::mkdir_p(&online_dir).await?;
        Ok(node_path::resolve(&[&online_dir, "user.json"]))
    }
}

/// What `getDolphinVersion` makes of `--version`'s output. Slippi's builds print a semver; ours
/// (P+ Dolphin based) print e.g. "Project+ Dolphin 2332460493". Project+ 3.2's Windows build exits
/// without a word, which ours never does.
pub fn dolphin_version_of(out: &str) -> String {
    let semver = regex::Regex::new(SEMVER_REGEX).expect("pattern");
    if let Some(found) = semver.find(out) {
        return found.as_str().to_owned();
    }
    let trimmed = js::trim(out);
    let first_line = trimmed.split('\n').next().unwrap_or_default();
    let first_line = js::trim(first_line.strip_suffix('\r').unwrap_or(first_line));
    if first_line.is_empty() {
        SILENT_DOLPHIN_VERSION.to_owned()
    } else {
        first_line.to_owned()
    }
}

/// `sysFolder`: on macOS `<install>/Dolphin.app/Contents/Resources/Sys`.
pub fn sys_folder_for(executable_path: &str, installation_folder: &str, platform: ppo_core::Platform) -> String {
    if platform == ppo_core::Platform::Mac {
        return node_path::resolve(&[&node_path::dirname(executable_path), "..", "Resources", "Sys"]);
    }
    node_path::join(&[installation_folder, "Sys"])
}

pub fn installation_folder_of(executable_path: &str) -> String {
    // macOS: <install>/Dolphin.app/Contents/MacOS/Dolphin -> <install>
    if let Some(app_index) = executable_path.rfind(".app") {
        return node_path::dirname(&executable_path[..app_index + 4]);
    }
    node_path::dirname(executable_path)
}

impl DolphinInstallation for LocalDolphinInstallation {
    fn installation_folder(&self) -> &str {
        &self.installation_folder
    }

    fn user_folder(&self) -> String {
        self.user_folder.clone()
    }

    fn sys_folder(&self) -> String {
        LocalDolphinInstallation::sys_folder(self)
    }

    fn find_dolphin_executable(&self) -> BoxFuture<'_, DolphinResult<String>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::find_dolphin_executable(self).await?) })
    }

    fn clear_cache(&self) -> BoxFuture<'_, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::clear_cache(self).await?) })
    }

    fn import_config<'a>(&'a self, from_path: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::import_config(self, from_path).await?) })
    }

    fn validate<'a>(&'a self, options: ValidateOptions<'a>) -> BoxFuture<'a, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::validate(self, &*options.on_complete).await?) })
    }

    fn download_and_install<'a>(&'a self, _options: DownloadAndInstallOptions<'a>) -> BoxFuture<'a, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::download_and_install(self).await?) })
    }

    fn add_game_path<'a>(&'a self, game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::add_game_path(self, game_dir).await?) })
    }

    fn get_settings(&self) -> BoxFuture<'_, DolphinResult<SyncedDolphinSettings>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::get_settings(self).await) })
    }

    fn update_settings(&self, options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::update_settings(self, &options).await?) })
    }

    fn get_dolphin_version(&self) -> BoxFuture<'_, DolphinResult<Option<String>>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::get_dolphin_version(self).await) })
    }

    fn find_play_key(&self) -> BoxFuture<'_, DolphinResult<String>> {
        Box::pin(async move { Ok(LocalDolphinInstallation::find_play_key(self).await?) })
    }
}
