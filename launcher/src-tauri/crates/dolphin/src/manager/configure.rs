//! Configure, reset and import, and Dolphin.ini both ways.

use super::{error_text, map_delete, map_set, settings_error, DolphinManager, ManagerResult, LOG};
use crate::instance::{DolphinInstance, PlaybackDolphinInstance, SpawnOptions};
use futures::FutureExt;
use ppo_common::file_exists::file_exists;
use ppo_common::node_path;
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::from_others::InputDisplaySettings;
use ppo_dolphin_base::input_delay_handoff::clear_input_delay_request;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::types::{
    DolphinClosedEvent, DolphinEvent, DolphinLaunchType, DolphinNetplayClosedEvent, DolphinPlaybackClosedEvent, DolphinTypeValue,
};
use ppo_dolphin_install::InstallError;
use serde::Serialize;
use std::sync::Arc;

/// `configureDolphin`'s options.
#[derive(Clone, Default)]
pub struct ConfigureOptions {
    pub extra_args: Option<Vec<String>>,
    pub on_close: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// The `exitCode` a CLOSED event carries: the process's code as Node gives it (a Windows code is a
/// DWORD: a crash's 3221225477 stays that number).
pub(crate) fn closed_code(code: Option<i64>) -> Option<i64> {
    code
}

impl DolphinManager {
    pub async fn configure_dolphin(&self, launch_type: DolphinLaunchType, options: ConfigureOptions) -> ManagerResult<()> {
        LOG.debug(format!("configuring {} dolphin...", launch_type.as_str()));
        self.assert_not_moving()?;

        let installation = self.get_installation(launch_type);
        let dolphin_path = installation.find_dolphin_executable().await?;
        installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings(launch_type).await?;
        if launch_type == DolphinLaunchType::Netplay && self.state().netplay_dolphin_instance.is_none() {
            self.launch_gate().await?;
            let mut params = installation.user_args();
            params.extend(options.extra_args.clone().unwrap_or_default());
            let instance = DolphinInstance::new(&dolphin_path, params, SpawnOptions::default());
            let weak = self.weak();
            let user_folder = installation.user_folder().to_owned();
            let on_close = options.on_close.clone();
            instance.on_close(move |exit_code, signal| {
                let manager = DolphinManager::from_weak(&weak);
                let user_folder = user_folder.clone();
                let on_close = on_close.clone();
                async move {
                    let Some(manager) = manager else {
                        return;
                    };
                    if let Err(e) = manager.update_launcher_settings(launch_type).await {
                        LOG.error(format!("Error encountered updating launcher settings. {}", error_text(&e)));
                    }
                    if let Some(on_close) = on_close {
                        on_close();
                    }
                    manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                        exit_code: closed_code(exit_code),
                        slow_disc: false,
                    })));
                    manager.state().netplay_dolphin_instance = None;
                    manager.keep_crash_log(&user_folder, exit_code, signal.as_deref()).await;
                }
                .boxed()
            });
            // (Logged, not thrown: a throw in the listener would reach no caller.)
            instance.on_error(|err| LOG.error(error_text(&err)));
            instance.start(None).await?;
            super::adapter_let_go::follow(&instance, self.netplay_online_dir());
            self.state().netplay_dolphin_instance = Some(instance);
        } else if launch_type == DolphinLaunchType::Playback && self.state().playback_count() == 0 {
            self.launch_gate().await?;
            let instance_id = "configure";
            let instance =
                PlaybackDolphinInstance::new(&self.user_data(), &dolphin_path, installation.user_args(), SpawnOptions::default(), None);
            let weak = self.weak();
            instance.on_close(move |exit_code, _signal| {
                let manager = DolphinManager::from_weak(&weak);
                async move {
                    let Some(manager) = manager else {
                        return;
                    };
                    manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Playback(DolphinPlaybackClosedEvent {
                        instance_id: instance_id.to_owned(),
                        exit_code: closed_code(exit_code),
                        replaced: None,
                        dolphin_type_first: true,
                    })));
                    // Remove the instance from the map on close
                    map_delete(&mut manager.state().playback_dolphin_instances, instance_id);
                }
                .boxed()
            });
            instance.on_error(|err| LOG.error(error_text(&err)));
            instance.start(None).await?;
            map_set(&mut self.state().playback_dolphin_instances, instance_id, instance);
        }
        Ok(())
    }

    /// Slippi's "Reset Dolphin" re-downloads its build. Ours is not downloaded, so a
    /// soft reset clears the cache and a hard reset also recreates the User folder
    /// (the online `user.json` is rewritten on the next Play).
    pub async fn reinstall_dolphin(&self, launch_type: DolphinLaunchType, clean_install: bool) -> ManagerResult<()> {
        self.reinstall_dolphin_of(launch_type.into(), clean_install).await
    }

    /// `reinstallDolphin(launchType, cleanInstall)` with the `dolphinType` the page sent, whatever it
    /// is: a value that is neither Dolphin meets no case of the switch, and the rest goes on with
    /// `getInstallation`'s other branch and the value in the events.
    pub async fn reinstall_dolphin_of(&self, launch_type: DolphinTypeValue, clean_install: bool) -> ManagerResult<()> {
        match launch_type.known() {
            Some(DolphinLaunchType::Netplay) => {
                if self.state().netplay_dolphin_instance.is_some() {
                    LOG.warn("A netplay dolphin is open");
                    return Ok(());
                }
            }
            Some(DolphinLaunchType::Playback) => {
                if self.state().playback_count() > 0 {
                    LOG.warn("A playback dolphin is open");
                    return Ok(());
                }
            }
            None => {}
        }

        self.assert_not_moving()?;
        let installation = self.get_installation_of(launch_type.known());
        self.on_start(launch_type.clone());
        installation.clear_cache().await?;
        if clean_install {
            installation.reset_user_folder().await?;
        }
        self.install_dolphin_of(launch_type).await
    }

    /// `_getIsoPath`: the disc image in Settings, when it is there.
    pub(crate) async fn get_iso_path(&self) -> ManagerResult<Option<String>> {
        let iso_path = self.0.settings.get().settings.iso_path;
        if let Some(iso) = iso_path.as_deref().filter(|iso| !iso.is_empty()) {
            // Make sure the file actually exists
            if !file_exists(iso).await {
                return Err(InstallError::new(format!("Could not find the disc image: {iso}")));
            }
        }
        Ok(iso_path)
    }

    pub async fn import_config(&self, launch_type: DolphinLaunchType, dolphin_path: &str) -> ManagerResult<()> {
        let installation = self.get_installation(launch_type);
        installation.import_config(dolphin_path).await?;
        if launch_type == DolphinLaunchType::Netplay {
            self.update_launcher_settings(launch_type).await?;
        }
        Ok(())
    }

    /// `configureDolphin(type)` of a `dolphinType` the page sent that is neither (`name`: its
    /// `String()`): the installation's checks and settings, then neither Dolphin starts.
    pub async fn configure_dolphin_of_other(&self, name: &str) -> ManagerResult<()> {
        LOG.debug(format!("configuring {name} dolphin..."));
        self.assert_not_moving()?;
        let installation = self.get_installation_of(None);
        installation.find_dolphin_executable().await?;
        installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings_of(None).await
    }

    pub(crate) async fn update_dolphin_settings(&self, launch_type: DolphinLaunchType) -> ManagerResult<()> {
        self.update_dolphin_settings_of(Some(launch_type)).await
    }

    /// `_updateDolphinSettings(type)`; `None`: a type that is neither (see `get_installation_of`).
    async fn update_dolphin_settings_of(&self, launch_type: Option<DolphinLaunchType>) -> ManagerResult<()> {
        let installation = self.get_installation_of(launch_type);
        let s = &self.0.settings;
        let netplay = launch_type == Some(DolphinLaunchType::Netplay);
        let options = PartialSyncedDolphinSettings {
            replay_path: Some(s.get_root_slp_path()),
            enable_netplay_replays: Some(s.get_enable_netplay_replays()),
            enable_monthly_subfolders: Some(s.get_enable_monthly_subfolders()),
            // As Dolphin plays it (Match Offline as its frames); _launchEmissary writes the recomp's when it plays instead.
            input_delay: Some(JsNumber(f64::from(s.get_game_input_delay(false)))),
            // Only the games this PC plays: replays and spectated games are played by their recordings.
            offline_input_delay: Some(JsNumber(if netplay { f64::from(s.get_offline_delay_frames(false)) } else { 0.0 })),
            enable_music: Some(s.get_enable_music()),
            background_audio: Some(s.get_background_audio()),
            disable_chat: Some(s.get_disable_chat()),
            // The games this PC plays or spectates (Dolphin leaves it out of replays, a clip's render has it off).
            potato_mode: Some(s.get_potato_mode()),
            disable_screen_shake: Some(s.get_disable_screen_shake()),
            // Only the games this PC plays: it flashes this player's own fighter.
            red_flash_l_cancel: Some(netplay && s.get_red_flash_l_cancel()),
            // Only the games this PC plays: which quit hint this player sees.
            hold_to_pause: Some(netplay && s.get_hold_to_pause()),
            // Only the games this PC plays: this player's own way out of a match.
            results_screen: Some(netplay && s.get_results_screen()),
            waiting_room: Some(s.get_waiting_room()),
            enable_stream_games: Some(s.get_enable_stream_games()),
            netplay_network: Some(s.get_netplay_network()),
            // Only the games this PC plays: a replay or a spectated game connects to no player.
            manual_port_forward: netplay.then(|| s.get_manual_port_forward()),
            pplus_release: Some(self.pplus_versions()?.current_release().to_owned()),
            input_display: Some({
                // The playback Dolphin's: Show in replays.
                let display = s.get_input_display();
                let display = if launch_type == Some(DolphinLaunchType::Playback) { display.for_replays() } else { display.for_play() };
                InputDisplaySettings {
                    enabled: display.enabled,
                    x: JsNumber(f64::from(display.x)),
                    y: JsNumber(f64::from(display.y)),
                    width: JsNumber(f64::from(display.width)),
                }
            }),
            show_rank: Some(s.get().settings.enable_rank_display),
            // Only the games this PC plays: a replay or a spectated game names everyone.
            ranked_opponent: Some(if netplay { s.get_ranked_opponent() } else { "full".to_owned() }),
            clip_hotkey: Some(JsNumber(f64::from(s.get_clip_hotkey_buttons()))),
        };
        installation.update_settings(&options).await?;
        if netplay && self.state().netplay_dolphin_instance.is_none() {
            // A change the last Dolphin never took is in Dolphin.ini now.
            clear_input_delay_request(&self.netplay_online_dir()).await;
        }
        if netplay {
            self.write_quick_chat().await?;
        }
        Ok(())
    }

    pub(crate) async fn update_launcher_settings(&self, launch_type: DolphinLaunchType) -> ManagerResult<()> {
        let installation = self.get_installation(launch_type);
        let new_settings = installation.get_settings().await;
        let s = &self.0.settings;

        self.update_launcher_setting(s.get_root_slp_path(), node_path::normalize(&new_settings.replay_path), "rootSlpPath").await?;
        self.update_launcher_setting(s.get_enable_netplay_replays(), new_settings.enable_netplay_replays, "enableNetplayReplays")
            .await?;
        self.update_launcher_setting(s.get_enable_monthly_subfolders(), new_settings.enable_monthly_subfolders, "useMonthlySubfolders")
            .await?;
        // Not Input Delay: only the launcher sets it, also while Dolphin runs, and a Dolphin that never
        // took the change (Configure, no game booted) saves its old value when it closes.
        self.update_launcher_setting(s.get_enable_music(), new_settings.enable_music, "enableMusic").await?;
        self.update_launcher_setting(s.get_disable_chat(), new_settings.disable_chat, "disableChat").await?;
        if launch_type == DolphinLaunchType::Netplay {
            self.update_launcher_setting(s.get_potato_mode(), new_settings.potato_mode, "potatoMode").await?;
            self.update_launcher_setting(s.get_disable_screen_shake(), new_settings.disable_screen_shake, "disableScreenShake").await?;
            self.update_launcher_setting(s.get_red_flash_l_cancel(), new_settings.red_flash_l_cancel, "redFlashLCancel").await?;
        }
        self.update_launcher_setting(s.get_enable_stream_games(), new_settings.enable_stream_games, "enableStreamGames").await?;
        Ok(())
    }

    /// `_updateLauncherSetting`: saved only when it changed.
    async fn update_launcher_setting<T: PartialEq + Serialize>(&self, current: T, new: T, key: &str) -> ManagerResult<()> {
        if current == new {
            return Ok(());
        }
        self.0.settings.update_setting(key, new).await.map_err(settings_error)
    }
}
