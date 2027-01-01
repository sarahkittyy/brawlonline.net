//! The netplay Dolphin on another game: a Brawl Mods room or an Other Games game offline, Project Punch, a mod of
//! Project+ in the P+ online flow, and the games a search plays.

use super::closing::from_dolphin;
use super::emissary_launch::{exit_code_hex, run_on_close, signal_text, EmissaryGame, OnClosed};
use super::netplay::{now_ms, rosetta_event};
use super::playback::netplay_test_mode;
use super::{error_text, CardListUse, DolphinManager, ManagerResult, LOG};
use crate::instance::{DolphinInstance, SpawnOptions};
use futures::FutureExt;
use ppo_common::file_exists::file_exists;
use ppo_common::node_path;
use ppo_common::online_games::{online_game, PPLUS_ONLINE_GAME};
use ppo_common::preconditions::Preconditions;
use ppo_common::product::PPLUS_OFFLINE_LAUNCHER_DOL;
use ppo_dolphin_base::netplay_args::{build_netplay_dolphin_args, NetplayArgsInput};
use ppo_dolphin_base::room_handoff::{clear_room_request, read_game_status, StatusRead};
use ppo_dolphin_base::search_game_art::{keep_search_game_art, SEARCH_GAME_ART_FOLDER};
use ppo_dolphin_base::types::{
    DolphinClosedEvent, DolphinEvent, DolphinLaunchType, DolphinNetplayClosedEvent, PlusFamilyLaunchResult, SearchGameLook,
};
use ppo_dolphin_install::disk_space::as_disk_space_error;
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::pplus_release::ensure_netplay_save;
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::card_codes::{active_card_codes_of, extract_card_codes};
use ppo_dolphin_mods::mod_textures::find_mod_textures;
use ppo_dolphin_mods::mods_args::{build_mods_dolphin_args, ModsArgsInput, ModsOfflineSaves, ModsRoomArg};
use ppo_dolphin_mods::plus_family::{
    card_key, identify_plus_family_card, plain_build_name, plus_family_game_settings, replay_mod_build, PlusFamilyGame,
};
use ppo_dolphin_mods::room_files::clear_mod_room_files;
use ppo_dolphin_mods::template_saves::clear_template_seeded_saves;
use ppo_dolphin_mods::types::ModBuild;
use ppo_emissary::launch::{NETPLAY_CODESET, OFFLINE_CODESET};
use ppo_emissary::types::EmissaryFallback;
use ppo_settings::types::PlayProjectPlusWith;
use serde::Serialize;
use std::collections::HashMap;

/// `launchProjectPunch`'s answer: `{ emissaryFallback? }`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPunchLaunch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emissary_fallback: Option<EmissaryFallback>,
}

/// `gameSwitchRequest`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSwitchRequest {
    pub game_id: String,
    /// "unranked" or "ranked".
    pub mode: String,
    pub at: String,
}

/// `_onlineGameSetup`'s answer: a game ready to play online as Play would set it up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnlineGameSetup {
    pub key: String,
    pub name: String,
    pub card: String,
    pub boot: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// `mkdir(dir, { recursive: true })` then `writeFile(file, text)`.
async fn write_with_folder(file: &str, text: &str) -> ManagerResult<()> {
    let dir = node_path::dirname(file);
    ppo_common::fs_stat::create_dir_all_async(&dir).await.map_err(|err| InstallError::io(&err, "mkdir", &dir))?;
    tokio::fs::write(file, text).await.map_err(|err| InstallError::io(&err, "open", file))
}

/// `/^#[0-9a-fA-F]{6}$/`.
fn is_hex_colour(colour: &str) -> bool {
    colour.len() == 7 && colour.starts_with('#') && colour[1..].chars().all(|c| c.is_ascii_hexdigit())
}

impl DolphinManager {
    /// Starts our Dolphin for a Brawl Mods room (docs/design/brawl-mods.md §3): the build instead of
    /// P+ (no P+ files, no online plugin on its SD card), and the room to open or join. It is the
    /// netplay Dolphin (its User folder, the login): Play and a mod room do not run at once.
    /// `on_close` runs when it exits. A `None` `room` plays the game offline, on `offline`'s save (ppo-dolphin-mods' args).
    pub async fn launch_mods_dolphin(
        &self,
        build: &ModBuild,
        room: Option<&ModsRoomArg>,
        on_close: Option<OnClosed>,
        offline: Option<&ModsOfflineSaves>,
    ) -> ManagerResult<()> {
        // (The lock is let go before the message is made: it takes the lock too.)
        let closed = self.state().netplay_dolphin_instance.is_none();
        Preconditions::check_state(closed, self.netplay_open_message())?;
        self.assert_no_brawlback_match()?;
        self.launch_gate().await?;
        self.keep_card_writes().await;
        // A downloaded game's card plays here as it came: our online files come off it first. Played alone, a mod of
        // P+ keeps one: its netplay Code Menu's activation as its offline menu has it (bug report #705: vBrawl and Combo
        // Mode have it OFF there, and their Netplay Launcher is the only one the store has). A room keeps the card's own.
        // Room or not, a mod of P+ keeps its fixed fighter files (bug report #772: Master Chief's up-tilt).
        let plus_family = self.plus_family_card_of(build).await;
        let files = match (&plus_family, room) {
            (Some(card), None) => self.offline_code_menu_fix(build, card).await,
            _ => Vec::new(),
        };
        self.plain_downloaded_card(build.sd_path.as_deref(), files, plus_family.as_ref()).await?;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        self.repair_bundled_dolphin().await?;
        let dolphin_path = installation.find_dolphin_executable().await?;
        self.assert_brawl_online_dolphin(DolphinLaunchType::Netplay, true).await?;
        installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings(DolphinLaunchType::Netplay).await?;
        clear_mod_room_files(&self.netplay_online_dir()).await;
        // Builds' saves that started from P+'s save go, once (ppo-dolphin-mods' template saves).
        if let Err(err) = clear_template_seeded_saves(installation.user_folder(), |message| LOG.warn(message)).await {
            LOG.error(format!("Could not clear the builds' saves made from P+'s save: {}", error_text(&err.into())));
        }
        // (find_mod_textures answers None for any failure: nothing to log.)
        let game_id = build.game_id.clone().flatten();
        let textures =
            find_mod_textures(build.launcher_path.as_deref(), build.sd_path.as_deref(), game_id.as_deref(), installation.user_folder()).await;
        if let Some(textures) = &textures {
            LOG.info(format!("HD textures from the mod's own Dolphin folder: {}", textures.load_path));
        }
        // A mod that is only an SD card: its codes out of the card, for Dolphin to install (docs/design/sd-only-mods.md).
        let codes = active_card_codes_of(build).cloned();
        let card_codes = match &codes {
            Some(codes) => Some(
                extract_card_codes(
                    build.sd_path.as_deref().unwrap_or_default(),
                    codes.clone(),
                    &node_path::join(&[installation.user_folder(), "CardCodes"]),
                )
                .await?,
            ),
            None => None,
        };
        if let Some(codes) = &codes {
            let with = codes.config.as_deref().filter(|c| !c.is_empty()).map(|c| format!(" with {c}")).unwrap_or_default();
            LOG.info(format!("The SD card's codes: {}{with}", codes.gct));
        }
        let user_args = installation.user_args();
        let test_mode = self.test_mode()?;
        let mut params = build_mods_dolphin_args(&ModsArgsInput {
            user_args: &user_args,
            disc_path: &build.disc_path,
            launcher_path: build.launcher_path.as_deref(),
            sd_path: build.sd_path.as_deref(),
            textures: textures.as_ref(),
            card_codes: card_codes.as_ref(),
            room,
            offline,
            test_mode: &test_mode,
        })?;
        // The player's skins, offline; a room plays its host's card on every machine, so only the
        // textures, which this machine alone draws, are the player's there.
        params.extend(self.build_cards_args(if room.is_some() { CardListUse::Textures } else { CardListUse::Offline }, None).await);
        LOG.info(format!(
            "Launching dolphin for {} at path: {dolphin_path} {}",
            if room.is_some() { "a Brawl Mods room" } else { "an Other Games game offline" },
            params.join(" ")
        ));
        let dolphin_instance = DolphinInstance::new(&dolphin_path, params, SpawnOptions::default());
        let weak = self.weak();
        let user_folder = installation.user_folder().to_owned();
        let closed = dolphin_instance.clone();
        dolphin_instance.on_close(move |exit_code, signal| {
            let manager = DolphinManager::from_weak(&weak);
            let on_close = on_close.clone();
            let user_folder = user_folder.clone();
            let closed = closed.clone();
            async move {
                let Some(manager) = manager else {
                    return;
                };
                {
                    let mut state = manager.state();
                    state.netplay_dolphin_instance = None;
                    // (Still open for a closer's wait until its exit line is logged.)
                    state.netplay_closing = Some(closed.clone());
                    state.netplay_other_game = None;
                    state.netplay_plus_family = None;
                }
                let slow_disc = manager.had_slow_disc(&user_folder).await;
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                    exit_code: super::configure::closed_code(exit_code),
                    slow_disc,
                })));
                LOG.warn(format!("Dolphin (Brawl Mods) exit code: {}, signal: {}", exit_code_hex(exit_code), signal_text(signal.as_deref())));
                manager.netplay_exit_logged(&closed);
                manager.keep_card_writes().await;
                // The room file's last words first (why a join failed), then it goes.
                run_on_close(on_close.as_ref(), true).await;
                let online = manager.netplay_online_dir();
                tokio::spawn(async move {
                    clear_mod_room_files(&online).await;
                });
                manager.keep_crash_log(&user_folder, exit_code, signal.as_deref()).await;
            }
            .boxed()
        });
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
        state.netplay_other_game = Some(build.name.clone());
        Ok(())
    }

    /// The Project+ release Play is on (Project Punch's card is made from the card on it).
    pub fn pplus_release_version(&self) -> ManagerResult<String> {
        Ok(self.pplus_release()?.version)
    }

    /// P+'s Netplay Launcher in the netplay User folder: what Play and a mod of P+ boot.
    pub fn netplay_launcher_dol(&self) -> String {
        self.get_installation(DolphinLaunchType::Netplay).netplay_launcher_dol()
    }

    /// P+'s plain SD card in the netplay User folder: Project Punch's card is copied from it.
    pub fn plain_sd_card_image(&self) -> String {
        self.get_installation(DolphinLaunchType::Netplay).sd_card_image()
    }

    /// Starts Project Punch's own SD card (ppo-project-punch): P+ through its Offline
    /// Launcher, no online plugin on the card, so nothing online runs. It plays where Play plays
    /// ("Play Project+ with", bug report #614): in EmissaryRecomp with the Offline Launcher's codeset
    /// (ppo-emissary), else, or when the recomp can't (emissaryFallback, as Play), in the netplay
    /// Dolphin. Either is the netplay game (its User folder, the Brawl save): Play and Project Punch do
    /// not run at once. `on_close` runs when it exits.
    pub async fn launch_project_punch(&self, sd_card_image: &str, on_close: Option<OnClosed>) -> ManagerResult<ProjectPunchLaunch> {
        if self.state().netplay_dolphin_instance.is_some() && !self.close_netplay_for_other_game().await? {
            return Err(InstallError::new(self.netplay_open_message()));
        }
        let closed = self.state().netplay_dolphin_instance.is_none();
        Preconditions::check_state(closed, self.netplay_open_message())?;
        self.assert_not_moving()?;
        self.assert_no_brawlback_match()?;
        self.launch_gate().await?;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        self.repair_bundled_dolphin().await?;
        let dolphin_path = installation.find_dolphin_executable().await?;
        self.assert_brawl_online_dolphin(DolphinLaunchType::Netplay, true).await?;
        installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings(DolphinLaunchType::Netplay).await?;
        let iso_path = self.get_iso_path().await?;
        let iso_path = Preconditions::check_exists(iso_path, "No Brawl disc image set. Choose one in Settings > Game.")?;
        let store_dir = project_plus_store_folder(&self.netplay_folder());
        ensure_netplay_save(&store_dir, installation.user_folder()).await?;
        self.ensure_brawl_save(&installation, &store_dir, false, false).await;
        installation.set_default_iso(&iso_path).await?;
        let offline_dol = node_path::join(&[installation.user_folder(), "Launcher", PPLUS_OFFLINE_LAUNCHER_DOL]);
        let offline = file_exists(&offline_dol).await;
        let boot_file = if offline { offline_dol } else { installation.netplay_launcher_dol() };
        let test_mode = self.test_mode()?;
        let mut emissary_fallback = None;
        if self.0.settings.get().settings.play_project_plus_with == PlayProjectPlusWith::Emissary {
            let overrides = if test_mode.active { test_mode.dolphin_extra_args.clone() } else { Vec::new() };
            let game = EmissaryGame {
                boot_file: Some(boot_file.clone()),
                codeset: Some(if offline { OFFLINE_CODESET } else { NETPLAY_CODESET }.to_owned()),
                // Its settings on its card, as in Dolphin. Shown at Brawl's frame-end token as online (a frame
                // sooner than at the copy): the recomp shows a menu drawn after the token at the copy by itself
                // since v0.7.23 (bug report #663), as Dolphin does, and Play updates it to the latest first.
                card_writes: true,
                present_at_copy: false,
                name: Some("Training Mode".into()),
                on_close: on_close.clone(),
                ..Default::default()
            };
            match self.launch_emissary(sd_card_image, &overrides, game).await? {
                Ok(()) => return Ok(ProjectPunchLaunch { emissary_fallback: None }),
                Err(fallback) => emissary_fallback = Some(fallback),
            }
        }
        let params = build_netplay_dolphin_args(&NetplayArgsInput {
            user_args: installation.user_args(),
            sd_card_image: Some(sd_card_image.to_owned()),
            boot_file: Some(boot_file),
            test_mode: netplay_test_mode(&test_mode),
        })
        .map_err(from_dolphin)?;
        let mut params = params;
        params.extend(self.build_cards_args(CardListUse::Training, Some((PPLUS_ONLINE_GAME.to_owned(), sd_card_image.to_owned()))).await);
        LOG.info(format!("Launching dolphin for Project Punch at path: {dolphin_path} {}", params.join(" ")));
        let dolphin_instance = DolphinInstance::new(&dolphin_path, params, SpawnOptions::default());
        let weak = self.weak();
        let user_folder = installation.user_folder().to_owned();
        let closing = on_close.clone();
        let closed = dolphin_instance.clone();
        dolphin_instance.on_close(move |exit_code, signal| {
            let manager = DolphinManager::from_weak(&weak);
            let on_close = closing.clone();
            let user_folder = user_folder.clone();
            let closed = closed.clone();
            async move {
                let Some(manager) = manager else {
                    return;
                };
                if let Err(e) = manager.update_launcher_settings(DolphinLaunchType::Netplay).await {
                    LOG.error(format!("Error encountered updating launcher settings. {}", error_text(&e)));
                }
                {
                    let mut state = manager.state();
                    state.netplay_dolphin_instance = None;
                    // (Still open for a closer's wait until its exit line is logged.)
                    state.netplay_closing = Some(closed.clone());
                    state.netplay_other_game = None;
                    state.netplay_plus_family = None;
                }
                let slow_disc = manager.had_slow_disc(&user_folder).await;
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                    exit_code: super::configure::closed_code(exit_code),
                    slow_disc,
                })));
                LOG.warn(format!("Dolphin (Project Punch) exit code: {}, signal: {}", exit_code_hex(exit_code), signal_text(signal.as_deref())));
                manager.netplay_exit_logged(&closed);
                // (Before it may play again: that changes the card.)
                manager.keep_card_writes().await;
                run_on_close(on_close.as_ref(), true).await;
                manager.keep_crash_log(&user_folder, exit_code, signal.as_deref()).await;
            }
            .boxed()
        });
        dolphin_instance.on_error(|err| LOG.error(error_text(&err)));
        if let Err(err) = dolphin_instance.start(None).await {
            run_on_close(on_close.as_ref(), false).await;
            if err.is_rosetta_required() {
                self.emit(rosetta_event(DolphinLaunchType::Netplay));
            }
            return Err(err.into());
        }
        super::adapter_let_go::follow(&dolphin_instance, self.netplay_online_dir());
        let mut state = self.state();
        state.netplay_dolphin_instance = Some(dolphin_instance);
        state.netplay_is_emissary = false;
        state.netplay_other_game = Some("Training Mode".into());
        Ok(ProjectPunchLaunch { emissary_fallback })
    }

    /// Starts the netplay Dolphin on a mod of Project+ in the P+ online flow (ppo-dolphin-mods' plus_family,
    /// docs/design/pplus-mods.md §4): the downloaded game's one SD card with our plugin written into it
    /// (sd_card_in_place; never a card the player added), booted from P+'s
    /// Netplay Launcher on the build's disc (a build with launchers of its own, REX: the game's, with
    /// MMU emulation off: plus_family's game settings). The game then names its build to mm itself, which pairs
    /// it and admits it to rooms only with the same build. A build that is not a supported release
    /// (another mod, another release, no card) is not started: `unsupported`.
    /// It is the netplay Dolphin (its User folder, the login): Play and a mod do not run at once.
    /// As Play: one start at a time. A call for the same game while one runs gets that start's
    /// result; Play, a playback or another game waits for it.
    pub async fn launch_plus_family_dolphin(&self, build: &ModBuild, on_close: Option<OnClosed>) -> ManagerResult<PlusFamilyLaunchResult> {
        let manager = self.clone();
        let mine = build.clone();
        let name = build.name.clone();
        let on_join = move || LOG.warn(format!("{name} is asked for again while it is starting: waiting for that start"));
        let result = self
            .0
            .plus_family_starts
            .run(
                build.id.clone(),
                move || async move {
                    let _turn = manager.0.sd_card_starts.lock().await;
                    manager.launch_plus_family_dolphin_inner(&mine, on_close).await
                },
                Some(&on_join),
            )
            .await;
        match result {
            Ok(result) => Ok(result),
            Err(err) => Err(as_disk_space_error(err, &self.netplay_folder(), "the game", None, None).await),
        }
    }

    /// The match a search of several games found in a game this Dolphin could not switch to by itself (game-status.json
    /// `switchTo`, docs/design/game-switch.md §4.3), as mm's id of that game and the mode, or `None`. `at` tells one
    /// request from the next.
    pub async fn game_switch_request(&self) -> Option<GameSwitchRequest> {
        if self.state().netplay_dolphin_instance.is_none() {
            return None;
        }
        let StatusRead::Fresh { status } = read_game_status(&self.netplay_online_dir(), now_ms()).await else {
            return None;
        };
        let s = status.0.get("switchTo")?;
        let game = s.get("game").and_then(|g| g.as_str())?;
        let at = s.get("at").and_then(|a| a.as_str())?;
        let game_id = if game.starts_with("Project+:") { PPLUS_ONLINE_GAME.to_owned() } else { replay_mod_build(Some(game))?.id.clone() };
        if game_id.is_empty() {
            return None;
        }
        let mode = if s.get("mode").and_then(|m| m.as_str()) == Some("ranked") { "ranked" } else { "unranked" };
        Some(GameSwitchRequest { game_id, mode: mode.to_owned(), at: at.to_owned() })
    }

    /// Whether the netplay game's window is the one in front (game-status.json `focused`): false with no game open,
    /// `None` when the open one doesn't say (one still starting, or from before the field). And whether the game is
    /// still in an Unranked or Ranked search, not connected to an opponent yet (`search`).
    pub async fn netplay_focused(&self) -> (Option<bool>, bool) {
        if !self.is_netplay_running() {
            return (Some(false), false);
        }
        match read_game_status(&self.netplay_online_dir(), now_ms()).await {
            StatusRead::Fresh { status } => (status.focused(), status.searching()),
            _ => (None, false),
        }
    }

    /// Game `id` (mm's) ready to play online as Play would set it up: its card with the online plugin, its boot file and
    /// its build key, and the Dolphin settings a build with its own launcher boots with (a game switch can boot it in the
    /// open Dolphin, so they are written ahead). `None` when it is not installed. `shown` false for the snapshots made
    /// ahead: a card copy it makes is not shown on the Play button.
    pub async fn online_game_setup(&self, id: &str, shown: bool) -> ManagerResult<Option<OnlineGameSetup>> {
        self.keep_card_writes().await;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        if id == PPLUS_ONLINE_GAME {
            let boot = installation.netplay_launcher_dol();
            let in_use = self.state().playback_has_card(&installation.sd_card_image());
            let card = self.install_online_plugin(&installation, false, in_use, None).await?.filter(|c| !c.is_empty());
            let key = match &card {
                Some(card) => card_key(card, "Project+", &boot).await.filter(|k| !k.is_empty()),
                None => None,
            };
            return Ok(match (card, key) {
                (Some(card), Some(key)) => Some(OnlineGameSetup { key, name: online_game(Some(PPLUS_ONLINE_GAME)).name.to_string(), card, boot, folder: None }),
                _ => None,
            });
        }
        let builds = self.state().mod_builds.clone().map(|f| f()).unwrap_or_default();
        for build in builds {
            let Some(sd_path) = build.sd_path.clone().filter(|s| !s.is_empty()) else {
                continue;
            };
            if build.missing == Some(true) {
                continue;
            }
            let game = PlusFamilyGame { sd_path: build.sd_path.clone(), launcher_path: build.launcher_path.clone() };
            let card = identify_plus_family_card(&game, &installation.netplay_launcher_dol()).await;
            let Some(card) = card.filter(|c| c.build.id == id) else {
                continue;
            };
            if let Some(settings) = plus_family_game_settings(&card) {
                write_with_folder(&node_path::join(&[installation.user_folder(), &settings.file]), &settings.text).await?;
            }
            let in_use = self.state().playback_has_card(&sd_path);
            let sd_card_image = self.prepare_plus_family_sd_card(&sd_path, &card, DolphinLaunchType::Netplay, in_use, shown).await?;
            return Ok(Some(OnlineGameSetup {
                key: card.key.clone(),
                name: plain_build_name(&card.build.name, card.build.catalog_id.as_deref()),
                card: sd_card_image,
                boot: card.boot_file.clone(),
                folder: Some(card.build.folder.clone()),
            }));
        }
        Ok(None)
    }

    /// The games an Unranked or Ranked search started from the launcher plays (docs/design/game-switch.md §4.6): each
    /// one's SD card with the online plugin (made now when it is not there yet: a first copy of a mod's card can take a
    /// while), its boot file and its key, in `<User>/Online/search-games.json`, which the game reads for every search
    /// and its character select's games button changes. A game that can't be set up is left out. Returns the names of
    /// the games in the list. Empty `ids`: the list is cleared (a Launch or a search of one game).
    pub async fn prepare_search_games(&self, ids: &[String], looks: &HashMap<String, SearchGameLook>) -> ManagerResult<Vec<String>> {
        self.hold_snapshot_makers();
        let mut games: Vec<serde_json::Value> = Vec::new();
        let mut names: Vec<String> = Vec::new();
        let dir = self.netplay_online_dir();
        let art_dir = node_path::join(&[&dir, SEARCH_GAME_ART_FOLDER]);
        for id in ids {
            let result: ManagerResult<()> = async {
                let Some(game) = self.online_game_setup(id, true).await? else {
                    return Ok(());
                };
                // Its banner on a game switch to it (docs/design/game-switch.md §4.8): its chip's picture and colour.
                let look = looks.get(id).cloned().unwrap_or_default();
                let mut art: Option<String> = None;
                if let Some(url) = look.art.as_deref().filter(|a| !a.is_empty()) {
                    ppo_common::fs_stat::create_dir_all_async(&art_dir).await.map_err(|err| InstallError::io(&err, "mkdir", &art_dir))?;
                    // (Without the app's image host, no picture is kept.)
                    if let Some(host) = self.0.host.search_game_art_host() {
                        art = match keep_search_game_art(host.as_ref(), url, &art_dir, id).await {
                            Ok(art) => art,
                            Err(err) => {
                                LOG.warn(format!("{id}'s picture for the game switch could not be kept: {}", error_text(&from_dolphin(err))));
                                None
                            }
                        };
                    }
                }
                let color = look.color.filter(|c| is_hex_colour(c));
                let mut entry = serde_json::Map::new();
                entry.insert("key".into(), game.key.into());
                entry.insert("name".into(), game.name.clone().into());
                entry.insert("card".into(), game.card.into());
                entry.insert("boot".into(), game.boot.into());
                if let Some(art) = art.filter(|a| !a.is_empty()) {
                    entry.insert("art".into(), art.into());
                }
                if let Some(color) = color {
                    entry.insert("color".into(), color.into());
                }
                games.push(serde_json::Value::Object(entry));
                names.push(game.name);
                Ok(())
            }
            .await;
            if let Err(err) = result {
                LOG.warn(format!("{id} is left out of the search: {}", err.message));
            }
        }
        ppo_common::fs_stat::create_dir_all_async(&dir).await.map_err(|err| InstallError::io(&err, "mkdir", &dir))?;
        let file = node_path::join(&[&dir, "search-games.json"]);
        let tmp = format!("{file}.tmp");
        let text = serde_json::json!({ "version": 1, "games": games, "onlyThis": false }).to_string();
        tokio::fs::write(&tmp, text).await.map_err(|err| InstallError::io(&err, "open", &tmp))?;
        ppo_common::node_fs::rename(&tmp, &file).await.map_err(InstallError::from)?;
        // The cards may have just been made ready: a Dolphin that is open reads the list again when it
        // switches to one of them.
        if !names.is_empty() && self.state().netplay_dolphin_instance.is_some() {
            self.build_cards_args(CardListUse::Play { running: true }, None).await;
        }
        let list = names.join(", ");
        LOG.info(format!("Search of {}", if list.is_empty() { "this game only" } else { &list }));
        Ok(names)
    }

    async fn launch_plus_family_dolphin_inner(&self, build: &ModBuild, on_close: Option<OnClosed>) -> ManagerResult<PlusFamilyLaunchResult> {
        if self.state().netplay_dolphin_instance.is_some() && !self.close_netplay_if_idle().await? {
            return Err(InstallError::new("Dolphin is already open with a game. Close it first."));
        }
        let closed = self.state().netplay_dolphin_instance.is_none();
        Preconditions::check_state(closed, "Dolphin is already open. Close it first.")?;
        self.assert_not_moving()?;
        self.assert_no_brawlback_match()?;
        if build.missing == Some(true) {
            return Err(InstallError::new(format!("{}'s files are missing.", build.name)));
        }
        self.launch_gate().await?;
        self.keep_card_writes().await;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        self.repair_bundled_dolphin().await?;
        let dolphin_path = installation.find_dolphin_executable().await?;
        self.assert_brawl_online_dolphin(DolphinLaunchType::Netplay, true).await?;
        installation.ensure_user_folder(None).await?;
        self.update_dolphin_settings(DolphinLaunchType::Netplay).await?;
        // P+'s Netplay Launcher boots a P+Ex build (they ship P+'s own launcher files), the game's own
        // launcher a build with its own (REX): the key mm knows the build by is of that boot file.
        let pplus_boot = installation.netplay_launcher_dol();
        // P+'s launcher files, which a P+Ex build boots from: a player who only plays mods has no Project+ install.
        // (The Offline Launcher too: a build on its normal codes boots that one.)
        let offline_boot = node_path::join(&[&node_path::dirname(&pplus_boot), PPLUS_OFFLINE_LAUNCHER_DOL]);
        if !file_exists(&pplus_boot).await || !file_exists(&offline_boot).await {
            self.ensure_mod_boot_files(&installation).await?;
        }
        let game = PlusFamilyGame { sd_path: build.sd_path.clone(), launcher_path: build.launcher_path.clone() };
        let card = identify_plus_family_card(&game, &pplus_boot).await;
        let (Some(card), Some(sd_path)) = (card, build.sd_path.clone().filter(|s| !s.is_empty())) else {
            LOG.warn(format!("Not starting {} for online play: its SD card is not a supported release", build.name));
            return Ok(PlusFamilyLaunchResult::Unsupported);
        };
        if !self.is_downloaded_card(Some(&sd_path)) {
            LOG.warn(format!("Not starting {} for online play: its SD card is one the player added ({sd_path})", build.name));
            return Ok(PlusFamilyLaunchResult::Unsupported);
        }
        let boot_file = card.boot_file.clone();
        if let Some(settings) = plus_family_game_settings(&card) {
            write_with_folder(&node_path::join(&[installation.user_folder(), &settings.file]), &settings.text).await?;
        }
        if !file_exists(&build.disc_path).await {
            return Err(InstallError::new(format!("Could not find the disc image: {}", build.disc_path)));
        }
        let store_dir = project_plus_store_folder(&self.netplay_folder());
        ensure_netplay_save(&store_dir, installation.user_folder()).await?;
        self.ensure_brawl_save(&installation, &store_dir, false, false).await;
        self.subspace_to_main(&installation, card.build.catalog_id.as_deref().unwrap_or(&card.build.id)).await;
        installation.set_default_iso(&build.disc_path).await?;
        let in_use = self.state().playback_has_card(&sd_path);
        let sd_card_image = self.prepare_plus_family_sd_card(&sd_path, &card, DolphinLaunchType::Netplay, in_use, true).await?;
        let test_mode = self.test_mode()?;
        // "Play Project+ with: EmissaryRecomp": the mod plays there too, on the same card, with its
        // folder's codeset and its boot file's name for its build. When the recomp can't play,
        // Dolphin does, as for Play.
        if self.0.settings.get().settings.play_project_plus_with == PlayProjectPlusWith::Emissary {
            let overrides = if test_mode.active { test_mode.dolphin_extra_args.clone() } else { Vec::new() };
            let game = EmissaryGame {
                boot_file: Some(boot_file.clone()),
                folder: Some(card.build.folder.clone()),
                name: Some(card.build.name.clone()),
                catalog_id: build.catalog_id.clone(),
                plus_family: Some(card.build.id.clone()),
                on_close: on_close.clone(),
                ..Default::default()
            };
            // (An answer other than "started" cannot come: launch_emissary only starts or falls back.)
            match self.launch_emissary(&sd_card_image, &overrides, game).await? {
                Ok(()) => {
                    LOG.info(format!("{} ({}) plays in EmissaryRecomp", card.build.name, card.key));
                    return Ok(PlusFamilyLaunchResult::Started { id: card.build.id.clone(), name: card.build.name.clone() });
                }
                Err(fallback) => LOG.warn(format!(
                    "{} plays with Dolphin, not EmissaryRecomp: {}",
                    card.build.name,
                    serde_json::to_string(&fallback).expect("a fallback is JSON")
                )),
            }
        }
        let own_card = card.build.catalog_id.clone().map(|id| (id, sd_card_image.clone()));
        let mut params = build_netplay_dolphin_args(&NetplayArgsInput {
            user_args: installation.user_args(),
            sd_card_image: Some(sd_card_image),
            boot_file: Some(boot_file),
            test_mode: netplay_test_mode(&test_mode),
        })
        .map_err(from_dolphin)?;
        params.extend(self.build_cards_args(CardListUse::Play { running: false }, own_card).await);
        LOG.info(format!("Launching dolphin for {} ({}) at path: {dolphin_path} {}", card.build.name, card.key, params.join(" ")));
        let dolphin_instance = DolphinInstance::new(&dolphin_path, params, SpawnOptions::default());
        let weak = self.weak();
        let closed = dolphin_instance.clone();
        let user_folder = installation.user_folder().to_owned();
        let closing = on_close.clone();
        let build_id = card.build.id.clone();
        dolphin_instance.on_close(move |exit_code, signal| {
            let manager = DolphinManager::from_weak(&weak);
            let on_close = closing.clone();
            let user_folder = user_folder.clone();
            let closed = closed.clone();
            let build_id = build_id.clone();
            async move {
                let Some(manager) = manager else {
                    return;
                };
                if let Err(e) = manager.update_launcher_settings(DolphinLaunchType::Netplay).await {
                    LOG.error(format!("Error encountered updating launcher settings. {}", error_text(&e)));
                }
                let on_purpose = {
                    let mut state = manager.state();
                    let on_purpose = state.netplay_closed_on_purpose.as_ref().is_some_and(|i| i.same(&closed));
                    if on_purpose {
                        state.netplay_closed_on_purpose = None;
                    }
                    state.netplay_dolphin_instance = None;
                    // (Still open for a closer's wait until its exit line is logged.)
                    state.netplay_closing = Some(closed.clone());
                    state.netplay_other_game = None;
                    state.netplay_plus_family = None;
                    state.netplay_catalog_id = None;
                    state.netplay_start = None;
                    on_purpose
                };
                let slow_disc = !on_purpose && manager.had_slow_disc(&user_folder).await;
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                    exit_code: if on_purpose { Some(0) } else { super::configure::closed_code(exit_code) },
                    slow_disc,
                })));
                // A room request the game never picked up must not act on the next start.
                let online = manager.netplay_online_dir();
                tokio::spawn(async move {
                    clear_room_request(&online, None).await;
                });
                LOG.warn(format!("Dolphin ({build_id}) exit code: {}, signal: {}", exit_code_hex(exit_code), signal_text(signal.as_deref())));
                manager.netplay_exit_logged(&closed);
                manager.keep_card_writes().await;
                run_on_close(on_close.as_ref(), true).await;
                if !on_purpose {
                    manager.keep_crash_log(&user_folder, exit_code, signal.as_deref()).await;
                }
            }
            .boxed()
        });
        dolphin_instance.on_error(|err| LOG.error(error_text(&err)));
        if let Err(err) = dolphin_instance.start(None).await {
            run_on_close(on_close.as_ref(), true).await;
            if err.is_rosetta_required() {
                self.emit(rosetta_event(DolphinLaunchType::Netplay));
            }
            return Err(err.into());
        }
        super::adapter_let_go::follow(&dolphin_instance, self.netplay_online_dir());
        let mut state = self.state();
        state.netplay_dolphin_instance = Some(dolphin_instance);
        state.netplay_other_game = Some(card.build.name.clone());
        state.netplay_plus_family = Some(card.build.id.clone());
        state.netplay_catalog_id = build.catalog_id.clone();
        Ok(PlusFamilyLaunchResult::Started { id: card.build.id.clone(), name: card.build.name.clone() })
    }
}
