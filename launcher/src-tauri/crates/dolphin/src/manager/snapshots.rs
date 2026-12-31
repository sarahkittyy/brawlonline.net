//! The game switch snapshots made ahead and on EmissaryRecomp's request. The makers themselves are
//! dolphin_base's `SnapshotMakers`.

use ppo_common::fs_stat::PathStat as _;
use super::emissary_launch::{code_folders, from_emissary};
use super::netplay::now_ms;
use super::{error_text, CardListUse, DolphinManager, ManagerResult, LOG};
use crate::instance::{hold_maker_back, spawn_hidden, start_now};
use crate::leftover_makers::{delete_oversized_logs, end_leftover_makers, list_processes, process_platform, LogRoot, LEFTOVER_LOG_BYTES};
use crate::maker_process::{end_maker, track_maker, SpawnedMaker, MAKER_END_GRACE_MS};
use ppo_dolphin_base::node_spawn::{NodeChild, NodeExit};
use futures::FutureExt;
use ppo_common::js_value::JsValue;
use ppo_common::node_error::code_of;
use ppo_common::node_path;
use ppo_common::online_games::PPLUS_ONLINE_GAME;
use ppo_dolphin_base::abort::{AbortController, AbortSignal};
use ppo_dolphin_base::config::ini_file::IniFile;
use ppo_dolphin_base::error::DolphinError;
use ppo_dolphin_base::netplay_args::{build_netplay_dolphin_args, NetplayArgsInput, NetplayTestMode};
use ppo_dolphin_base::room_handoff::{read_game_status, StatusRead};
use ppo_dolphin_base::snapshot_makers::{
    file_stamp, folder_stamp, listing_stamp, order_snapshot_targets, save_stamp, settings_stamp, snapshot_key_file, SettingsFile, SnapshotEngine,
    SnapshotMakers, SnapshotMakersOptions, SnapshotTarget, SNAPSHOT_MAKER_TIMEOUT_MS,
};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_install::brawl_save::brawl_save_dir;
use ppo_dolphin_install::paths::project_plus_store_folder;
use ppo_dolphin_install::pplus_release::netplay_save_store;
use ppo_dolphin_install::InstallError;
use ppo_dolphin_mods::plus_family::{identify_plus_family_card, PlusFamilyGame};
use ppo_emissary::emissary::Prepared;
use ppo_emissary::launch::{prepare_emissary_launch, seed_playback_user_data, set_toml_value, toml_string, unlink_brawl_save, unlink_shared, EmissaryLaunchInput};
use ppo_settings::types::PlayProjectPlusWith;
use std::sync::Arc;
use std::time::Duration;

/// How often an open EmissaryRecomp's snapshot request is looked for (`setInterval(..., 500)`).
const SNAPSHOT_REQUEST_POLL_MS: u64 = 500;
/// (The game gives up on it after 50 s.)
const SNAPSHOT_REQUEST_TIMEOUT_MS: u64 = 55_000;

/// A manager error as the makers' (they log its message).
fn to_dolphin(err: InstallError) -> DolphinError {
    DolphinError::new(err.message)
}

/// `existsSync(file)`.
fn exists_sync(file: &str) -> bool {
    std::path::Path::new(file).fs_exists()
}

/// `mkdir(dir, { recursive: true })`.
async fn mkdir_p(dir: &str) -> ManagerResult<()> {
    ppo_common::fs_stat::create_dir_all_async(dir).await.map_err(|err| InstallError::io(&err, "mkdir", dir))
}

/// `{ recursive: true, force: true }` of `fs.promises.rm`.
const RM_RF: ppo_common::node_fs::RmOptions = ppo_common::node_fs::RmOptions { recursive: true, force: true, max_retries: 0, retry_delay: 100 };

/// `rename(from, to)`.
async fn rename(from: &str, to: &str) -> ManagerResult<()> {
    ppo_common::node_fs::rename(from, to).await.map_err(InstallError::from)
}

/// The player's Dolphin.ini, GFX.ini and Logger.ini copied into `user`'s Config (a missing one skipped).
async fn copy_settings(from_user: &str, to_user: &str) {
    for name in ["Dolphin.ini", "GFX.ini", "Logger.ini"] {
        let _ = ppo_common::node_fs::copy_file(node_path::join(&[from_user, "Config", name]), node_path::join(&[to_user, "Config", name]), 0).await;
    }
}

/// A maker reads no controller: SDL (in both engines) leaves every joystick alone, the GameCube adapter too. Each
/// maker that opened the adapter started its polling and stopped it again as it quit, a dozen times in a minute (bug
/// report #747: the player's adapter's light flickered whenever the launcher made its snapshots). SDL takes a hint from
/// the environment over one the program sets itself (Dolphin's SDL_JOYSTICK_HIDAPI_GAMECUBE among them).
const MAKER_NO_CONTROLLERS: [(&str, &str); 8] = [
    ("SDL_JOYSTICK_HIDAPI", "0"),
    ("SDL_JOYSTICK_HIDAPI_GAMECUBE", "0"),
    ("SDL_JOYSTICK_RAWINPUT", "0"),
    ("SDL_JOYSTICK_WGI", "0"),
    ("SDL_JOYSTICK_GAMEINPUT", "0"),
    ("SDL_JOYSTICK_DIRECTINPUT", "0"),
    ("SDL_XINPUT_ENABLED", "0"),
    ("SDL_JOYSTICK_MFI", "0"),
];

/// The hidden Dolphin's own settings (`-C Dolphin.<setting>` pairs), over the player's that it copies: unthrottled, no
/// sound, no controllers, no card writes, its own NAND copy at `wii`. Never fullscreen: `-b --render` shows no window,
/// but a player's Start in Fullscreen (`[Display] Fullscreen = True`) still put the render window up fullscreen as each
/// maker's game started (MainWindow's fullscreen request is not render-only's). Bug report #880 (Linux, i3 on X11):
/// ten makers in 30 s each took the keyboard and covered the launcher, so the global chat lost what was typed, the box
/// lost its focus and the launcher drew its lists again after each. The clip render Dolphin already passes it.
fn dolphin_maker_settings(wii: &str) -> Vec<String> {
    let settings = [
        "Core.EmulationSpeed=0",
        "DSP.Backend=No Audio Output",
        "Display.Fullscreen=False",
        "Core.WiiSDCardAllowWrites=False",
        "Core.SIDevice0=0",
        "Core.SIDevice1=0",
        "Core.SIDevice2=0",
        "Core.SIDevice3=0",
        "BluetoothPassthrough.Enabled=False",
        "General.UseDiscordPresence=False",
        &format!("General.NANDRootPath={wii}"),
    ];
    settings.iter().flat_map(|c| ["-C".to_owned(), format!("Dolphin.{c}")]).collect()
}

fn with_no_controllers(env: &mut Vec<(String, String)>) {
    for (name, value) in MAKER_NO_CONTROLLERS {
        match env.iter_mut().find(|(k, _)| k == name) {
            Some(entry) => entry.1 = value.to_owned(),
            None => env.push((name.to_owned(), value.to_owned())),
        }
    }
}

/// How a maker's wait ended.
enum Waited {
    Exited(Result<NodeExit, String>),
    TimedOut,
    Aborted,
}

/// A maker just started (`spawn` then `trackMaker(child)`): its exit waited for from now, and it is killed with the
/// launcher (maker_process.rs) unless it has ended by then.
fn start_maker(child: NodeChild) -> Arc<SpawnedMaker> {
    let maker = SpawnedMaker::start(child);
    track_maker(maker.clone());
    maker
}

/// `endMaker(child, (m) => log.warn(m))`: SIGTERM, then SIGKILL with a warning if it still runs 5 s later.
fn end(maker: &Arc<SpawnedMaker>) {
    end_maker(maker.clone(), |m| LOG.warn(m), MAKER_END_GRACE_MS);
}

/// Waits for a maker's exit, its timeout or the abort. On the last two the caller ends it ([`end`]); its exit is
/// then waited for on its own, `after` getting it (its exit is still logged).
async fn wait_maker(
    maker: &Arc<SpawnedMaker>,
    signal: &AbortSignal,
    after: impl FnOnce(Option<i64>, Option<String>) + Send + 'static,
) -> Waited {
    let waited = tokio::select! {
        exit = maker.wait() => Waited::Exited(exit),
        _ = tokio::time::sleep(Duration::from_millis(SNAPSHOT_MAKER_TIMEOUT_MS)) => Waited::TimedOut,
        _ = signal.cancelled() => Waited::Aborted,
    };
    if !matches!(waited, Waited::Exited(_)) {
        let maker = maker.clone();
        tokio::spawn(async move {
            if let Ok(exit) = maker.wait().await {
                after(exit.code, exit.signal);
            }
        });
    }
    waited
}

impl DolphinManager {
    /// Game switch snapshots made ahead (snapshot_makers, docs/design/game-switch.md §4.4): while no game runs, each
    /// installed game that plays online gets one, made by a hidden Dolphin of its own. Once the launcher is up.
    pub fn start_snapshot_makers(&self) {
        let mut state = self.state();
        if state.snapshot_makers.is_some() {
            return;
        }
        let weak = self.weak();
        let of = move || weak.clone();
        let (w1, w2, w3, w4, w5, w6, w7, w8) = (of(), of(), of(), of(), of(), of(), of(), of());
        fn dir(manager: &DolphinManager) -> String {
            node_path::join(&[&manager.netplay_user_folder(), "Online", "game-switch"])
        }
        let gone = || DolphinError::new("The Dolphin manager is gone");
        let makers = Arc::new(SnapshotMakers::new(SnapshotMakersOptions {
            busy: Box::new(move || {
                let Some(manager) = DolphinManager::from_weak(&w1) else { return false };
                let (netplay, playbacks, queue) = {
                    let state = manager.state();
                    (state.netplay_dolphin_instance.is_some(), state.playback_count(), state.render_queue.clone())
                };
                netplay || playbacks > 0 || manager.brawlback_match() || queue.is_some_and(|q| q.busy())
            }),
            targets: Box::new(move || {
                let manager = DolphinManager::from_weak(&w2);
                async move {
                    let manager = manager.ok_or_else(gone)?;
                    manager.snapshot_targets().await.map_err(to_dolphin)
                }
                .boxed()
            }),
            inputs: Box::new(move |target| {
                let manager = DolphinManager::from_weak(&w3);
                async move {
                    let manager = manager.ok_or_else(gone)?;
                    manager.snapshot_inputs(&target).await.map_err(to_dolphin)
                }
                .boxed()
            }),
            snapshot_path: Box::new(move |target| {
                let base = DolphinManager::from_weak(&w4).map(|m| dir(&m)).unwrap_or_default();
                node_path::join(&[&base, target.engine.as_str(), &format!("{}.sav", snapshot_key_file(&target.key))])
            }),
            make: Box::new(move |target, signal| {
                let manager = DolphinManager::from_weak(&w5);
                async move {
                    let manager = manager.ok_or_else(gone)?;
                    let made = if target.engine == SnapshotEngine::Emissary {
                        manager.make_emissary_snapshot(&target, &signal, false).await
                    } else {
                        manager.make_dolphin_snapshot(&target, &signal).await
                    };
                    made.map_err(to_dolphin)
                }
                .boxed()
            }),
            record_file: Box::new(move || {
                let base = DolphinManager::from_weak(&w6).map(|m| dir(&m)).unwrap_or_default();
                node_path::join(&[&base, "made.json"])
            }),
            parts_file: Some(Box::new(move || {
                let base = DolphinManager::from_weak(&w8).map(|m| dir(&m)).unwrap_or_default();
                node_path::join(&[&base, "made-from.json"])
            })),
            // (snapshot_inputs' parts.)
            input_names: &["engine program", "Dolphin.ini", "GFX.ini", "Brawl save"],
            // In the log a bug report sends (warnings): when makers ran and how they ended.
            log: Box::new(|message| LOG.warn(message)),
            interval_ms: None,
            // Each look only stats files until one changes (board card, 2026-12-15: setting up every game's card every
            // 30 s was the idle launcher's largest cost).
            fingerprint: Some(Box::new(move || {
                let manager = DolphinManager::from_weak(&w7);
                async move { manager?.snapshot_fingerprint().await }.boxed()
            })),
            idle_ms: None,
            now: None,
        }));
        state.snapshot_makers = Some(makers.clone());
        // A maker plays a game's card: after the start's move to one card per game, and after what an earlier launcher's
        // makers left behind is cleared (a maker still running, an oversized log).
        let migration = state.card_migration.clone();
        drop(state);
        let clearing = self.weak();
        tokio::spawn(async move {
            if let Some(migration) = migration {
                migration.await;
            }
            if let Some(manager) = DolphinManager::from_weak(&clearing) {
                if let Err(err) = manager.clear_leftover_makers().await {
                    LOG.warn(format!("Leftover snapshot makers: {err}"));
                }
            }
            makers.start();
        });
        let requests = self.weak();
        tokio::spawn(async move {
            let period = Duration::from_millis(SNAPSHOT_REQUEST_POLL_MS);
            let mut timer = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            loop {
                timer.tick().await;
                let Some(manager) = DolphinManager::from_weak(&requests) else { return };
                start_now(async move {
                    if let Err(err) = manager.snapshot_request().await {
                        LOG.error(error_text(&err));
                    }
                });
            }
        });
    }

    /// Once at the start (leftover_makers.rs): kills the snapshot makers an earlier launcher left running (one that
    /// quit while its maker ran), then deletes the logs far past their size in the makers' and EmissaryRecomp's Logs
    /// folders (board card, 2026-12-15: a Linux maker left running wrote a 56 GiB console.log). The error: a failed
    /// start of macOS' `ps` that execFile throws, as `${err}` writes it.
    #[doc(hidden)]
    pub async fn clear_leftover_makers(&self) -> Result<(), String> {
        let emissary = self.emissary();
        let dolphin_maker = node_path::join(&[&self.netplay_folder(), "snapshot-maker"]);
        let mut folders = vec![dolphin_maker.clone()];
        if let Some(emissary) = &emissary {
            folders.push(emissary.maker_root());
        }
        let say = |message: &str| LOG.warn(message);
        end_leftover_makers(&folders, &say, list_processes(process_platform())).await?;
        let mut roots = vec![LogRoot { folder: node_path::join(&[&dolphin_maker, "User", "Logs"]), own: false }];
        if let Some(emissary) = &emissary {
            roots.push(LogRoot { folder: node_path::join(&[&emissary.maker_user_data(), "Logs"]), own: false });
            roots.push(LogRoot { folder: node_path::join(&[&emissary.user_data(), "Logs"]), own: true });
            for user_data in emissary.every_playback_user_data() {
                roots.push(LogRoot { folder: node_path::join(&[&user_data, "Logs"]), own: true });
            }
        }
        let freed = delete_oversized_logs(&roots, &say, LEFTOVER_LOG_BYTES, ppo_common::js::date_now()).await;
        if freed > 0 {
            say(&format!("Oversized logs deleted: {} GB freed", ppo_common::js::to_fixed(freed as f64 / 1024f64.powi(3), 1)));
        }
        Ok(())
    }

    /// An open EmissaryRecomp asks for the snapshot of the game mm paired the player in (game-status `makeSnapshot`,
    /// core Rooms::AskLauncherSnapshot, docs/design/game-switch.md §4.7): it had none, and holds its card while the
    /// hidden maker makes one, then switches to it in place.
    #[doc(hidden)]
    pub async fn snapshot_request(&self) -> ManagerResult<()> {
        {
            let state = self.state();
            if state.snapshot_request_running || state.netplay_dolphin_instance.is_none() || !state.netplay_is_emissary {
                return Ok(());
            }
        }
        let StatusRead::Fresh { status } = read_game_status(&self.netplay_online_dir(), now_ms()).await else {
            return Ok(());
        };
        let Some(r) = status.0.get("makeSnapshot").and_then(|v| v.as_object()) else {
            return Ok(());
        };
        let text = |key: &str| r.get(key).and_then(|v| v.as_str()).map(str::to_owned);
        let (Some(game), Some(at)) = (text("game"), text("at")) else {
            return Ok(());
        };
        if self.state().snapshot_request_at.as_deref() == Some(at.as_str()) {
            return Ok(());
        }
        let (Some(card), Some(boot)) = (text("card"), text("boot")) else {
            return Ok(());
        };
        {
            let mut state = self.state();
            state.snapshot_request_at = Some(at);
            state.snapshot_request_running = true;
        }
        let abort = AbortController::default();
        let timer = {
            let abort = abort.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(SNAPSHOT_REQUEST_TIMEOUT_MS)).await;
                abort.abort();
            })
        };
        let result: ManagerResult<()> = async {
            let target = SnapshotTarget {
                engine: SnapshotEngine::Emissary,
                key: game.clone(),
                name: text("name").unwrap_or_else(|| game.clone()),
                card,
                boot,
                folder: self.card_folder(&game).await,
            };
            LOG.info(format!("EmissaryRecomp asks for a game switch snapshot of {}", target.name));
            let started = ppo_common::js::date_now();
            let made = self.make_emissary_snapshot(&target, &abort.signal(), true).await?;
            LOG.info(if made {
                format!("The game switch snapshot of {} was made in {} ms", target.name, ppo_common::js::number_to_string(ppo_common::js::date_now() - started))
            } else {
                format!("No game switch snapshot of {} could be made", target.name)
            });
            Ok(())
        }
        .await;
        timer.abort();
        self.state().snapshot_request_running = false;
        result
    }

    /// The folder on its card of the mod of Project+ whose build key is `key` (none: Project+'s).
    async fn card_folder(&self, key: &str) -> Option<String> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let builds = self.state().mod_builds.clone().map(|f| f()).unwrap_or_default();
        for build in builds {
            if build.missing == Some(true) || build.sd_path.as_deref().is_none_or(str::is_empty) {
                continue;
            }
            let game = PlusFamilyGame { sd_path: build.sd_path.clone(), launcher_path: build.launcher_path.clone() };
            if let Some(card) = identify_plus_family_card(&game, &installation.netplay_launcher_dol()).await {
                if card.key == key {
                    return Some(card.build.folder);
                }
            }
        }
        None
    }

    /// Project+ and each installed mod that plays online, set up as Play would (their cards with the plugin).
    #[doc(hidden)]
    pub async fn snapshot_targets(&self) -> ManagerResult<Vec<SnapshotTarget>> {
        // Cleared once every game is set up (or rightly has none): a look that fails part way stays a whole look.
        self.state().snapshot_setup_trouble = true;
        let mut trouble = false;
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let mut ids = vec![PPLUS_ONLINE_GAME.to_owned()];
        let builds = self.state().mod_builds.clone().map(|f| f()).unwrap_or_default();
        for build in builds {
            if build.missing == Some(true) || build.sd_path.as_deref().is_none_or(str::is_empty) {
                continue;
            }
            let game = PlusFamilyGame { sd_path: build.sd_path.clone(), launcher_path: build.launcher_path.clone() };
            if let Some(card) = identify_plus_family_card(&game, &installation.netplay_launcher_dol()).await {
                if !ids.contains(&card.build.id) {
                    ids.push(card.build.id);
                }
            }
        }
        // EmissaryRecomp's too once Play plays with it and its release makes them unseen.
        let emissary = self.emissary();
        let mut recomp = false;
        if let Some(emissary) = emissary {
            if self.0.settings.get().settings.play_project_plus_with == PlayProjectPlusWith::Emissary {
                let prepared = emissary.prepare_for_snapshot_maker().await;
                recomp = matches!(prepared, Ok(Prepared::Exe { .. }));
                // (Some of its reasons pass by themselves: a link refused while a file is in use, an engine not
                // downloaded yet.)
                trouble |= !recomp;
            }
        }
        // A hidden Dolphin boots the game from the Settings disc (its Dolphin.ini's DefaultISO): with none there, it
        // waits for a disc until the maker's time is up and keeps nothing (bug report #769: a player with no disc image
        // set ran two 2-minute makers of Project+). Not trouble: the disc is in the fingerprint, so setting one looks
        // again. EmissaryRecomp's checks its own game files against the disc (prepare_for_snapshot_maker).
        let dolphin = matches!(self.get_iso_path().await, Ok(Some(iso)) if !iso.is_empty());
        if !dolphin && !recomp {
            self.state().snapshot_setup_trouble = trouble;
            return Ok(Vec::new());
        }
        let mut targets = Vec::new();
        for id in ids {
            // A launch waits for this look to end: not for every other game's card too.
            let makers = self.state().snapshot_makers.clone();
            let stopped = makers.is_some_and(|m| m.look_stopped());
            if stopped || self.state().netplay_dolphin_instance.is_some() {
                // (A partial list: never one to settle on.)
                trouble = true;
                break;
            }
            match self.online_game_setup(&id, false).await {
                Ok(Some(game)) => {
                    let target = |engine| SnapshotTarget {
                        engine,
                        key: game.key.clone(),
                        name: game.name.clone(),
                        card: game.card.clone(),
                        boot: game.boot.clone(),
                        folder: game.folder.clone(),
                    };
                    if dolphin {
                        targets.push(target(SnapshotEngine::Dolphin));
                    }
                    if recomp {
                        targets.push(target(SnapshotEngine::Emissary));
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    trouble = true;
                    LOG.info(format!("No game switch snapshot of {id}: {}", err.message))
                }
            }
        }
        let searched = self.last_search_keys().await;
        self.state().snapshot_setup_trouble = trouble;
        Ok(order_snapshot_targets(targets, &searched, if recomp { SnapshotEngine::Emissary } else { SnapshotEngine::Dolphin }))
    }

    /// A cheap stamp of everything snapshot_targets and snapshot_inputs are made from (SnapshotMakersOptions::fingerprint):
    /// the launcher's settings, the installed games and their cards' and boot files' sizes and times, Project+'s card and
    /// boot file, the plugin, the engines, Dolphin.ini and GFX.ini as a snapshot holds them, and the Brawl save's files.
    /// None after a look that could not set up a game: that look is made whole again.
    #[doc(hidden)]
    pub async fn snapshot_fingerprint(&self) -> Option<String> {
        if self.state().snapshot_setup_trouble {
            return None;
        }
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let mut parts: Vec<String> = Vec::new();
        parts.push(self.0.app.version.clone());
        let settings = self.0.settings.get().settings;
        parts.push(serde_json::to_string(&settings).unwrap_or_default());
        parts.push(file_stamp(&settings.iso_path.clone().unwrap_or_default()).await);
        parts.push(installation.user_folder().to_owned());
        match installation.find_dolphin_executable().await {
            Ok(exe) => {
                let stamp = file_stamp(&exe).await;
                parts.push(format!("{exe} {stamp}"));
            }
            Err(err) => parts.push(err.message),
        }
        for file in [installation.sd_card_image(), installation.netplay_launcher_dol()] {
            parts.push(file_stamp(&file).await);
        }
        if self.hooks().load_plugin.is_some() {
            parts.push("plugin hook".to_owned());
        } else {
            let resources = self.0.app.paths.resources.to_string_lossy().into_owned();
            let location = self.with_path_env(|env| ppo_dolphin_install::paths::default_plugin_location(env, &resources));
            parts.push(format!("{} {}", location.binary, file_stamp(&location.binary).await));
            if let Some(manifest) = &location.manifest {
                parts.push(file_stamp(manifest).await);
            }
        }
        parts.push(format!("{} {}", self.games_folder(), self.games_shared().await));
        let builds = self.state().mod_builds.clone().map(|f| f()).unwrap_or_default();
        for build in &builds {
            parts.push(format!("{build:?}"));
            parts.push(file_stamp(build.sd_path.as_deref().unwrap_or("")).await);
            parts.push(file_stamp(build.launcher_path.as_deref().unwrap_or("")).await);
        }
        if let Some(emissary) = self.emissary() {
            let exe = emissary.engine().await.unwrap_or_default();
            parts.push(format!("emissary {exe} {}", file_stamp(&exe).await));
            for name in ["current.json", "game.json"] {
                parts.push(file_stamp(&node_path::join(&[emissary.root(), name])).await);
            }
        }
        let config = node_path::join(&[installation.user_folder(), "Config"]);
        parts.push(settings_stamp(SettingsFile::DolphinIni, &node_path::join(&[&config, "Dolphin.ini"])).await);
        parts.push(settings_stamp(SettingsFile::GfxIni, &node_path::join(&[&config, "GFX.ini"])).await);
        let save = brawl_save_dir(&installation.nand_root().await);
        parts.push(format!("{save} {}", listing_stamp(&save).await));
        parts.push(self.build_cards_stamp().await);
        Some(parts.join("\n"))
    }

    /// The build keys of the last search of several games (search-games.json): the games likeliest to be switched to.
    #[doc(hidden)]
    pub async fn last_search_keys(&self) -> Vec<String> {
        let file = node_path::join(&[&self.netplay_online_dir(), "search-games.json"]);
        let Ok(bytes) = tokio::fs::read(&file).await else { return Vec::new() };
        let Ok(v) = ppo_common::js_json::parse(&String::from_utf8_lossy(&bytes)) else { return Vec::new() };
        if v.is_nullish() {
            return Vec::new();
        }
        let games = match &v {
            JsValue::Object(o) => o.get("games").cloned().unwrap_or(JsValue::Undefined),
            _ => JsValue::Undefined,
        };
        let JsValue::Array(games) = games else {
            // (`?? []`, or a value without `map`, which the catch answers with none too)
            return Vec::new();
        };
        let mut keys = Vec::new();
        for g in &games {
            if g.is_nullish() {
                return Vec::new();
            }
            if let Some(JsValue::String(key)) = g.get("key") {
                keys.push(key.clone());
            }
        }
        keys
    }

    /// What else goes into a snapshot: the engine, its settings and the Brawl save, the save as the engine reckons it
    /// (saveStamp; an EmissaryRecomp from before it, by the save's newest time).
    #[doc(hidden)]
    pub async fn snapshot_inputs(&self, target: &SnapshotTarget) -> ManagerResult<Vec<String>> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let config = node_path::join(&[installation.user_folder(), "Config"]);
        let emissary_exe = if target.engine == SnapshotEngine::Emissary {
            match self.emissary() {
                Some(emissary) => emissary.engine().await,
                None => None,
            }
        } else {
            None
        };
        let save = brawl_save_dir(&installation.nand_root().await);
        let by_content = target.engine == SnapshotEngine::Dolphin
            || match self.emissary() {
                Some(emissary) => emissary.saves_by_content().await,
                None => false,
            };
        let engine = if target.engine == SnapshotEngine::Emissary {
            file_stamp(emissary_exe.as_deref().unwrap_or("")).await
        } else {
            file_stamp(&installation.find_dolphin_executable().await?).await
        };
        let mut inputs = vec![
            engine,
            // Only the settings a snapshot holds (snapshotSettings): not the launcher's [Online] ones, the chat window's
            // place or how the game draws.
            settings_stamp(SettingsFile::DolphinIni, &node_path::join(&[&config, "Dolphin.ini"])).await,
            settings_stamp(SettingsFile::GfxIni, &node_path::join(&[&config, "GFX.ini"])).await,
            if by_content { save_stamp(&save).await } else { folder_stamp(&save).await },
        ];
        // (EmissaryRecomp reads the card as it is. Without skins the snapshots stay the ones made before.)
        let skins = self.build_cards_stamp().await;
        if target.engine == SnapshotEngine::Dolphin && !skins.is_empty() {
            inputs.push(skins);
        }
        Ok(inputs)
    }

    /// A hidden Dolphin (`-b --render`, Null video, unthrottled, no sound, no controllers) with a User folder of its own:
    /// the player's settings and a copy of the NAND (the Brawl save), signed out (no Online/user.json: it never signs in
    /// as the player). It boots `target`, keeps the snapshot at its menus and quits (core GameSwitchKept's maker,
    /// BRAWL_ONLINE_SNAPSHOT_MAKER: the fingerprint names the player's save); the snapshot moves into the player's folder.
    pub(crate) async fn make_dolphin_snapshot(&self, target: &SnapshotTarget, signal: &AbortSignal) -> ManagerResult<bool> {
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let exe = installation.find_dolphin_executable().await?;
        let nand = installation.nand_root().await;
        let user = node_path::join(&[&self.netplay_folder(), "snapshot-maker", "User"]);
        ppo_common::node_fs::rm(&user, RM_RF).await.map_err(InstallError::from)?;
        mkdir_p(&node_path::join(&[&user, "Config"])).await?;
        copy_settings(installation.user_folder(), &user).await;
        // No port on the GameCube adapter in its own settings either: Dolphin reads the adapter when the settings file
        // asks for it, whatever the command line says (GCAdapter RefreshConfig), and MAKER_NO_CONTROLLERS is SDL's.
        let dolphin_ini = node_path::join(&[&user, "Config", "Dolphin.ini"]);
        let mut ini = IniFile::init(&dolphin_ini).await;
        let core = ini.get_or_create_section("Core");
        for port in 0..4 {
            core.set(&format!("SIDevice{port}"), "0");
        }
        let _ = ini.save().await;
        let settings = node_path::join(&[installation.user_folder(), "GameSettings"]);
        if exists_sync(&settings) {
            ppo_common::node_fs::cp_recursive(&settings, node_path::join(&[&user, "GameSettings"])).await.map_err(InstallError::from)?;
        }
        // The NAND without its big files (card images): the save and the system files Brawl reads.
        crate::nand_copy::copy_nand(&nand, &node_path::join(&[&user, "Wii"])).await.map_err(InstallError::from)?;
        let mut args = build_netplay_dolphin_args(&NetplayArgsInput {
            user_args: vec!["-u".into(), user.clone()],
            sd_card_image: Some(target.card.clone()),
            boot_file: Some(target.boot.clone()),
            test_mode: NetplayTestMode { active: false, harness_port: None, dolphin_extra_args: Vec::new() },
        })
        .map_err(super::closing::from_dolphin)?;
        // The card as Play reads it: a snapshot holds the card's file tables, which the skins' files are in.
        args.extend(self.build_cards_args(CardListUse::Snapshot, None).await);
        args.extend(["-b", "--render", "-v", "Null"].map(String::from));
        args.extend(dolphin_maker_settings(&node_path::join(&[&user, "Wii"])));
        let mut env = vec![("BRAWL_ONLINE_SNAPSHOT_MAKER".to_owned(), brawl_save_dir(&nand))];
        with_no_controllers(&mut env);
        let name = target.name.clone();
        let exited = match spawn_hidden(&exe, &args, &node_path::dirname(&exe), &env) {
            Err(err) => {
                LOG.warn(format!("The game switch snapshot maker of {name} did not start: spawn {exe} {}", code_of(&err)));
                false
            }
            Ok(child) => {
                hold_maker_back(&child);
                let maker = start_maker(child);
                let (name_after, signal_after) = (name.clone(), signal.clone());
                let waited = wait_maker(&maker, signal, move |code, sig| {
                    if code != Some(0) && !signal_after.aborted() {
                        let why = code.map(|c| c.to_string()).or(sig).unwrap_or_else(|| "null".into());
                        LOG.warn(format!("The game switch snapshot maker of {name_after} quit with {why}"));
                    }
                })
                .await;
                match waited {
                    Waited::Exited(Ok(NodeExit { code, signal: sig })) => {
                        if code != Some(0) && !signal.aborted() {
                            let why = code.map(|c| c.to_string()).or(sig).unwrap_or_else(|| "null".into());
                            LOG.warn(format!("The game switch snapshot maker of {name} quit with {why}"));
                        }
                        code == Some(0)
                    }
                    Waited::Exited(Err(err)) => {
                        LOG.warn(format!("The game switch snapshot maker of {name} did not start: {err}"));
                        false
                    }
                    Waited::TimedOut => {
                        LOG.warn(format!("The game switch snapshot maker of {name} took too long: ended"));
                        end(&maker);
                        false
                    }
                    Waited::Aborted => {
                        end(&maker);
                        false
                    }
                }
            }
        };
        if !exited || signal.aborted() {
            return Ok(false);
        }
        let key_file = snapshot_key_file(&target.key);
        let made = node_path::join(&[&user, "Online", "game-switch", "dolphin", &key_file]);
        let dest = node_path::join(&[installation.user_folder(), "Online", "game-switch", "dolphin", &key_file]);
        if !exists_sync(&format!("{made}.sav")) || !exists_sync(&format!("{made}.json")) {
            LOG.warn(format!("The game switch snapshot maker of {name} quit without keeping {key_file}"));
            return Ok(false);
        }
        mkdir_p(&node_path::dirname(&dest)).await?;
        // The notes last: a switch reads them first, then the snapshot they name.
        rename(&format!("{made}.sav"), &format!("{dest}.sav")).await?;
        rename(&format!("{made}.json"), &format!("{dest}.json")).await?;
        Ok(true)
    }

    /// A hidden EmissaryRecomp (docs/design/game-switch.md §4.7): the installed release linked into a folder of its own
    /// (EmissaryRecomp.prepareForSnapshotMaker), its window never shown (AURORA_HIDDEN_WINDOW), muted, windowed, with
    /// a copy of the player's Brawl save and a core User folder of its own (the player's Dolphin settings, no
    /// Online/user.json: signed out). It boots `target`, keeps the snapshot at its menus and quits (core GameSwitchKept's
    /// maker, BRAWL_ONLINE_SNAPSHOT_MAKER: the fingerprint names the player's save); the snapshot moves into the player's
    /// folder. Ahead (SnapshotMakers) or while the player's EmissaryRecomp holds its card for it (_snapshotRequest).
    /// Ahead it runs below normal priority on two processors (hold_maker_back), so it never slows the PC down; with the
    /// player `waiting` on it, at normal priority on all of them (it then raises itself above normal, as the game does),
    /// so that whatever else keeps the PC busy does not starve it. On staging (board card, 2026-12-09) a Cobalt switch waited 22 s for a 3.5 s maker run, 18 s of it
    /// before the maker's first line, on a PC busy with other work.
    pub(crate) async fn make_emissary_snapshot(&self, target: &SnapshotTarget, signal: &AbortSignal, waiting: bool) -> ManagerResult<bool> {
        let Some(emissary) = self.emissary() else {
            return Ok(false);
        };
        let (exe, version) = match emissary.prepare_for_snapshot_maker().await.map_err(from_emissary)? {
            Prepared::Why { why } => {
                LOG.info(format!("No EmissaryRecomp game switch snapshot of {}: {why}", target.name));
                return Ok(false);
            }
            Prepared::Exe { exe, version } => (exe, version),
        };
        let installation = self.get_installation(DolphinLaunchType::Netplay);
        let nand = installation.nand_root().await;
        let core = node_path::join(&[&self.netplay_folder(), "snapshot-maker", "EmissaryCore"]);
        ppo_common::node_fs::rm(&core, RM_RF).await.map_err(InstallError::from)?;
        mkdir_p(&node_path::join(&[&core, "Config"])).await?;
        copy_settings(installation.user_folder(), &core).await;
        let user_data = emissary.maker_user_data();
        // The player's settings and shader caches, no texture packs (a boot unseen loads none).
        seed_playback_user_data(&emissary.user_data(), &user_data).await.map_err(from_emissary)?;
        unlink_shared(&user_data).await.map_err(from_emissary)?;
        let input = EmissaryLaunchInput {
            user_data: user_data.clone(),
            game_folder: emissary.game_root().await,
            sd_card_image: target.card.clone(),
            netplay_save: netplay_save_store(&project_plus_store_folder(&self.netplay_folder())),
            netplay_nand: nand.clone(),
            online_user_folder: core.clone(),
            folder: target.folder.clone(),
            boot_file: Some(target.boot.clone()).filter(|b| !b.is_empty()),
            codeset: None,
            card_writes: false,
            present_at_copy: false,
            card_in_place: emissary.card_in_place(&exe).await,
        };
        let log = |message: &str| LOG.info(format!("(snapshot maker) {message}"));
        let mut env = prepare_emissary_launch(&input, &code_folders(), Some(&log)).await.map_err(from_emissary)?;
        // The player's skins, as the game that switches to this snapshot has them.
        self.share_skins(&mut env, CardListUse::Snapshot, &target.card, None).await;
        // A copy of the player's save, never theirs (prepareEmissaryLaunch links it): the maker writes nothing of theirs.
        env.retain(|(name, _)| name != "BRAWL_SAVE_DIR");
        let maker_nand = node_path::join(&[&user_data, "NAND"]);
        unlink_brawl_save(&maker_nand).await.map_err(from_emissary)?;
        if exists_sync(&brawl_save_dir(&nand)) {
            ppo_common::remove_tree::remove_tree_node(brawl_save_dir(&maker_nand)).await.map_err(InstallError::from)?;
            ppo_common::node_fs::cp_recursive(brawl_save_dir(&nand), brawl_save_dir(&maker_nand)).await.map_err(InstallError::from)?;
        }
        let config_file = node_path::join(&[&user_data, "Config.toml"]);
        let mut config = tokio::fs::read(&config_file).await.map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        config = set_toml_value(&config, "video", "display_mode", &toml_string("windowed"));
        config = set_toml_value(&config, "video", "texture_replacements", "false");
        config = set_toml_value(&config, "audio", "muted", "true");
        config = set_toml_value(&config, "audio", "volume", "0.0");
        config = set_toml_value(&config, "controller", "wii_remotes", "false");
        tokio::fs::write(&config_file, config).await.map_err(|err| InstallError::io(&err, "open", &config_file))?;

        LOG.info(format!("Making EmissaryRecomp's game switch snapshot of {} ({version}, hidden)", target.name));
        emissary.set_maker_running(true);
        let exited = async {
            for (name, value) in [("AURORA_HIDDEN_WINDOW", "1".to_owned()), ("BRAWL_ONLINE_SNAPSHOT_MAKER", brawl_save_dir(&nand))] {
                match env.iter_mut().find(|(k, _)| k == name) {
                    Some(entry) => entry.1 = value,
                    None => env.push((name.to_owned(), value)),
                }
            }
            with_no_controllers(&mut env);
            let Ok(child) = spawn_hidden(&exe, &[], &node_path::dirname(&exe), &env) else {
                return false;
            };
            if !waiting {
                hold_maker_back(&child);
            }
            let maker = start_maker(child);
            if signal.aborted() {
                end(&maker);
                return false;
            }
            let name = target.name.clone();
            match wait_maker(&maker, signal, |_, _| {}).await {
                Waited::Exited(Ok(_)) => true,
                Waited::Exited(Err(_)) => false,
                Waited::TimedOut => {
                    LOG.warn(format!("EmissaryRecomp's game switch snapshot maker of {name} took too long: ended"));
                    end(&maker);
                    false
                }
                Waited::Aborted => {
                    end(&maker);
                    false
                }
            }
        }
        .await;
        emissary.set_maker_running(false);
        if !exited || signal.aborted() {
            return Ok(false);
        }
        let key_file = snapshot_key_file(&target.key);
        let made = node_path::join(&[&core, "Online", "game-switch", "emissary", &key_file]);
        let dest = node_path::join(&[installation.user_folder(), "Online", "game-switch", "emissary", &key_file]);
        if !exists_sync(&format!("{made}.sav")) || !exists_sync(&format!("{made}.json")) {
            return Ok(false);
        }
        mkdir_p(&node_path::dirname(&dest)).await?;
        // The notes last: a switch reads them first, then the snapshot they name.
        rename(&format!("{made}.sav"), &format!("{dest}.sav")).await?;
        rename(&format!("{made}.json"), &format!("{dest}.json")).await?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bug report #880: a player's Start in Fullscreen put each hidden maker's window up over the launcher.
    #[test]
    fn the_hidden_dolphin_is_never_fullscreen() {
        let args = dolphin_maker_settings("/u/Wii");
        assert!(args.chunks(2).all(|pair| pair[0] == "-C"), "{args:?}");
        let settings: Vec<&str> = args.chunks(2).map(|pair| pair[1].as_str()).collect();
        assert!(settings.contains(&"Dolphin.Display.Fullscreen=False"), "{settings:?}");
        assert!(settings.contains(&"Dolphin.General.NANDRootPath=/u/Wii"), "{settings:?}");
        assert!(settings.contains(&"Dolphin.Core.EmulationSpeed=0"), "{settings:?}");
    }
}
