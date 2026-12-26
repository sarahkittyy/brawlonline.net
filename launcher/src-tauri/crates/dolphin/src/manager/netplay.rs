//! Play: the netplay Dolphin, booting Project+ or not.

use super::closing::from_dolphin;
use super::emissary_launch::{exit_code_hex, signal_text, EmissaryGame};
use super::playback::netplay_test_mode;
use super::{error_text, CardListUse, DolphinManager, ManagerResult, LOG};
use crate::instance::{DolphinInstance, SpawnOptions};
use futures::FutureExt;
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_dolphin_base::netplay_args::{build_netplay_dolphin_args, NetplayArgsInput};
use ppo_dolphin_base::repeat_play::{repeats_start, NetplayStart};
use ppo_dolphin_base::room_handoff::clear_room_request;
use ppo_dolphin_base::types::{
    DolphinClosedEvent, DolphinErrorEvent, DolphinEvent, DolphinLaunchType, DolphinNetplayClosedEvent, DolphinRosettaRequiredEvent, DolphinSetupPhase,
    NetplayLaunchResult,
};
use ppo_dolphin_install::disk_space::{as_disk_space_error, is_disk_full};
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::pplus_builds::{other_project_plus_build, pplus_build_name};
use ppo_dolphin_install::pplus_release::{ensure_netplay_save, set_aside_project_plus_card};
use ppo_dolphin_install::InstallError;
use ppo_settings::types::PlayProjectPlusWith;

/// `Date.now()`.
pub(crate) fn now_ms() -> i64 {
    ppo_common::js::date_now() as i64
}

/// The ROSETTA_REQUIRED event of a start that macOS refused (`err instanceof MacOsRosettaRequiredError`).
pub(crate) fn rosetta_event(dolphin_type: DolphinLaunchType) -> DolphinEvent {
    DolphinEvent::Error(DolphinErrorEvent::RosettaRequired(DolphinRosettaRequiredEvent { dolphin_type: Some(dolphin_type) }))
}

impl DolphinManager {
    /// Starts the netplay Dolphin. It boots P+ when the Play button is set to (`launchGameOnPlay`) or
    /// when `boot_game` says so: a hand-off (an invite, a room, Create room) leaves a request only a
    /// booted game reads, and closing a Dolphin that never booted takes it back.
    pub async fn launch_netplay_dolphin(&self, boot_game: Option<bool>) -> ManagerResult<NetplayLaunchResult> {
        self.launch_netplay_dolphin_value(boot_game == Some(true), boot_game == Some(true)).await
    }

    /// `launchNetplayDolphin({ bootGame })` given any value: `exactly_true` is `bootGame === true` (the start Play
    /// again waits for), `truthy` its truthiness (`opts.bootGame || launchGameOnPlay`).
    pub async fn launch_netplay_dolphin_value(&self, exactly_true: bool, truthy: bool) -> ManagerResult<NetplayLaunchResult> {
        let manager = self.clone();
        let on_join = || LOG.warn("Play again while the game is starting: waiting for that start");
        let result = self
            .0
            .netplay_starts
            .run(
                exactly_true,
                move || async move {
                    let _turn = manager.0.sd_card_starts.lock().await;
                    manager.launch_netplay_dolphin_inner(truthy).await
                },
                Some(&on_join),
            )
            .await;
        match result {
            Ok(result) => Ok(result),
            Err(err) => Err(as_disk_space_error(err, &self.netplay_folder(), "the game", None, None).await),
        }
    }

    /// Puts an SD card of another Project+ release aside (kept as `sd (Project+ <release>).raw`) and
    /// gets the launcher's release instead, as on the first start (bug report #74).
    pub async fn replace_project_plus_card(&self) -> ManagerResult<()> {
        let _turn = self.0.sd_card_starts.lock().await;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let release = self.pplus_release()?.version;
        if let Some(other) = other_project_plus_build(&installation.sd_card_image(), &release, self.hooks().pplus_builds.as_deref()).await {
            let kept = set_aside_project_plus_card(installation.user_folder(), &other).await?;
            LOG.warn(format!("The SD card was on {}, not {release}: kept as {kept}; getting {release}", pplus_build_name(&other)));
        }
        let result = self.ensure_project_plus_files(&installation).await;
        let result = match result {
            Ok(()) => Ok(()),
            Err(err) => Err(as_disk_space_error(err, &self.netplay_folder(), "Project+'s game files", None, None).await),
        };
        self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
        result
    }

    async fn launch_netplay_dolphin_inner(&self, boot_game: bool) -> ManagerResult<NetplayLaunchResult> {
        let launch_game_on_play = boot_game || self.0.settings.get().settings.launch_game_on_play;
        if self.state().netplay_dolphin_instance.is_some() {
            // The one Play started moments ago has no game yet either: it stays (bug report #209).
            let start = self.state().netplay_start;
            let now = now_ms();
            if let Some(start) = start.filter(|s| repeats_start(Some(s), launch_game_on_play, now)) {
                LOG.warn(format!("Play again {} ms after it started Dolphin: keeping that Dolphin", now - start.at));
                return Ok(NetplayLaunchResult::Started { emissary_fallback: None });
            }
            // An open Dolphin without a game closes first (closeNetplayIfIdle).
            if !self.close_netplay_if_idle().await? {
                return Err(InstallError::new(self.netplay_open_message()));
            }
        }
        self.assert_not_moving()?;
        self.assert_no_brawlback_match()?;
        self.launch_gate().await?;
        self.keep_card_writes().await;

        let netplay_installation = self.get_installation(DolphinLaunchType::Netplay);
        self.repair_bundled_dolphin().await?;
        let dolphin_path = netplay_installation.find_dolphin_executable().await?;
        // Dolphin without a game (its settings) opens on an old bundled build too.
        self.assert_brawl_online_dolphin(DolphinLaunchType::Netplay, launch_game_on_play).await?;
        netplay_installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings(DolphinLaunchType::Netplay).await?;

        let test_mode = self.test_mode()?;
        let mut boot_file: Option<String> = None;
        if launch_game_on_play {
            // Boot P+ the way P+ does: its netplay launcher DOL applies the codeset from the
            // virtual SD card, then boots Dolphin's default ISO (the Brawl disc).
            let iso_path = self.get_iso_path().await?;
            let iso_path = iso_path.ok_or_else(|| InstallError::new("No Brawl disc image set. Choose one in Settings > Game."))?;
            // P+'s files start-up could not get, or a card that is not P+'s (a blank one Dolphin made,
            // bug report #157): got now, as at start-up. When that fails (no connection), the check
            // below says what is missing; a full disk says so itself.
            if let Err(err) = self.ensure_project_plus_files(&netplay_installation).await {
                if err.is_disk_space_error() || is_disk_full(&err) {
                    self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
                    return Err(err);
                }
                LOG.error(format!("Could not get Project+'s files: {}", err.message));
            }
            self.on_complete(DolphinLaunchType::Netplay, self.cached_version(DolphinLaunchType::Netplay));
            netplay_installation.assert_project_plus_files().await?;
            // Players on different Project+ releases, or with codes of their own, desync at once (bug report #74).
            let release = self.pplus_release()?.version;
            if let Some(other) = other_project_plus_build(&netplay_installation.sd_card_image(), &release, self.hooks().pplus_builds.as_deref()).await {
                LOG.warn(format!("Not starting the game: the SD card is on {}, not {release}", pplus_build_name(&other)));
                return Ok(NetplayLaunchResult::WrongPPlusBuild { card_release: other, release });
            }
            let store_dir = project_plus_store_folder(&self.netplay_folder());
            ensure_netplay_save(&store_dir, netplay_installation.user_folder()).await?;
            self.ensure_brawl_save(&netplay_installation, &store_dir, false, false).await;
            netplay_installation.set_default_iso(&iso_path).await?;
            boot_file = Some(netplay_installation.netplay_launcher_dol());
        } else {
            // Dolphin opens without a game and the player boots P+ from it: a Brawl save without its
            // banner.bin is still replaced, which Brawl otherwise answers at every boot with "not enough
            // available space in the Wii System Memory" (bug report #212: an Other Games join refused
            // at once had copied its session's saves over this NAND). Nothing else is touched here.
            let store_dir = project_plus_store_folder(&self.netplay_folder());
            let _ = ensure_netplay_save(&store_dir, netplay_installation.user_folder()).await;
            self.ensure_brawl_save(&netplay_installation, &store_dir, true, false).await;
        }
        self.subspace_to_main(&netplay_installation, PPLUS_ONLINE_GAME).await;
        // A playback Dolphin (a replay, a spectated game) may have the card open.
        let in_use = self.state().playback_has_card(&netplay_installation.sd_card_image());
        let sd_card_image = self
            .with_progress(DolphinLaunchType::Netplay, DolphinSetupPhase::PrepareSdCard, |progress| {
                self.install_online_plugin(&netplay_installation, launch_game_on_play, in_use, Some(progress))
            })
            .await?;
        // "Play Project+ with: EmissaryRecomp": the same card, save and codes, in the recomp instead.
        // When it can't play (not installed, no game files, its update failed, a release that can't
        // play online), Dolphin plays and the player is told why (emissaryFallback).
        let mut emissary_fallback = None;
        if let Some(sd) = sd_card_image.as_deref().filter(|sd| launch_game_on_play && !sd.is_empty()) {
            if self.0.settings.get().settings.play_project_plus_with == PlayProjectPlusWith::Emissary {
                let overrides = if test_mode.active { test_mode.dolphin_extra_args.clone() } else { Vec::new() };
                let game = EmissaryGame { boot_file: Some(netplay_installation.netplay_launcher_dol()), ..Default::default() };
                match self.launch_emissary(sd, &overrides, game).await? {
                    Ok(()) => return Ok(NetplayLaunchResult::Started { emissary_fallback: None }),
                    Err(fallback) => emissary_fallback = Some(serde_json::to_value(fallback).expect("a fallback is JSON")),
                }
            }
        }
        let mut params = build_netplay_dolphin_args(&NetplayArgsInput {
            user_args: netplay_installation.user_args(),
            sd_card_image: sd_card_image.clone(),
            boot_file,
            test_mode: netplay_test_mode(&test_mode),
        })
        .map_err(from_dolphin)?;
        // The player's own skins, on a read-only overlay of each build's card (a search may switch builds).
        if let Some(sd) = sd_card_image.as_deref().filter(|sd| launch_game_on_play && !sd.is_empty()) {
            let card = (PPLUS_ONLINE_GAME.to_owned(), sd.to_owned());
            params.extend(self.build_cards_args(CardListUse::Play { running: false }, Some(card)).await);
        }
        LOG.info(format!("Launching dolphin at path: {dolphin_path} {}", params.join(" ")));

        // Create the Dolphin instance and start it
        let dolphin_instance = DolphinInstance::new(&dolphin_path, params, SpawnOptions::default());
        let weak = self.weak();
        let closed = dolphin_instance.clone();
        let user_folder = netplay_installation.user_folder().to_owned();
        dolphin_instance.on_close(move |exit_code, signal| {
            let manager = DolphinManager::from_weak(&weak);
            let closed = closed.clone();
            let user_folder = user_folder.clone();
            async move {
                let Some(manager) = manager else {
                    return;
                };
                if let Err(e) = manager.update_launcher_settings(DolphinLaunchType::Netplay).await {
                    LOG.error(format!("Error encountered updating launcher settings. {}", error_text(&e)));
                }
                // Closed by the launcher for a Brawlback match (closeNetplayForBrawlback), ended when it did
                // not stop in time: not a crash to tell the player about, whatever its exit code.
                let on_purpose = {
                    let mut state = manager.state();
                    let on_purpose = state.netplay_closed_on_purpose.as_ref().is_some_and(|i| i.same(&closed));
                    if on_purpose {
                        state.netplay_closed_on_purpose = None;
                    }
                    on_purpose
                };
                let slow_disc = !on_purpose && manager.had_slow_disc(&user_folder).await;
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                    exit_code: if on_purpose { Some(0) } else { super::configure::closed_code(exit_code) },
                    slow_disc,
                })));
                {
                    let mut state = manager.state();
                    state.netplay_dolphin_instance = None;
                    // (Still open for a closer's wait until the two lines below are logged.)
                    state.netplay_closing = Some(closed.clone());
                    state.netplay_start = None;
                }
                let exit_lines = manager.hooks().netplay_exit_lines;
                if let Some(hook) = exit_lines {
                    hook().await;
                }
                // A room request the game never picked up must not act on the next start.
                let online = manager.netplay_online_dir();
                tokio::spawn(async move {
                    clear_room_request(&online, None).await;
                });
                LOG.warn(format!("Dolphin exit code: {}{}", exit_code_hex(exit_code), if on_purpose { " (closed for a Brawlback match)" } else { "" }));
                LOG.warn(format!("Dolphin exit signal: {}", signal_text(signal.as_deref())));
                manager.netplay_exit_logged(&closed);
                manager.keep_card_writes().await;
                if !on_purpose {
                    manager.keep_crash_log(&user_folder, exit_code, signal.as_deref()).await;
                }
            }
            .boxed()
        });
        // (Logged, not thrown: a throw in the listener would reach no caller.)
        dolphin_instance.on_error(|err| LOG.error(error_text(&err)));

        if let Err(err) = dolphin_instance.start(None).await {
            if err.is_rosetta_required() {
                self.emit(rosetta_event(DolphinLaunchType::Netplay));
            }
            return Err(err.into());
        }
        super::adapter_let_go::follow(&dolphin_instance, self.netplay_online_dir());
        let mut state = self.state();
        state.netplay_dolphin_instance = Some(dolphin_instance);
        state.netplay_is_emissary = false;
        state.netplay_start = Some(NetplayStart { boots_game: launch_game_on_play, at: now_ms() });
        Ok(NetplayLaunchResult::Started { emissary_fallback })
    }
}
