//! EmissaryRecomp as the netplay game or the playback program.

use super::{error_text, map_get, CardListUse, DolphinManager, ManagerResult, LOG};
use crate::instance::{start_now, DolphinInstance, SpawnOptions};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path;
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::config::ini_file::IniFile;
use ppo_dolphin_base::crash_log::try_keep_emissary_log;
use ppo_dolphin_base::js::JsNumber;
use ppo_dolphin_base::netplay_args::LOGGING_CONFIG_ARGS;
use ppo_dolphin_base::repeat_play::NetplayStart;
use ppo_dolphin_base::room_handoff::clear_room_request;
use ppo_dolphin_base::types::{DolphinClosedEvent, DolphinEvent, DolphinLaunchType, DolphinNetplayClosedEvent, DolphinSetupPhase};
use ppo_dolphin_install::local_installation::LocalDolphinInstallation;
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::pplus_release::netplay_save_store;
use ppo_dolphin_install::InstallError;
use ppo_emissary::emissary::{PlayPrepared, Prepared};
use ppo_emissary::launch::{config_ini_overrides, prepare_emissary_launch, multiview_window_config, seed_playback_user_data, set_config_value, CodeFolders, ConfigIniOverride, EmissaryLaunchInput};
use ppo_emissary::types::{EmissaryFallback, EmissaryJob, EmissaryStatus};
use std::sync::Arc;

/// What runs when a game closes (`onClose`), its failure logged.
pub type OnClosed = Arc<dyn Fn() -> BoxFuture<'static, ManagerResult<()>> + Send + Sync>;

/// `_launchEmissary`'s `game`: what the netplay Dolphin would boot on that card.
#[derive(Clone, Default)]
pub(crate) struct EmissaryGame {
    pub boot_file: Option<String>,
    pub folder: Option<String>,
    pub name: Option<String>,
    pub catalog_id: Option<String>,
    /// mm's id of the mod of Project+ it is (netplayPlusFamily).
    pub plus_family: Option<String>,
    pub on_close: Option<OnClosed>,
    pub codeset: Option<String>,
    pub card_writes: bool,
    pub present_at_copy: bool,
}

/// `_emissaryPlayback`'s answer: the playback program, its version and its environment.
pub(crate) struct RecompStart {
    pub exe: String,
    pub version: String,
    pub env: Vec<(String, String)>,
}

/// The code folders of the mods of Project+ (as ppo-dolphin-mods' plus_family has them), which
/// EmissaryRecomp's launch reads.
pub(crate) fn code_folders() -> CodeFolders {
    Arc::new(|folder: &str| ppo_dolphin_mods::plus_family::code_folders(folder))
}

/// Custom Emissary splash & icon assets applied before launching EmissaryRecomp so updates keep them.
const CUSTOM_EMISSARY_ASSETS: &[(&str, &[u8])] = &[
    ("emissary_wordmark.png", include_bytes!("../../assets/emissary_wordmark.png")),
    ("emissary_mask.png", include_bytes!("../../assets/emissary_mask.png")),
    ("emissary.png", include_bytes!("../../assets/emissary.png")),
];

fn apply_custom_wordmark(exe: &str) {
    let dir = node_path::join(&[&node_path::dirname(exe), "Sys", "Resources"]);
    use std::io::Write;
    for (name, bytes) in CUSTOM_EMISSARY_ASSETS {
        let target = node_path::join(&[&dir, name]);
        let path = std::path::Path::new(&target);
        if !path.is_file() {
            continue;
        }
        if std::fs::read(path).ok().is_some_and(|cur| cur.as_slice() == *bytes) {
            continue;
        }
        // Overwrite in place so NTFS hard links between versions/<tag> and program/ stay linked.
        match std::fs::OpenOptions::new().write(true).truncate(true).open(path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(bytes) {
                    LOG.warn(format!("EmissaryRecomp: custom {name} write failed: {err}"));
                }
            }
            Err(err) => LOG.warn(format!("EmissaryRecomp: custom {name} open failed: {err}")),
        }
    }
}

/// `env[name] = value` on the environment in its object's key order.
fn set_env(env: &mut Vec<(String, String)>, name: &str, value: String) {
    match env.iter_mut().find(|(k, _)| k == name) {
        Some(entry) => entry.1 = value,
        None => env.push((name.to_owned(), value)),
    }
}

fn env_of<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// `exitCode?.toString(16)`.
pub(crate) fn exit_code_hex(code: Option<i64>) -> String {
    code.map_or_else(|| "undefined".to_owned(), |code| ppo_common::js::number_to_string_hex(code as f64))
}

/// `${signal}`.
pub(crate) fn signal_text(signal: Option<&str>) -> String {
    signal.unwrap_or("null").to_owned()
}

/// An EmissaryRecomp error as the manager rethrows it.
pub(crate) fn from_emissary(err: ppo_emissary::error::EmissaryError) -> InstallError {
    InstallError::new(err.message().to_owned())
}

/// `Promise.resolve(onClose?.()).catch((err) => log.error(err))`.
pub(crate) async fn run_on_close(on_close: Option<&OnClosed>, log_failure: bool) {
    if let Some(on_close) = on_close {
        if let Err(err) = on_close().await {
            if log_failure {
                LOG.error(error_text(&err));
            }
        }
    }
}

impl DolphinManager {
    /// The `-C` settings a Dolphin start gets, written into `user_folder`'s Config/*.ini for the core in
    /// EmissaryRecomp (it reads only those files): the logging every start gets, and `dolphin_overrides`.
    pub(crate) async fn write_core_config(&self, user_folder: &str, dolphin_overrides: &[String]) -> ManagerResult<Vec<ConfigIniOverride>> {
        let mut args: Vec<String> = LOGGING_CONFIG_ARGS.iter().map(|a| (*a).to_owned()).collect();
        args.extend(dolphin_overrides.iter().cloned());
        let overrides = config_ini_overrides(&args);
        let mut files: Vec<String> = Vec::new();
        for o in &overrides {
            if !files.contains(&o.file) {
                files.push(o.file.clone());
            }
        }
        for file in files {
            let path = node_path::join(&[user_folder, "Config", &file]);
            let mine: Vec<ConfigIniOverride> = overrides.iter().filter(|x| x.file == file).cloned().collect();
            let saved = IniFile::modify(&path, |mut ini| async move {
                for o in &mine {
                    ini.get_or_create_section(&o.section).set(&o.key, &o.value);
                }
                ini.save().await
            })
            .await;
            saved.map_err(InstallError::from)?;
        }
        Ok(overrides)
    }

    /// EmissaryRecomp for a replay, highlights or a spectated game (when Play plays with it): its
    /// playback program (EmissaryRecomp.prepareForPlayback), set up as Play's is (prepareEmissaryLaunch)
    /// but in its own UserData, with the playback Dolphin's User folder as the core's
    /// (BRAWL_ONLINE_CORE: its settings, Brawl save, the spectated games' folder and the logs) and
    /// `sd_card_image`, the card that Dolphin would boot. The caller adds the comm file
    /// (BRAWL_ONLINE_REPLAY_COMM). `None` when it can't play: the playback Dolphin plays (and the log says why).
    /// The launcher's Background Audio into the recomp's Config.toml (`[audio] background_audio`), read at its start.
    async fn write_background_audio(&self, user_data: &str) {
        let on = self.0.settings.get_background_audio();
        if let Err(err) = set_config_value(user_data, "audio", "background_audio", if on { "true" } else { "false" }).await {
            LOG.warn(format!("EmissaryRecomp: Background Audio not written: {}", err.message()));
        }
    }

    /// A Multiview cell's game opens as a window at its cell (multiview_window_config), from the rectangle the
    /// launcher keeps for playback instance `id` (set_playback_window), not fullscreen as the player's game may.
    async fn write_multiview_window(&self, user_data: &str, id: &str) {
        let window = map_get(&self.state().playback_windows, id).cloned();
        let rect = window.and_then(|w| {
            let int = |k: &str| w.get(k).and_then(|v| v.as_f64()).filter(|v| v.is_finite()).map(|v| v.round() as i64);
            let (x, y, width, height) = (int("x")?, int("y")?, int("width")?, int("height")?);
            Some((x, y, u64::try_from(width).ok()?, u64::try_from(height).ok()?))
        });
        let config = node_path::join(&[user_data, "Config.toml"]);
        let existing = tokio::fs::read(&config).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        if let Err(err) = tokio::fs::write(&config, multiview_window_config(&existing, rect)).await {
            LOG.warn(format!("EmissaryRecomp: the Multiview cell's window not written: {err}"));
        }
    }

    pub(crate) async fn emissary_playback(
        &self,
        sd_card_image: &str,
        installation: &LocalDolphinInstallation,
        dolphin_exe: &str,
        folder: Option<String>,
        boot_file: Option<String>,
        root: &str,
        cards: CardListUse,
    ) -> Option<RecompStart> {
        let Some(emissary) = self.emissary() else {
            LOG.warn("Playing back in Dolphin, not EmissaryRecomp: it isn't set up");
            return None;
        };
        let result: ManagerResult<Option<RecompStart>> = async {
            let prepared = emissary.prepare_for_playback_in(folder.is_some(), root).await.map_err(from_emissary)?;
            let (exe, version) = match prepared {
                Prepared::Why { why } => {
                    LOG.warn(format!("Playing back in Dolphin, not EmissaryRecomp: {why}"));
                    return Ok(None);
                }
                Prepared::Exe { exe, version } => (exe, version),
            };
            let test_mode = self.test_mode()?;
            let overrides = if test_mode.active { test_mode.dolphin_extra_args.clone() } else { Vec::new() };
            self.write_core_config(installation.user_folder(), &overrides).await?;
            seed_playback_user_data(&emissary.user_data(), &emissary.playback_user_data_named(root)).await.map_err(from_emissary)?;
            let input = EmissaryLaunchInput {
                user_data: emissary.playback_user_data_named(root),
                game_folder: emissary.game_root().await,
                sd_card_image: sd_card_image.to_owned(),
                netplay_save: netplay_save_store(&project_plus_store_folder(&self.netplay_folder())),
                netplay_nand: installation.nand_root().await,
                online_user_folder: installation.user_folder().to_owned(),
                folder,
                boot_file,
                codeset: None,
                card_writes: false,
                present_at_copy: false,
            };
            let log = |message: &str| LOG.info(format!("(playback) {message}"));
            let build = input.folder.as_deref().and_then(|f| ppo_dolphin_mods::plus_family::plus_family_builds().iter().find(|b| b.folder == f).and_then(|b| b.catalog_id.clone()));
            let mut env = prepare_emissary_launch(&input, &code_folders(), Some(&log)).await.map_err(from_emissary)?;
            self.share_textures(&mut env, sd_card_image, build.clone()).await;
            // A card of no known build has no skins.
            if cards != CardListUse::Textures && (input.folder.is_none() || build.is_some()) {
                self.share_skins(&mut env, cards, sd_card_image, Some(build.unwrap_or_else(|| PPLUS_ONLINE_GAME.to_owned()))).await;
            }
            self.write_background_audio(&input.user_data).await;
            if root.starts_with("multiview-") {
                self.write_multiview_window(&input.user_data, root).await;
                // Its window opens without taking the keyboard, so the new game is silent until it is clicked
                // (docs/design/multiview.md §3). Releases before it ignore it.
                set_env(&mut env, "AURORA_SHOW_INACTIVE", "1".to_owned());
            }
            // Dolphin's Controllers window over the game (its Controls menu), on the same User folder.
            set_env(&mut env, "BRAWL_ONLINE_DOLPHIN", dolphin_exe.to_owned());
            apply_custom_wordmark(&exe);
            Ok(Some(RecompStart { exe, version, env }))
        }
        .await;
        match result {
            Ok(start) => start,
            Err(err) => {
                LOG.error(format!("Playing back in Dolphin, not EmissaryRecomp: {}", err.message));
                None
            }
        }
    }

    /// EmissaryRecomp shows the custom textures the netplay Dolphin does, of the build whose card plays, and of the one
    /// a game switch goes to: the list of their folders and the card it starts with. Nothing while Load Custom Textures
    /// is off. An older recomp ignores both.
    async fn share_textures(&self, env: &mut Vec<(String, String)>, sd_card_image: &str, build: Option<String>) {
        let Some(cards) = self.state().build_cards.clone() else { return };
        if ppo_dolphin_mods::mod_textures::read_hires_textures_setting(&self.netplay_user_folder()).await != Some(true) {
            return;
        }
        let own = build.unwrap_or_else(|| PPLUS_ONLINE_GAME.to_owned());
        match cards.texture_folders(Some((own, sd_card_image.to_owned()))).await {
            Ok(Some(file)) => {
                set_env(env, "BRAWL_TEXTURE_FOLDERS", file);
                set_env(env, "BRAWL_TEXTURE_CARD", sd_card_image.to_owned());
            }
            Ok(None) => {}
            Err(err) => LOG.warn(format!("EmissaryRecomp starts without the custom textures: {err}")),
        }
    }

    /// EmissaryRecomp reads the cards through the same overlays of the player's skins as Dolphin (build_cards_args), its
    /// own card and those a game switch goes to. `build`: the catalog game whose card `sd_card_image` is; None for a card
    /// that is no installed build's. An older recomp ignores both.
    pub(crate) async fn share_skins(&self, env: &mut Vec<(String, String)>, for_: CardListUse, sd_card_image: &str, build: Option<String>) {
        let Some(cards) = self.state().build_cards.clone() else { return };
        match cards.list(for_, build.map(|id| (id, sd_card_image.to_owned()))).await {
            Ok(file) => {
                set_env(env, "BRAWL_SD_CARD_LIST", cards.recomp_list(&file));
                set_env(env, "BRAWL_SD_CARD", sd_card_image.to_owned());
            }
            Err(err) => LOG.error(format!("EmissaryRecomp starts without the skins: {err}")),
        }
    }

    /// Starts EmissaryRecomp as the netplay game (docs/design/brawl-recompiled.md §8): it is the
    /// netplay instance while it runs, so Play and the room hand-off (`User/Online`) treat it as they
    /// treat Dolphin; Brawl Online's core in it reads the netplay User folder (BRAWL_ONLINE_CORE).
    /// A newer release is downloaded first, with its progress on the Play button
    /// (EmissaryRecomp.prepareForPlay). `Err` of the answer: why Dolphin plays instead when it can't.
    /// `dolphin_overrides`: test mode's `-C` settings, written into Dolphin.ini for the core.
    pub(crate) async fn launch_emissary(
        &self,
        sd_card_image: &str,
        dolphin_overrides: &[String],
        game: EmissaryGame,
    ) -> ManagerResult<Result<(), EmissaryFallback>> {
        let Some(emissary) = self.emissary() else {
            return Ok(Err(EmissaryFallback::Status { status: EmissaryStatus::NotInstalled }));
        };
        let plus_family = game.folder.is_some();
        let prepared = self
            .with_progress(DolphinLaunchType::Netplay, DolphinSetupPhase::UpdateEmissary, |on_progress| {
                let emissary = emissary.clone();
                async move {
                    let on_job = Arc::new(move |job: &EmissaryJob| {
                        let (current, total) = if job.total > 0.0 { (job.current, job.total) } else { (1.0, 1.0) };
                        on_progress(current, total);
                    });
                    emissary.prepare_for_play(Some(on_job), plus_family).await
                }
            })
            .await
            .map_err(from_emissary)?;
        let (exe, version) = match prepared {
            PlayPrepared::Fallback { fallback } => {
                LOG.warn(format!("Playing with Dolphin, not EmissaryRecomp: {}", serde_json::to_string(&fallback).expect("a fallback is JSON")));
                return Ok(Err(fallback));
            }
            PlayPrepared::Exe { exe, version } => (exe, version),
        };
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        // Its core reads the input delay from the same Dolphin.ini: Match Offline plays a frame less when it interpolates.
        let interpolates = emissary.interpolates().await;
        let delay = self.input_delay_for_game(interpolates);
        installation
            .update_settings(&PartialSyncedDolphinSettings {
                input_delay: Some(JsNumber(f64::from(delay.input_delay))),
                offline_input_delay: Some(JsNumber(f64::from(delay.offline_input_delay))),
                ..Default::default()
            })
            .await?;
        if interpolates {
            LOG.info(format!(
                "EmissaryRecomp interpolates: input delay {}, offline {}",
                self.0.settings.get_game_input_delay(true),
                self.0.settings.get_offline_delay_frames(true)
            ));
        }
        let overrides = self.write_core_config(installation.user_folder(), dolphin_overrides).await?;
        if !dolphin_overrides.is_empty() {
            let names: Vec<String> = overrides.iter().map(|o| format!("{} {}.{}", o.file, o.section, o.key)).collect();
            LOG.info(format!("EmissaryRecomp (test mode): Config gets {}", names.join(", ")));
        }
        let input = EmissaryLaunchInput {
            user_data: emissary.user_data(),
            game_folder: emissary.game_root().await,
            sd_card_image: sd_card_image.to_owned(),
            netplay_save: netplay_save_store(&project_plus_store_folder(&self.netplay_folder())),
            netplay_nand: installation.nand_root().await,
            online_user_folder: installation.user_folder().to_owned(),
            folder: game.folder.clone(),
            boot_file: game.boot_file.clone(),
            codeset: game.codeset.clone(),
            card_writes: game.card_writes,
            present_at_copy: game.present_at_copy,
        };
        let log = |message: &str| LOG.info(message);
        let mut env = prepare_emissary_launch(&input, &code_folders(), Some(&log)).await.map_err(from_emissary)?;
        self.share_textures(&mut env, sd_card_image, game.catalog_id.clone()).await;
        if !game.card_writes {
            let build = if plus_family { game.catalog_id.clone() } else { Some(PPLUS_ONLINE_GAME.to_owned()) };
            self.share_skins(&mut env, CardListUse::Play { running: false }, sd_card_image, build).await;
        } else if emissary.keeps_card_writes(&exe).await {
            // A card the game writes, Training Mode's. The writes go beside it, as Dolphin's, for keep_card_writes: an
            // older recomp would lose them, or write the skins' file tables on the card, so it plays without skins.
            self.share_skins(&mut env, CardListUse::Training, sd_card_image, Some(PPLUS_ONLINE_GAME.to_owned())).await;
            set_env(&mut env, "BRAWL_SD_KEEP_WRITES", "1".to_owned());
        }
        self.write_background_audio(&input.user_data).await;
        // Dolphin's Controllers window, which the recomp opens over the game (its Controls menu): the
        // netplay Dolphin, on the same User folder, as configureDolphin starts it.
        match installation.find_dolphin_executable().await {
            Ok(dolphin_exe) => set_env(&mut env, "BRAWL_ONLINE_DOLPHIN", dolphin_exe),
            Err(err) => LOG.warn(format!("EmissaryRecomp: no netplay Dolphin for its Controllers window: {}", error_text(&err))),
        }
        apply_custom_wordmark(&exe);
        LOG.info(format!(
            "Launching EmissaryRecomp {version}{} at path: {exe} (BRAWL_ONLINE_CORE={}, BRAWL_ONLINE_BOOT_FILE={})",
            game.name.as_ref().map(|n| format!(" for {n}")).unwrap_or_default(),
            env_of(&env, "BRAWL_ONLINE_CORE").unwrap_or("undefined"),
            env_of(&env, "BRAWL_ONLINE_BOOT_FILE").unwrap_or("none"),
        ));
        let instance = DolphinInstance::new(&exe, Vec::new(), SpawnOptions { env: Some(env), cwd: Some(node_path::dirname(&exe)), ignore_output: true, below_normal: false });
        let weak = self.weak();
        let close_emissary = emissary.clone();
        let logs = node_path::join(&[installation.user_folder(), "Logs"]);
        let on_close = game.on_close.clone();
        let closed = instance.clone();
        instance.on_close(move |exit_code, signal| {
            close_emissary.set_running(false);
            let manager = DolphinManager::from_weak(&weak);
            if let Some(manager) = &manager {
                // Closed for a Brawlback match (closeNetplayForBrawlback): not a crash, whatever its exit code.
                let on_purpose = {
                    let mut state = manager.state();
                    let on_purpose = state.netplay_closed_on_purpose.as_ref().is_some_and(|i| i.same(&closed));
                    if on_purpose {
                        state.netplay_closed_on_purpose = None;
                    }
                    on_purpose
                };
                manager.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent {
                    exit_code: if on_purpose { Some(0) } else { super::configure::closed_code(exit_code) },
                    slow_disc: false,
                })));
                {
                    let mut state = manager.state();
                    if state.netplay_dolphin_instance.as_ref().is_some_and(|i| i.same(&closed)) {
                        state.netplay_dolphin_instance = None;
                        // (Still open for a closer's wait until its exit line is logged.)
                        state.netplay_closing = Some(closed.clone());
                        state.netplay_is_emissary = false;
                        state.netplay_other_game = None;
                        state.netplay_plus_family = None;
                        state.netplay_catalog_id = None;
                        state.netplay_start = None;
                    }
                }
                let online = manager.netplay_online_dir();
                tokio::spawn(async move {
                    clear_room_request(&online, None).await;
                });
            }
            LOG.warn(format!("EmissaryRecomp exit code: {}, signal: {}", exit_code_hex(exit_code), signal_text(signal.as_deref())));
            if let Some(manager) = &manager {
                manager.netplay_exit_logged(&closed);
                // (It read the cards through the skins' overlays: they may change again.)
                let manager = manager.clone();
                start_now(async move { manager.keep_card_writes().await });
            }
            // Its core's log, out of the rotation the next Dolphin starts (crash_log).
            let logs = logs.clone();
            start_now(async move {
                match try_keep_emissary_log(&logs, None).await {
                    Ok(Some(kept)) => LOG.info(format!("Kept the EmissaryRecomp run's core log as {kept}")),
                    Ok(None) => {}
                    Err(err) => LOG.error(format!(
                        "Could not keep the EmissaryRecomp run's core log. {}",
                        super::error_text(&ppo_dolphin_install::InstallError::from(err))
                    )),
                }
            });
            let on_close = on_close.clone();
            start_now(async move { run_on_close(on_close.as_ref(), true).await });
            async {}.boxed()
        });
        instance.on_error(|err| LOG.error(error_text(&err)));
        if let Err(err) = instance.start(None).await {
            run_on_close(game.on_close.as_ref(), false).await;
            return Err(err.into());
        }
        emissary.set_running(true);
        let mut state = self.state();
        state.netplay_dolphin_instance = Some(instance);
        state.netplay_is_emissary = true;
        state.netplay_other_game = game.name.clone();
        state.netplay_plus_family = game.plus_family.clone();
        state.netplay_catalog_id = game.catalog_id.clone();
        state.netplay_start = Some(NetplayStart { boots_game: true, at: ppo_common::js::date_now() as i64 });
        Ok(Ok(()))
    }
}
