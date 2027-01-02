//! The Dolphin manager as the other modules' setups take it: each trait of theirs (the calls they
//! make of the manager) implemented on [`DolphinManager`], each method calling the manager's method
//! of the same name. The app hands `Arc::new(manager.clone())` to each.
//!
//! `getInstallation(launchType)` for the settings module is [`SettingsInstallation`] (a trait of
//! ppo-settings cannot be implemented on dolphin_install's type here).

use crate::manager::{error_text, DolphinManager, OnClosed};
use crate::setup::ipc_error;
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path;
use ppo_dolphin_base::input_delay_handoff::InputDelayChange;
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::types::{DolphinClosedEvent, DolphinEvent, DolphinLaunchType};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::InstallError;
use ppo_ipc::{IpcError, IpcResult};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// An error of the manager as dolphin_base's error (its message, Node's code and its class's name).
fn dolphin_error(err: InstallError) -> DolphinError {
    const CODES: [&str; 16] = [
        "ENOENT", "EPERM", "EACCES", "EBUSY", "EEXIST", "ENOTDIR", "EISDIR", "ENOTEMPTY", "ENOSPC", "EINVAL", "EMFILE", "EXDEV",
        "ELOOP", "ENAMETOOLONG", "EROFS", "EIO",
    ];
    let code = CODES.iter().find(|c| **c == err.code()).copied();
    // (Only a class that sets `name` has one other than "Error": DiskSpaceError, and the launch
    // gate's LauncherUpdateRequiredError; built-in classes' names too.)
    let name = Some(err.name()).filter(|name| *name != "Error");
    DolphinError { message: err.message, code, name }
}

/// The manager's events, for a listener that lives as long as the app (never taken off).
fn subscribe_for_ever(manager: &DolphinManager, listener: impl Fn(&DolphinEvent) + Send + Sync + 'static) {
    std::mem::forget(manager.subscribe(listener));
}

// ---- ppo-dolphin-mods: mods_manager::ModsDolphin, setup::ModsDolphinSetup ----

use ppo_dolphin_mods::mods_args::{ModsOfflineSaves, ModsRoomArg};
use ppo_dolphin_mods::mods_manager::{ModsDolphin, ModsError, ModsResult, OnClose};
use ppo_dolphin_mods::setup::{ModBuildsFn as ModsBuildsFn, ModsDolphinSetup};
use ppo_dolphin_mods::types::ModBuild;

/// A rejection of the manager as the mods manager takes it (its name and message).
fn mods_error(err: InstallError) -> ModsError {
    ModsError::named(err.name(), err.message)
}

/// The build object as the manager's type; one that does not read as a build fails with a
/// TypeError "Not a mod build: ..." (README.md, decided behaviours).
fn mod_build(build: Value) -> ModsResult<ModBuild> {
    serde_json::from_value(build).map_err(|err| ModsError::named("TypeError", format!("Not a mod build: {err}")))
}

impl ModsDolphin for DolphinManager {
    fn netplay_nand_root(&self) -> BoxFuture<'static, String> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        async move { installation.nand_root().await }.boxed()
    }

    fn netplay_user_folder(&self) -> String {
        DolphinManager::netplay_user_folder(self)
    }

    fn netplay_online_dir(&self) -> String {
        DolphinManager::netplay_online_dir(self)
    }

    fn is_netplay_running(&self) -> bool {
        DolphinManager::is_netplay_running(self)
    }

    fn close_netplay_for_other_game(&self) -> BoxFuture<'static, ModsResult<bool>> {
        let m = self.clone();
        async move { DolphinManager::close_netplay_for_other_game(&m).await.map_err(mods_error) }.boxed()
    }

    fn netplay_open_message(&self) -> String {
        DolphinManager::netplay_open_message(self)
    }

    fn configure_netplay_dolphin(&self, extra_args: Vec<String>, on_close: Arc<dyn Fn() + Send + Sync>) -> BoxFuture<'static, ModsResult<()>> {
        let m = self.clone();
        async move {
            let options = crate::manager::ConfigureOptions { extra_args: Some(extra_args), on_close: Some(on_close) };
            m.configure_dolphin(DolphinLaunchType::Netplay, options).await.map_err(mods_error)
        }
        .boxed()
    }

    fn launch_mods_dolphin(&self, build: Value, room: Option<ModsRoomArg>, on_close: OnClose, offline: Option<ModsOfflineSaves>) -> BoxFuture<'static, ModsResult<()>> {
        let m = self.clone();
        async move {
            let build = mod_build(build)?;
            let on_closed: OnClosed = Arc::new(move || {
                let closed = on_close();
                async move {
                    closed.await;
                    Ok(())
                }
                .boxed()
            });
            DolphinManager::launch_mods_dolphin(&m, &build, room.as_ref(), Some(on_closed), offline.as_ref()).await.map_err(mods_error)
        }
        .boxed()
    }

    fn is_downloaded_card(&self, sd_path: Option<&str>) -> bool {
        DolphinManager::is_downloaded_card(self, sd_path)
    }

    fn netplay_launcher_dol(&self) -> ModsResult<String> {
        Ok(DolphinManager::netplay_launcher_dol(self))
    }
}

impl ModsDolphinSetup for DolphinManager {
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, ModsResult<()>> {
        let m = self.clone();
        async move {
            DolphinManager::bundled_dolphin_ready(&m).await;
            Ok(())
        }
        .boxed()
    }

    fn dolphin_tool_path(&self) -> ModsResult<String> {
        Ok(DolphinManager::dolphin_tool_path(self))
    }

    fn set_mod_builds(&self, builds: ModsBuildsFn) {
        // (A build that does not read as the manager's type is left out: README.md, decided behaviours.)
        DolphinManager::set_mod_builds(
            self,
            Some(Arc::new(move || builds().into_iter().filter_map(|build| serde_json::from_value(build).ok()).collect())),
        );
    }

    fn launch_plus_family_dolphin(&self, build: Value) -> BoxFuture<'static, ModsResult<Value>> {
        let m = self.clone();
        async move {
            let build = mod_build(build)?;
            let result = DolphinManager::launch_plus_family_dolphin(&m, &build, None).await.map_err(mods_error)?;
            Ok(serde_json::to_value(result).expect("a launch result is JSON"))
        }
        .boxed()
    }
}

// ---- ppo-dolphin-games: setup::GamesDolphin ----

use ppo_dolphin_games::setup::{GameReleasesHook, GamesDolphin};

impl GamesDolphin for DolphinManager {
    fn netplay_folder(&self) -> String {
        DolphinManager::netplay_folder(self)
    }

    fn running_catalog_id(&self) -> Option<String> {
        DolphinManager::running_catalog_id(self)
    }

    fn set_game_releases(&self, hook: GameReleasesHook) {
        DolphinManager::set_game_releases(
            self,
            Some(Arc::new(move || {
                let releases = hook();
                async move {
                    releases.await.map_err(|err| {
                        let kind = match err.name.as_str() {
                            "TypeError" => ErrorKind::Type,
                            "RangeError" => ErrorKind::Range,
                            _ => ErrorKind::Error,
                        };
                        InstallError::of(kind, err.message)
                    })
                }
                .boxed()
            })),
        );
    }

    /// The migration's promise never rejects (its failure is logged): `Ok` once it is done.
    fn start_card_migration(&self) -> BoxFuture<'static, Result<(), String>> {
        let migration = DolphinManager::start_card_migration(self);
        async move {
            migration.await;
            Ok(())
        }
        .boxed()
    }
}

// ---- ppo-brawlback: setup::BrawlbackDolphin ----

use ppo_brawlback::setup::{BrawlbackDolphin, BRAWLBACK_FOLDER};

impl BrawlbackDolphin for DolphinManager {
    fn netplay_folder(&self) -> String {
        DolphinManager::netplay_folder(self)
    }

    fn netplay_user_folder(&self) -> String {
        DolphinManager::netplay_user_folder(self)
    }

    /// The answer is always a path.
    fn plain_sd_card_image(&self) -> Option<String> {
        Some(DolphinManager::plain_sd_card_image(self))
    }

    fn close_netplay_for_brawlback(&self, patient_ms: Option<u64>) -> BoxFuture<'static, Result<(), String>> {
        let m = self.clone();
        async move {
            DolphinManager::close_netplay_for_brawlback(&m, patient_ms.map(|ms| ms as i64)).await.map_err(|err| error_text(&err))
        }
        .boxed()
    }

    fn is_netplay_running(&self) -> bool {
        DolphinManager::is_netplay_running(self)
    }

    fn running_other_game(&self) -> bool {
        DolphinManager::running_other_game(self).is_some()
    }

    fn set_brawlback_match(&self, in_match: Arc<dyn Fn() -> bool + Send + Sync>) {
        DolphinManager::set_brawlback_match(self, in_match);
    }

    fn on_netplay_closed(&self, listener: Arc<dyn Fn() + Send + Sync>) {
        subscribe_for_ever(self, move |event| {
            if let DolphinEvent::Closed(DolphinClosedEvent::Netplay(_)) = event {
                listener();
            }
        });
    }
}

// ---- ppo-emissary: setup::EmissaryDolphin ----

use ppo_emissary::setup::EmissaryDolphin;

impl EmissaryDolphin for DolphinManager {
    fn netplay_folder(&self) -> String {
        DolphinManager::netplay_folder(self)
    }

    fn dolphin_tool_path(&self) -> String {
        DolphinManager::dolphin_tool_path(self)
    }

    fn is_emissary_running(&self) -> bool {
        DolphinManager::is_emissary_running(self)
    }

    fn netplay_online_dir(&self) -> String {
        DolphinManager::netplay_online_dir(self)
    }

    fn close_emissary_for_update(&self) -> BoxFuture<'static, Result<bool, String>> {
        let m = self.clone();
        async move { DolphinManager::close_emissary_for_update(&m).await.map_err(|err| error_text(&err)) }.boxed()
    }
}

// ---- ppo-game-assets: setup::DolphinManagerForGameAssets ----

use ppo_game_assets::setup::DolphinManagerForGameAssets;

impl DolphinManagerForGameAssets for DolphinManager {
    fn netplay_sd_card_image(&self) -> String {
        self.get_installation(DolphinLaunchType::Netplay).sd_card_image()
    }

    fn ensure_netplay_user_folder(&self) -> BoxFuture<'static, DolphinResult<()>> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        async move { installation.ensure_user_folder(None).await.map_err(dolphin_error) }.boxed()
    }

    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>> {
        let m = self.clone();
        async move {
            DolphinManager::bundled_dolphin_ready(&m).await;
            Ok(())
        }
        .boxed()
    }

    fn dolphin_tool_path(&self) -> String {
        DolphinManager::dolphin_tool_path(self)
    }
}

// ---- ppo-main: check_iso::GameDataDolphin, setup::DolphinManagerForMain ----

use ppo_main::check_iso::GameDataDolphin;
use ppo_main::error::MainResult;
use ppo_main::setup::DolphinManagerForMain;

impl GameDataDolphin for DolphinManager {
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, DolphinResult<()>> {
        let m = self.clone();
        async move {
            DolphinManager::bundled_dolphin_ready(&m).await;
            Ok(())
        }
        .boxed()
    }

    fn dolphin_tool_path(&self) -> String {
        DolphinManager::dolphin_tool_path(self)
    }
}

impl DolphinManagerForMain for DolphinManager {
    fn user_folder(&self, launch_type: DolphinLaunchType) -> MainResult<String> {
        Ok(self.get_installation(launch_type).user_folder().to_owned())
    }

    fn brawlback_user_folder(&self) -> MainResult<String> {
        let root = node_path::join(&[&DolphinManager::netplay_folder(self), BRAWLBACK_FOLDER]);
        Ok(ppo_brawlback::install::BrawlbackFiles::new(root, "").user())
    }

    fn emissary_user_data(&self, playback: bool) -> MainResult<String> {
        use ppo_emissary::emissary::{EMISSARY_FOLDER, EMISSARY_PLAYBACK_FOLDER};
        let netplay = DolphinManager::netplay_folder(self);
        Ok(if playback {
            node_path::join(&[&netplay, EMISSARY_FOLDER, EMISSARY_PLAYBACK_FOLDER, "UserData"])
        } else {
            node_path::join(&[&netplay, EMISSARY_FOLDER, "UserData"])
        })
    }

    fn render_user_folder(&self) -> MainResult<String> {
        Ok(DolphinManager::render_user_folder(self))
    }

    fn dolphin_executable_path(&self, launch_type: DolphinLaunchType) -> String {
        self.get_dolphin_executable_path(launch_type)
    }

    fn cached_dolphin_version(&self, launch_type: DolphinLaunchType) -> Option<String> {
        DolphinManager::cached_dolphin_version(self, launch_type)
    }

    fn describe_sd_card(&self) -> BoxFuture<'static, String> {
        let image = self.get_installation(DolphinLaunchType::Netplay).sd_card_image();
        async move { ppo_dolphin_install::sd_card::describe_sd_card(&image).await }.boxed()
    }
}

// ---- ppo-project-punch: setup::PunchDolphin ----

use ppo_project_punch::error::{PpError, PpResult};
use ppo_project_punch::setup::PunchDolphin;

impl PunchDolphin for DolphinManager {
    fn netplay_folder(&self) -> String {
        DolphinManager::netplay_folder(self)
    }

    fn plain_sd_card_image(&self) -> String {
        DolphinManager::plain_sd_card_image(self)
    }

    /// A malformed test mode setting answers the pinned release's version (the trait has no error;
    /// the start of the app has already refused such a setting, so a running launcher never meets
    /// it).
    fn pplus_release_version(&self) -> String {
        DolphinManager::pplus_release_version(self).unwrap_or_else(|_| ppo_dolphin_install::pplus_release::pplus_release().version.clone())
    }

    fn remove_card_with_emissary_links(&self, card: String, remove: Box<dyn FnOnce() -> BoxFuture<'static, PpResult<()>> + Send>) -> BoxFuture<'static, Result<(), IpcError>> {
        let m = self.clone();
        async move {
            // `remove`'s own error, given back as it is (the manager's error only carries it through).
            let failed: Arc<Mutex<Option<PpError>>> = Arc::default();
            let keep = failed.clone();
            let removal = async move {
                remove().await.map_err(|err| {
                    let message = err.message.clone();
                    *keep.lock().unwrap() = Some(err);
                    InstallError::new(message)
                })
            }
            .boxed();
            match DolphinManager::remove_card_with_emissary_links(&m, &card, removal).await {
                Ok(()) => Ok(()),
                Err(err) => Err(match failed.lock().unwrap().take() {
                    Some(pp) => IpcError::named(pp.name, pp.message),
                    None => ipc_error(err),
                }),
            }
        }
        .boxed()
    }

    fn keep_card_writes(&self) -> BoxFuture<'static, ()> {
        let m = self.clone();
        async move { DolphinManager::keep_card_writes(&m).await }.boxed()
    }

    fn launch_project_punch(&self, card: String, on_closed: Box<dyn FnOnce() + Send>) -> BoxFuture<'static, Result<Value, IpcError>> {
        let m = self.clone();
        async move {
            let once = Mutex::new(Some(on_closed));
            let on_close: OnClosed = Arc::new(move || {
                if let Some(closed) = once.lock().unwrap().take() {
                    closed();
                }
                async { Ok(()) }.boxed()
            });
            let started = DolphinManager::launch_project_punch(&m, &card, Some(on_close)).await.map_err(ipc_error)?;
            Ok(serde_json::to_value(started).expect("a launch answer is JSON"))
        }
        .boxed()
    }

    fn close_replay_viewer(&self) {
        DolphinManager::close_playback_dolphin(self, "playback");
    }
}

// ---- ppo-settings: setup::DolphinManagerForSettings, setup::DolphinInstallationForSettings ----

use ppo_settings::setup::{DolphinInstallationForSettings, DolphinManagerForSettings, InputDelayForGame};

/// `dolphinManager.getInstallation(launchType)` as the settings module uses it.
pub struct SettingsInstallation(pub LocalDolphinInstallation);

impl DolphinInstallationForSettings for SettingsInstallation {
    fn user_folder(&self) -> String {
        self.0.user_folder().to_owned()
    }

    fn add_game_path<'a>(&'a self, game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        async move { self.0.add_game_path(game_dir).await.map_err(dolphin_error) }.boxed()
    }

    fn set_default_iso<'a>(&'a self, iso_path: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
        async move { self.0.set_default_iso(iso_path).await.map_err(dolphin_error) }.boxed()
    }

    fn update_settings(&self, options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>> {
        async move { self.0.update_settings(&options).await.map_err(dolphin_error) }.boxed()
    }
}

impl DolphinManagerForSettings for DolphinManager {
    fn get_installation(&self, launch_type: DolphinLaunchType) -> Arc<dyn DolphinInstallationForSettings> {
        Arc::new(SettingsInstallation(DolphinManager::get_installation(self, launch_type)))
    }

    fn input_delay_for_running_game(&self) -> BoxFuture<'_, DolphinResult<InputDelayForGame>> {
        async move { Ok(DolphinManager::input_delay_for_running_game(self).await) }.boxed()
    }

    fn send_input_delay_to_game(&self, change: InputDelayChange) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_input_delay_to_game(self, change).await.map_err(dolphin_error) }.boxed()
    }

    fn send_input_display_to_game(&self, input_display: ppo_common::input_display::InputDisplaySettings) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_input_display_to_game(self, input_display).await.map_err(dolphin_error) }.boxed()
    }

    fn send_clip_hotkey_to_game(&self, buttons: u32) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_clip_hotkey_to_game(self, buttons).await.map_err(dolphin_error) }.boxed()
    }

    fn write_quick_chat(&self) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::write_quick_chat(self).await.map_err(dolphin_error) }.boxed()
    }

    fn send_chat_settings_to_game(&self, disable_chat: bool) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_chat_settings_to_game(self, disable_chat).await.map_err(dolphin_error) }.boxed()
    }

    fn send_rank_display_to_game(&self, shown: bool) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_rank_display_to_game(self, shown).await.map_err(dolphin_error) }.boxed()
    }

    fn send_ranked_opponent_to_game(&self, view: &str) -> BoxFuture<'_, DolphinResult<()>> {
        let view = view.to_string();
        async move { DolphinManager::send_ranked_opponent_to_game(self, &view).await.map_err(dolphin_error) }.boxed()
    }

    fn send_waiting_room_to_game(&self, room: ppo_common::waiting_room::WaitingRoomSettings) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::send_waiting_room_to_game(self, room).await.map_err(dolphin_error) }.boxed()
    }

    fn install_dolphin(&self, dolphin_type: DolphinLaunchType) -> BoxFuture<'_, DolphinResult<()>> {
        async move { DolphinManager::install_dolphin(self, dolphin_type).await.map_err(dolphin_error) }.boxed()
    }

    fn subscribe_events(&self, listener: Box<dyn Fn(&DolphinEvent) + Send + Sync>) {
        subscribe_for_ever(self, listener);
    }

    fn is_netplay_running(&self) -> bool {
        DolphinManager::is_netplay_running(self)
    }

    fn is_emissary_running(&self) -> bool {
        DolphinManager::is_emissary_running(self)
    }

    fn netplay_online_dir(&self) -> String {
        DolphinManager::netplay_online_dir(self)
    }
}

// ---- ppo-spectate: setup::SpectateDolphin ----

use ppo_spectate::setup::SpectateDolphin;

impl SpectateDolphin for DolphinManager {
    fn spectate_dir(&self) -> IpcResult<String> {
        Ok(DolphinManager::spectate_dir(self))
    }

    fn netplay_online_dir(&self) -> IpcResult<String> {
        Ok(DolphinManager::netplay_online_dir(self))
    }

    fn write_playback_chat(&self, id: &str, chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        let (m, id) = (self.clone(), id.to_owned());
        async move { DolphinManager::write_playback_chat(&m, &id, chat.as_ref()).await.map_err(ipc_error) }.boxed()
    }

    fn write_playback_spectators(&self, id: &str, list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        let (m, id) = (self.clone(), id.to_owned());
        async move { DolphinManager::write_playback_spectators(&m, &id, list.as_ref()).await.map_err(ipc_error) }.boxed()
    }

    /// `comm` is the object spectate builds (a map); anything else is an empty request.
    fn launch_playback_dolphin(&self, id: &str, comm: Value, pplus_release: Option<String>) -> BoxFuture<'static, IpcResult<()>> {
        let (m, id) = (self.clone(), id.to_owned());
        async move {
            let comm = match comm {
                Value::Object(map) => map,
                _ => serde_json::Map::new(),
            };
            DolphinManager::launch_playback_dolphin(&m, &id, comm, pplus_release, None).await.map_err(ipc_error)
        }
        .boxed()
    }

    fn playback_status(&self, id: &str) -> BoxFuture<'static, Option<Value>> {
        let (m, id) = (self.clone(), id.to_owned());
        async move { DolphinManager::playback_status(&m, &id).await.map(|status| serde_json::to_value(status).expect("a status is JSON")) }.boxed()
    }

    fn is_playback_open(&self, id: &str) -> bool {
        DolphinManager::is_playback_open(self, id)
    }

    fn close_playback_dolphin(&self, id: &str) {
        DolphinManager::close_playback_dolphin(self, id);
    }

    fn set_playback_window(&self, id: &str, window: Option<Value>) -> BoxFuture<'static, ()> {
        let (m, id) = (self.clone(), id.to_owned());
        async move { DolphinManager::set_playback_window(&m, &id, window).await }.boxed()
    }

    fn playback_pid(&self, id: &str) -> Option<u32> {
        DolphinManager::playback_pid(self, id)
    }
}

impl ppo_skins::setup::SkinsDolphin for DolphinManager {
    fn netplay_user_folder(&self) -> String {
        DolphinManager::netplay_user_folder(self)
    }

    fn launch_skin_preview_dolphin(&self, overlay: Option<ppo_dolphin_base::netplay_args::CardOverlay>) -> Arc<dyn ppo_dolphin_base::render_queue::RenderDolphin> {
        DolphinManager::launch_skin_preview_dolphin(self, overlay)
    }

    fn launch_skin_thumbs_dolphin(&self, overlay: ppo_dolphin_base::netplay_args::CardOverlay, lines: u32) -> Arc<dyn ppo_dolphin_base::render_queue::RenderDolphin> {
        DolphinManager::launch_skin_thumbs_dolphin(self, overlay, lines)
    }

    fn render_busy(&self) -> bool {
        DolphinManager::render_busy(self)
    }

    fn is_playing(&self) -> bool {
        DolphinManager::is_netplay_running(self)
    }

    fn disc(&self) -> Option<(String, String)> {
        let iso = self.0.settings.get().settings.iso_path.filter(|iso| !iso.is_empty())?;
        Some((iso, self.dolphin_tool_path()))
    }

    fn custom_textures_on(&self) -> BoxFuture<'static, bool> {
        let user = DolphinManager::netplay_user_folder(self);
        async move { ppo_dolphin_mods::mod_textures::read_hires_textures_setting(&user).await == Some(true) }.boxed()
    }

    /// GFX.ini's other lines are kept (Graphics > Advanced > Load Custom Textures).
    fn set_custom_textures(&self, on: bool) -> BoxFuture<'static, Result<(), String>> {
        let file = node_path::join(&[&DolphinManager::netplay_user_folder(self), "Config", "GFX.ini"]);
        async move {
            let text = tokio::fs::read_to_string(&file).await.unwrap_or_default();
            let value = if on { "True" } else { "False" };
            let next = ppo_brawlback::ini_text::set_ini_values(&text, &[("Settings", &[("HiresTextures", value)])]);
            ppo_common::fs_stat::create_dir_all_async(node_path::dirname(&file)).await.map_err(|e| e.to_string())?;
            let tmp = format!("{file}.tmp");
            tokio::fs::write(&tmp, next).await.map_err(|e| e.to_string())?;
            tokio::fs::rename(&tmp, &file).await.map_err(|e| e.to_string())
        }
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manager_error_keeps_its_class_name() {
        let err = dolphin_error(ppo_dolphin_install::disk_space::disk_space_error("Not enough space"));
        assert_eq!((err.name, err.js_string().as_str()), (Some("DiskSpaceError"), "DiskSpaceError: Not enough space"));
        // GameFilesMoveError sets no name: "Error".
        let err = dolphin_error(InstallError::new("moved").with_code("ENOENT"));
        assert_eq!((err.name, err.code, err.js_string().as_str()), (None, Some("ENOENT"), "Error: moved"));
    }
}
