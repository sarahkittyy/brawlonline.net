//! main/install_modules.ts: every module of the old main process, made and set up in the
//! original's order, with the managers handed from one to the next (work package 22b). Used when
//! this process answers the page itself (`PPO_BACKEND=rust`); otherwise the old main process
//! installs them as it starts.
//!
//! The adapters between crates are in adapters.rs; what the setups ask of Electron is the host
//! services (host/services.rs). What each module hung on Electron's quit events is added to the
//! quit by [`add_quit_steps`]; what main.ts does with the managers after the app is ready is in
//! life.rs.

use crate::adapters::{self, AccountsForMainOf, ModsAccountsOf, SettingsForMainOf, SpectateSettingsOf, UpdaterSettingsOf};
use crate::host::dolphin_host::AppDolphinHost;
use crate::host::services::HostServices;
use crate::host::Host;
use crate::shutdown::Phase;
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_core::Scope;
use ppo_dolphin::manager::DolphinManager;
use ppo_ipc::{EventSink, Events, IpcResult, Registry};
use ppo_settings::SettingsManager;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

/// `import log from "electron-log"`: no scope.
const LOG: Scope = Scope::new("");

/// What `installModules` returns, and what main.ts and the quit use of the modules afterwards.
pub struct Modules {
    pub settings: SettingsManager,
    pub dolphin: DolphinManager,
    pub updater: ppo_main::app_updater::AppUpdater,
    pub engine: ppo_main::update_engine::AutoUpdater,
    pub discord: ppo_social::discord::discord_rpc::DiscordRpc,
    pub brawlback: ppo_brawlback::setup::BrawlbackHandle,
    pub replays: ppo_replays::setup::Replays,
    pub game_assets: ppo_game_assets::setup::GameAssets,
}

/// The page's events (`ipc_x.main!.trigger(payload)`): to every window of the launcher's, once
/// the app has them. An event sent before there is a window reaches nobody, as in Electron.
#[derive(Default)]
pub struct AppEvents(OnceLock<Weak<Host>>);

impl AppEvents {
    pub fn set_host(&self, host: &Arc<Host>) {
        let _ = self.0.set(Arc::downgrade(host));
    }
}

impl EventSink for AppEvents {
    fn emit(&self, channel: &str, payload: Value) {
        if let Some(host) = self.0.get().and_then(Weak::upgrade) {
            host.deliver(channel, &[payload]);
        }
    }
}

/// The hand-over windows ppo-brawlback opens, made from the app once it exists (the setups run
/// before it, as `installModules` runs before `app.whenReady()`).
struct LateHandOverWindows(Arc<HostServices>);

impl ppo_brawlback::transition_window::HandOverWindows for LateHandOverWindows {
    fn work_area_near(&self, point: Option<(f64, f64)>) -> Result<ppo_brawlback::transition_window::WorkArea, String> {
        self.windows()?.work_area_near(point)
    }

    fn open(&self, place: ppo_brawlback::transition_window::WindowPlace) -> Result<Arc<dyn ppo_brawlback::transition_window::HandOverWindow>, String> {
        self.windows()?.open(place)
    }
}

impl LateHandOverWindows {
    fn windows(&self) -> Result<Arc<dyn ppo_brawlback::transition_window::HandOverWindows>, String> {
        // Electron's text for a window asked for before the app is ready.
        self.0.hand_over_windows().ok_or_else(|| "Cannot create BrowserWindow before app is ready".to_owned())
    }
}

/// `crypto.randomBytes(n)`.
fn random_bytes(n: usize) -> Vec<u8> {
    let mut bytes = vec![0; n];
    getrandom::fill(&mut bytes).expect("the system's random bytes");
    bytes
}

/// electron-log's levels, unscoped, as app_updater.ts's logger and main.ts write them.
fn updater_log() -> ppo_main::app_updater::UpdaterLog {
    ppo_main::app_updater::UpdaterLog {
        debug: Arc::new(|m| LOG.debug(m)),
        info: Arc::new(|m| LOG.info(m)),
        warn: Arc::new(|m| LOG.warn(m)),
        error: Arc::new(|m| LOG.error(m)),
    }
}

/// A promise nobody awaited that rejected: electron-log's line for it.
fn unhandled_rejection(error: &str) {
    LOG.error(format!("Unhandled rejection {error}"));
}

/// What a second start of the launcher (main.rs, `!lock_obtained`) never gets to, because the
/// original's process ends first.
///
/// The original's second start runs `installModules`, and its modules' asynchronous work goes on
/// only from `ready` (Node's loop turns once Chromium is ready) until the loop's first idle moment,
/// when the `app.quit()` asked before `ready` ends the process; file calls still on libuv's thread
/// pool then never answer. Measured (ten second starts of the Electron launcher, packaged-like,
/// against a first launcher on a profile with a disc set, the bundled Dolphin and Project+
/// installed; PORT_NOTES.md, "Closing (22d)", section 7): every run got as far as the game asset
/// cache's line and the games' card migration up to the EmissaryRecomp store (9 of 10), none
/// further on the three paths below. This process's runtime runs the same work before `ready` and
/// its blocking file calls answer within milliseconds, so those paths are stopped where the
/// original's stop, at their first wait for the event loop:
/// - the ISO check (`checkIso`, its `stat` and the cache's `readFile`): its line came in 2 of 10;
/// - the mods' DolphinTool (`toolPath`, the bundled Dolphin's check first): never "Bundled Dolphin
///   ...: unchanged", never a game's disc read for Other Games, its hash or its "is in Other
///   Games" (the original's first launcher does those);
/// - electron-settings' asynchronous `set` (a load, then write-file-atomic): the Settings file is
///   never written, so a line such as "... starts with the codes" comes again at the next start,
///   as it does in every one of the original's (a synchronous `setSync` still writes, as there);
/// - the games catalog's fetch (undici's socket answers through Node's loop, which Chromium's idle
///   check does not wait for): never "the list of games could not be read", not even from a closed
///   local port, which refuses at once since ppo-http's fast refused connect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Start {
    First,
    Second,
}

/// A wait the original's second start never sees the end of (above).
fn never<T: Send + 'static>() -> BoxFuture<'static, T> {
    futures::future::pending().boxed()
}

/// The Settings file as the second start sees it: read and `setSync` as always, `set` never done.
struct SecondStartSettings(ppo_settings::electron_settings::ElectronSettings);

impl ppo_settings::electron_settings::SettingsStore for SecondStartSettings {
    fn get_sync(&self) -> Result<ppo_common::js_value::JsValue, ppo_settings::SettingsError> {
        self.0.get_sync()
    }

    fn set_sync(&self, key_path: &str, value: &ppo_common::js_value::JsValue) -> Result<(), ppo_settings::SettingsError> {
        self.0.set_sync(key_path, value)
    }

    fn set(&self, _: String, _: ppo_common::js_value::JsValue) -> BoxFuture<'static, Result<(), ppo_settings::SettingsError>> {
        never()
    }
}

/// The mods' calls of the Dolphin manager in a second start: the bundled Dolphin is never ready (above).
struct SecondStartModsDolphin(DolphinManager);

impl ppo_dolphin_mods::setup::ModsDolphinSetup for SecondStartModsDolphin {
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, ppo_dolphin_mods::mods_manager::ModsResult<()>> {
        never()
    }

    fn dolphin_tool_path(&self) -> ppo_dolphin_mods::mods_manager::ModsResult<String> {
        ppo_dolphin_mods::setup::ModsDolphinSetup::dolphin_tool_path(&self.0)
    }

    fn set_mod_builds(&self, builds: ppo_dolphin_mods::setup::ModBuildsFn) {
        ppo_dolphin_mods::setup::ModsDolphinSetup::set_mod_builds(&self.0, builds)
    }

    fn launch_plus_family_dolphin(&self, build: Value) -> BoxFuture<'static, ppo_dolphin_mods::mods_manager::ModsResult<Value>> {
        ppo_dolphin_mods::setup::ModsDolphinSetup::launch_plus_family_dolphin(&self.0, build)
    }
}

/// The games store's fetch in a second start: no answer ever comes (above).
struct SecondStartFetch;

impl ppo_dolphin_install::fetch::Fetch for SecondStartFetch {
    fn fetch<'a>(&'a self, _: ppo_dolphin_install::fetch::Request<'a>) -> BoxFuture<'a, ppo_dolphin_install::InstallResult<ppo_dolphin_install::fetch::Response>> {
        futures::future::pending().boxed()
    }
}

/// `installModules(flags)`. Called inside the async runtime, before the app is ready.
pub fn install(registry: &mut Registry, events: Events, s: &Arc<HostServices>, flags: ppo_platform::flags::ConfigFlags, start: Start) -> Result<Modules, ppo_settings::SettingsError> {
    let app = s.app_info.clone();
    let env = s.env();
    let user_data = s.user_data();
    let is_packaged = s.is_packaged();
    let dolphin_host = Arc::new(AppDolphinHost(s.clone()));

    // const settingsManager = new SettingsManager();
    let settings = match start {
        Start::First => SettingsManager::new(&app, events.clone())?,
        Start::Second => SettingsManager::with_store(
            Arc::new(SecondStartSettings(ppo_settings::electron_settings::ElectronSettings::new(&app.paths.user_data))),
            ppo_settings::default_settings::default_app_settings(&app),
            events.clone(),
        )?,
    };

    // const appUpdater = new AppUpdater(settingsManager);
    let urls = ppo_accounts::config::resolve_service_urls(&*env);
    let engine = ppo_main::update_engine::AutoUpdater::new(
        ppo_main::update_engine::EngineEnv {
            platform: s.platform(),
            arch: crate::host::process::arch().to_owned(),
            version: app.version.clone(),
            app_name: app.name.clone(),
            is_packaged,
            user_data: user_data.clone(),
            base_cache_path: ppo_main::update_engine::app_cache_dir(&s.platform(), &*env, &app.paths.home.to_string_lossy()),
            app_update_config_path: if is_packaged {
                app.paths.resources.join("app-update.yml").to_string_lossy().into_owned()
            } else {
                // `app.getAppPath()`: release/app, as `electron release/app` runs it.
                s.launcher_dir.join("release").join("app").join("dev-app-update.yml").to_string_lossy().into_owned()
            },
            resources_path: app.paths.resources.to_string_lossy().into_owned(),
            os_release: ppo_platform::bootstrap::os_release(),
            accept_language: app.locale.clone(),
            now: Arc::new(ppo_common::js::date_now),
            random_bytes: Arc::new(random_bytes),
            log: updater_log(),
        },
        s.engine_app(),
        s.install_ops(),
        Some(signature_check()),
    );
    let updater = ppo_main::app_updater::AppUpdater::new(
        Arc::new(engine.clone()),
        Arc::new(UpdaterSettingsOf(settings.clone())),
        ppo_main::app_updater::UpdaterEnv {
            platform: s.platform(),
            is_packaged,
            version: app.version.clone(),
            exec_path: app.paths.exe.to_string_lossy().into_owned(),
            state_dir: user_data.clone(),
            temp_dir: ppo_common::node_os::tmpdir(),
            updates_url: urls.launcher_updates.clone(),
            updates_url_overridden: env("PPO_UPDATES_URL").is_some_and(|v| !v.is_empty()),
            now: Arc::new(ppo_common::js::date_now),
            log: updater_log(),
            failed_event: ppo_main::setup::UpdateEvents::failed_event(events.clone()),
        },
    );
    {
        let updater = updater.clone();
        engine.set_install_hook(move || updater.mark_install_started());
    }

    // const dolphinManager = new DolphinManager(settingsManager);
    let dolphin = DolphinManager::new(settings.clone(), app.clone(), dolphin_host.clone());
    // dolphinManager.setLaunchGate(() => appUpdater.assertUpToDate());
    {
        let updater = updater.clone();
        dolphin.set_launch_gate(Arc::new(move || {
            let updater = updater.clone();
            async move { updater.assert_up_to_date().await.map_err(adapters::launch_gate_error) }.boxed()
        }));
    }
    // appUpdater.setBusyCheck(() => dolphinManager.isBusy());
    {
        let dolphin = dolphin.clone();
        updater.set_busy_check(move || dolphin.is_busy());
    }
    // setupDolphinIpc({ dolphinManager });
    let dolphin = ppo_dolphin::setup::setup(registry, events.clone(), dolphin, dolphin_host);
    // setupProjectPunchIpc({ dolphinManager });
    ppo_project_punch::setup::setup(
        registry,
        events.clone(),
        ppo_project_punch::setup::PunchSetup { dolphin: Arc::new(dolphin.clone()), env: env.clone(), is_packaged, fetch: None, other_pplus_build: None },
    );
    // const { accountsManager, serviceUrls } = setupAccountsIpc();
    let accounts = ppo_accounts::setup::setup(
        registry,
        events.clone(),
        ppo_accounts::setup::AccountsSetup { app: app.clone(), env: env.clone(), test_mode_active: s.test_mode_active },
    );
    let accounts_manager = accounts.accounts_manager.clone();
    let accounts_api = accounts.service_urls.accounts_api.clone();
    // The page's start waits for the account's record and ranked profile: asked for now, not when it
    // gets there (AccountsManager.prefetchAtStart). After ready: Linux decrypts the stored session only then.
    {
        let (ready, settings, accounts_manager) = (s.ready.wait(), settings.clone(), accounts_manager.clone());
        tokio::spawn(async move {
            ready.await;
            if let Some(uid) = settings.get().accounts.active_id.filter(|uid| !uid.is_empty()) {
                accounts_manager.prefetch_at_start(&uid);
            }
        });
    }
    let session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync> = {
        let accounts_manager = accounts_manager.clone();
        Arc::new(move |uid: String| {
            let m = accounts_manager.clone();
            async move { m.session_token(&uid).await }.boxed()
        })
    };
    let netplay_online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync> = {
        let dolphin = dolphin.clone();
        Arc::new(move || Ok(PathBuf::from(dolphin.netplay_online_dir())))
    };
    // const socialClient = setupSocialIpc({ accountsManager, accountsApi: serviceUrls.accountsApi, dolphinManager });
    let social = ppo_social::setup::setup(
        registry,
        events.clone(),
        ppo_social::setup::SocialSetup {
            accounts_api: accounts_api.clone(),
            user_data: app.paths.user_data.clone(),
            session_token: session_token.clone(),
            netplay_online_dir: netplay_online_dir.clone(),
        },
    );
    // setupDiscordIpc({ dolphinManager });
    let discord = ppo_social::discord::setup::setup(registry, discord_setup(&dolphin, netplay_online_dir));
    // setupSpectateIpc({ accountsManager, accountsApi: serviceUrls.accountsApi, dolphinManager, settingsManager });
    match ppo_spectate::setup::setup(
        registry,
        events.clone(),
        ppo_spectate::setup::SpectateSetup {
            accounts_api: accounts_api.clone(),
            session_token,
            dolphin: Arc::new(dolphin.clone()),
            settings: Arc::new(SpectateSettingsOf(settings.clone())),
        },
    ) {
        // A game to watch is looked up in the social stream's live games feed before the list is fetched.
        Ok(spectate) => {
            let social = social.clone();
            spectate.set_live_list(Arc::new(move |uid: &str| social.live_feed_list(uid)));
        }
        // (The original's setup threw out of installModules: an uncaught exception of the main process.)
        Err(err) => LOG.error(format!("Uncaught Exception: {}", err.js_string())),
    }
    // setupReplaysIpc({ settingsManager, dolphinManager });
    // Its `createDatabase(...)` took its first steps before it returned (the database's lines, up
    // to its first `await`, on the main thread): ppo-database opens on a thread of its own, so the
    // start waits for those steps here, before the next module's lines (ppo_database::start).
    let database_started = ppo_database::start::expect_create();
    let replays = install_replays(registry, &events, s, &settings, &dolphin);
    if !database_started.wait(Duration::from_secs(60)) {
        log::warn!("The replay database's first steps did not come in 60 s");
    }
    // setupSettingsIpc({ settingsManager, dolphinManager });
    {
        let engine = engine.clone();
        ppo_settings::setup(
            registry,
            ppo_settings::SettingsSetup {
                settings_manager: settings.clone(),
                dolphin_manager: Arc::new(dolphin.clone()),
                with_own_replay_folder: Arc::new(ppo_replays::own_replay_folder::with_own_replay_folder),
                set_auto_install_on_app_quit: Arc::new(move |value| engine.set_auto_install_on_app_quit(value)),
                platform: app.platform,
            },
        );
    }
    // const mods = setupModsIpc({ settingsManager, dolphinManager, accountsManager });
    let mods = ppo_dolphin_mods::setup::setup(
        registry,
        events.clone(),
        ppo_dolphin_mods::setup::ModsSetup {
            settings: Arc::new(settings.clone()),
            dolphin: Arc::new(dolphin.clone()),
            dolphin_setup: match start {
                Start::First => Arc::new(dolphin.clone()),
                Start::Second => Arc::new(SecondStartModsDolphin(dolphin.clone())),
            },
            accounts: Arc::new(ModsAccountsOf(accounts_manager.clone())),
            open_path: s.open_path(),
            base: None,
        },
    );
    // setupGamesIpc({ dolphinManager, mods, site: serviceUrls.accountsApi });
    let games = ppo_dolphin_games::setup::setup(
        registry,
        events.clone(),
        ppo_dolphin_games::setup::GamesSetup {
            dolphin: Arc::new(dolphin.clone()),
            mods: Arc::new(mods.clone()),
            site: accounts_api.clone(),
            open_path: s.open_path(),
            env: env.clone(),
            is_packaged,
            base: match start {
                Start::First => None,
                Start::Second => {
                    let mut options = ppo_dolphin_games::games::GamesOptions::new(String::new, String::new());
                    options.fetch = Some(Arc::new(SecondStartFetch));
                    Some(options)
                }
            },
        },
    );
    {
        let ready = s.ready.wait();
        tokio::spawn(async move {
            ready.await;
            games.when_ready();
        });
    }
    // Game switch snapshots made ahead in the background (dolphin/snapshot_makers.ts), a minute after the start.
    {
        let (ready, dolphin) = (s.ready.wait(), dolphin.clone());
        tokio::spawn(async move {
            ready.await;
            tokio::time::sleep(Duration::from_secs(60)).await;
            dolphin.start_snapshot_makers();
        });
    }
    // const isoGameData = isoGameDataReader(dolphinManager);
    let iso_game_data = ppo_main::check_iso::iso_game_data_reader(Arc::new(dolphin.clone()));
    let iso_checker = Arc::new(ppo_main::check_iso::IsoChecker::new(user_data.clone(), events.clone()));
    let check_iso = {
        let (iso_checker, iso_game_data) = (iso_checker.clone(), iso_game_data.clone());
        move |iso_path: String| match start {
            Start::First => iso_checker.check_iso(&iso_path, iso_game_data.clone()),
            Start::Second => never(),
        }
    };
    // setupGameAssetsIpc({ settingsManager, dolphinManager, checkIso, findGameCard });
    let game_assets = install_game_assets(registry, &events, s, &settings, &dolphin, &mods, Arc::new(check_iso.clone()));
    // const emissary = setupEmissaryIpc({ dolphinManager, settingsManager, checkIso });
    let emissary = ppo_emissary::setup::setup(
        registry,
        events.clone(),
        ppo_emissary::setup::EmissarySetup {
            dolphin: Arc::new(dolphin.clone()),
            settings: Arc::new(settings.clone()),
            check_iso: Arc::new(move |iso_path| {
                let checked = check_iso(iso_path);
                async move { checked.await == ppo_common::types::IsoValidity::Valid }.boxed()
            }),
            testing: s.emissary_testing(),
            under_arm64_translation: s.under_arm64_translation(),
        },
    );
    // dolphinManager.setEmissary(emissary);
    dolphin.set_emissary(Arc::new(move || emissary.emissary()));
    // setupBrawlbackIpc({ dolphinManager, settingsManager, socialClient });
    let brawlback = ppo_brawlback::setup::setup(
        registry,
        events.clone(),
        ppo_brawlback::setup::BrawlbackSetup {
            dolphin: Arc::new(dolphin.clone()),
            settings: Arc::new(settings.clone()),
            social: Arc::new(social),
            windows: Arc::new(LateHandOverWindows(s.clone())),
            user_data: user_data.clone(),
            is_packaged,
            when_ready: s.ready.as_fn(),
            safe_storage: s.safe_storage(),
            open_external: s.open_external(),
            env: env.clone(),
            platform: s.platform(),
        },
    );
    // const browserWindowManager = new BrowserWindowManager(); (the app's own: browser_windows.rs)
    // setupMainIpc({ dolphinManager, settingsManager, flags, browserWindowManager, appUpdater, accountsManager });
    let update_events = ppo_main::setup::setup(
        registry,
        events.clone(),
        ppo_main::setup::MainSetup {
            dolphin_manager: Arc::new(dolphin.clone()),
            settings: Arc::new(SettingsForMainOf(settings.clone())),
            accounts: Arc::new(AccountsForMainOf(accounts_manager)),
            app_updater: updater.clone(),
            app: s.app_for_main(),
            iso_checker,
            network: Arc::new(ppo_main::network_diagnostics::NetworkEnv::default()),
        },
    );
    engine.set_listener(Arc::new(update_events));
    // main/setup.ts `ipcMain.on("getAppBootstrapSync", ...)`: left to the app by ppo-main
    // (`LEFT_TO_THE_APP`), at setupMainIpc's place.
    {
        let (app, updater, test_mode, is_development) = (app.clone(), updater.clone(), s.test_mode_active, !s.node_env_production);
        registry.handle_sync("getAppBootstrapSync", move || {
            let update_state = updater.get_update_state().map(|state| serde_json::to_value(state).expect("an update state is JSON"));
            let env = ppo_platform::bootstrap::BootstrapEnv { is_development, test_mode, flags: &flags };
            Ok(serde_json::to_value(ppo_platform::bootstrap::get_app_bootstrap(&app, env, update_state)).expect("the bootstrap is JSON"))
        });
    }

    Ok(Modules { settings, dolphin, updater, engine, discord, brawlback, replays, game_assets })
}

/// The installer's signature check (main/app_updater.ts `verifyUpdateCodeSignature`), with
/// update_signature.ts's lines on the unscoped log.
fn signature_check() -> ppo_main::update_engine::SignatureCheck {
    Arc::new(|publisher_names: Vec<String>, file: String| {
        async move {
            let logger = ppo_main::update_signature::SignatureLogger { info: Arc::new(|m| LOG.info(m)), warn: Arc::new(|m| LOG.warn(m)) };
            let run = |executable: String, args: Vec<String>, timeout: u64| ppo_main::update_signature::run_in_shell(executable, args, timeout);
            ppo_main::update_signature::verify_update_signature(&publisher_names, &file, &logger, &run, &ppo_common::js::date_now).await
        }
        .boxed()
    })
}

/// social/discord/setup.ts's calls of the Dolphin manager and of `readGameStatus` and
/// `readReplayHeader`.
fn discord_setup(dolphin: &DolphinManager, netplay_online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync>) -> ppo_social::discord::setup::DiscordSetup {
    let (d1, d2, d3, d4, d5) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone());
    ppo_social::discord::setup::DiscordSetup {
        is_netplay_running: Arc::new(move || d1.is_netplay_running()),
        running_plus_family: Arc::new(move || d2.running_plus_family()),
        running_other_game: Arc::new(move || d3.running_other_game()),
        netplay_online_dir,
        // dolphinManager.isPlaybackOpen() / playbackStatus(): the instance "playback".
        is_playback_open: Arc::new(move || d4.is_playback_open("playback")),
        playback_status: Arc::new(move || {
            let dolphin = d5.clone();
            async move {
                let status = dolphin.playback_status("playback").await;
                Ok(status.map(|status| {
                    let value = serde_json::to_value(&status).unwrap_or(Value::Null);
                    ppo_social::discord::setup::PlaybackStatus {
                        state: value["state"].as_str().unwrap_or_default().to_owned(),
                        replay: value["replay"].as_str().map(str::to_owned),
                    }
                }))
            }
            .boxed()
        }),
        // readGameStatus(onlineDir): the status when it is fresh.
        read_game_status: Arc::new(|online_dir: PathBuf| {
            async move {
                let now = ppo_common::js::date_now() as i64;
                match ppo_dolphin_base::room_handoff::read_game_status(&online_dir.to_string_lossy(), now).await {
                    ppo_dolphin_base::room_handoff::StatusRead::Fresh { status } => Some(Value::Object(status.0)),
                    _ => None,
                }
            }
            .boxed()
        }),
        // readReplayHeader(file): the header's stage, build and players.
        read_replay_header: Arc::new(|file: String| {
            async move {
                let read = tokio::task::spawn_blocking(move || ppo_replays::replay_format::read_replay_header(&file)).await;
                let header = match read {
                    Ok(Ok(header)) => header,
                    Ok(Err(err)) => return Err(err.message().to_owned()),
                    Err(err) => return Err(err.to_string()),
                };
                let meta = header.meta;
                Ok(ppo_social::discord::types::DiscordReplay {
                    stage_id: meta.stage_id.map(serde_json::Number::from),
                    game_build: meta.game_build,
                    players: meta
                        .players
                        .into_iter()
                        .map(|p| ppo_social::discord::types::DiscordReplayPlayer {
                            display_name: p.display_name,
                            character_id: serde_json::Number::from(p.character_id),
                            team_id: p.team_id.map(serde_json::Number::from),
                        })
                        .collect(),
                })
            }
            .boxed()
        }),
        rpc: None,
    }
}

/// replays/setup.ts: the module, and what it gives the Dolphin manager.
fn install_replays(registry: &mut Registry, events: &Events, s: &Arc<HostServices>, settings: &SettingsManager, dolphin: &DolphinManager) -> ppo_replays::setup::Replays {
    let (s1, s2, s3, s4, s5) = (settings.clone(), settings.clone(), settings.clone(), settings.clone(), settings.clone());
    let (d1, d2) = (dolphin.clone(), dolphin.clone());
    let replays = ppo_replays::setup::setup(
        registry,
        events.clone(),
        ppo_replays::setup::ReplaysSetup {
            user_data: s.user_data(),
            locale: s.locale(),
            is_development: s.is_development(),
            migrations_folder: s.migrations_folder(),
            trash_item: s.trash_item(),
            highlight_settings: Arc::new(move || {
                let settings = s1.get().settings;
                ppo_replays::highlights::highlight_service::HighlightSettings {
                    detect_highlights: !settings.disable_highlight_detection,
                    clip_on_lrz: settings.clip_on_lrz,
                    clip_hotkeys: settings.clip_hotkeys,
                }
            }),
            replay_folders: Arc::new(move || {
                let settings = s2.get().settings;
                std::iter::once(settings.root_slp_path).chain(settings.extra_slp_paths).collect()
            }),
            manual_clips: Arc::new(move || adapters::manual_clips(&s3)),
            save_manual_clips: Arc::new(move |clips| {
                let saved = s4.update_setting("manualClips", adapters::manual_clips_to_save(&s4, clips));
                async move { saved.await.map_err(|err| err.to_string()) }.boxed()
            }),
            root_slp_path: Arc::new(move || s5.get_root_slp_path()),
            spectate_dir: Arc::new(move || d1.spectate_dir()),
            room_watch_dir: Arc::new(move || {
                ppo_common::node_path::join(&[&d2.netplay_online_dir(), ppo_dolphin_base::room_watch_files::ROOM_WATCH_FOLDER])
            }),
        },
    );
    // A replay folder moved into the Brawl Online folder keeps its indexed games and highlights.
    {
        let replays = replays.clone();
        dolphin.set_replay_path_rebaser(Arc::new(move |folder_move: ppo_dolphin_install::main_folder::FolderMove| {
            let replays = replays.clone();
            async move {
                let folder_move = ppo_replays::rebase_replay_paths::FolderMove { from: folder_move.from, to: folder_move.to };
                replays.rebase_replay_paths(&folder_move).await.map_err(|err| ppo_dolphin_install::error::InstallError::new(err.to_string()))
            }
            .boxed()
        }));
    }
    // The playback Dolphin's seek bar clips (Clip, then "Save as highlight"): Replays > Highlights > Manual Clips.
    {
        let replays = replays.clone();
        let _ = dolphin.subscribe(move |event| {
            if let ppo_dolphin_base::types::DolphinEvent::PlaybackStatus(event) = event {
                replays.on_playback_status(&adapters::saved_clips(event.status.saved_clips.as_deref().unwrap_or_default()));
            }
        });
    }
    dolphin.follow_room_watch_clips();
    // A replay played gets its highlights, hotkey clips and manual clips as stars on the seek bar.
    {
        let replays = replays.clone();
        dolphin.set_replay_marks(Some(Arc::new(move |paths: Vec<String>| {
            let replays = replays.clone();
            async move { Ok(adapters::playback_marks(replays.replay_marks(&paths).await)) }.boxed()
        })));
    }
    replays
}

/// game_assets/setup.ts with install_modules.ts's `checkIso` and `findGameCard`, and what it hangs
/// on the settings and the Dolphin manager.
fn install_game_assets(
    registry: &mut Registry,
    events: &Events,
    s: &Arc<HostServices>,
    settings: &SettingsManager,
    dolphin: &DolphinManager,
    mods: &ppo_dolphin_mods::mods_manager::ModsManager,
    check_iso: Arc<dyn Fn(String) -> BoxFuture<'static, ppo_common::types::IsoValidity> + Send + Sync>,
) -> ppo_game_assets::setup::GameAssets {
    let iso_settings = settings.clone();
    let (mods, for_cards) = (mods.clone(), dolphin.clone());
    let game_assets = ppo_game_assets::setup::setup(
        registry,
        events.clone(),
        ppo_game_assets::setup::GameAssetsSetup {
            is_packaged: s.is_packaged(),
            cwd: s.cwd(),
            user_data: s.user_data(),
            env: s.env(),
            when_ready: s.ready.wait(),
            iso_path: Arc::new(move || iso_settings.get().settings.iso_path),
            dolphin_manager: Arc::new(dolphin.clone()),
            check_iso,
            // The first of the player's games whose card is a supported release of the plugin game.
            find_game_card: Arc::new(move |game: Value| {
                let (builds, boot) = (mods.builds(), for_cards.netplay_launcher_dol());
                async move { Ok(find_game_card(builds, &boot, &game).await) }.boxed()
            }),
        },
    );
    // Project+ removed (Settings > Mod Versions): its card's part of the look is kept first.
    {
        let (keep, refresh) = (game_assets.clone(), game_assets.clone());
        dolphin.set_project_plus_look(Some(ppo_dolphin::manager::ProjectPlusLook {
            keep: Arc::new(move |card: String| {
                let assets = keep.clone();
                async move { assets.project_plus_look_keep(&card).await.map_err(adapters::install_error) }.boxed()
            }),
            refresh: Arc::new(move || {
                let assets = refresh.clone();
                async move { assets.project_plus_look_refresh().await.map_err(adapters::install_error) }.boxed()
            }),
        }));
    }
    // A new disc (or none) changes the look; so does the first run with a disc.
    {
        let assets = game_assets.clone();
        let _ = settings.on_setting_change("isoPath", move |_, _| {
            let changed = assets.on_iso_path_changed();
            tokio::spawn(async move {
                if let Err(err) = changed.await {
                    unhandled_rejection(&err.js_string());
                }
            });
        });
    }
    // First run: extract again once the Dolphin set-up has put the SD card in place.
    {
        let assets = game_assets.clone();
        let _ = dolphin.subscribe(move |event| assets.on_dolphin_event(event));
    }
    game_assets
}

/// install_modules.ts `findGameCard`: the first build that is there, has a card, and whose card
/// `identifyPlusFamilyCard` says is `game`.
/// (`game` as the page sent it: `card?.build.id === game` is never true of one that is no text.)
async fn find_game_card(builds: Vec<serde_json::Map<String, Value>>, boot: &str, game: &Value) -> Option<ppo_game_assets::game_stage_icons::GameCard> {
    for build in builds {
        if adapters::truthy(build.get("missing").unwrap_or(&Value::Null)) || !adapters::truthy(build.get("sdPath").unwrap_or(&Value::Null)) {
            continue;
        }
        let sd_path = build.get("sdPath").and_then(Value::as_str).map(str::to_owned);
        let launcher_path = build.get("launcherPath").and_then(Value::as_str).map(str::to_owned);
        let card = ppo_dolphin_mods::plus_family::identify_plus_family_card(&ppo_dolphin_mods::plus_family::PlusFamilyGame { sd_path: sd_path.clone(), launcher_path }, boot).await;
        if let Some(card) = card.filter(|card| game.as_str() == Some(card.build.id.as_str())) {
            return Some(ppo_game_assets::game_stage_icons::GameCard { sd_path: sd_path.unwrap_or_default(), folder: card.build.folder });
        }
    }
    None
}

/// What the modules hung on Electron's quit events (main.ts and the setups), in the order the
/// original added them.
pub fn add_quit_steps(host: &Arc<Host>, modules: &Arc<Modules>) {
    // main.ts `before-quit`: in the Launch Project+ mode the game's Dolphin closes with the
    // launcher. (An update's quit skips the phase: `before-quit-for-update`.)
    let m = modules.clone();
    host.shutdown.add(Phase::BeforeQuit, "the netplay Dolphin of Launch Project+", move |_| {
        let dolphin = m.dolphin.clone();
        async move {
            if !dolphin.is_netplay_running() {
                return;
            }
            if let Err(err) = dolphin.close_netplay_for_quit().await {
                let text = ppo_platform::log::format_text(&[
                    ppo_platform::log::Arg::text("Could not close the netplay Dolphin on quit:"),
                    ppo_platform::log::Arg::Error(format!("{}: {}", err.name(), err.message)),
                ]);
                LOG.error(text);
            }
        }
    });
    // social/discord/setup.ts `app.on("will-quit", () => rpc.close())`.
    let m = modules.clone();
    host.shutdown.add(Phase::WillQuit, "Discord's connection", move |_| {
        m.discord.close();
        async {}
    });
    // dolphin/brawlback/setup.ts `app.on("will-quit", ...)`.
    let m = modules.clone();
    host.shutdown.add(Phase::WillQuit, "Brawlback", move |_| {
        m.brawlback.quit();
        async {}
    });
    // main.ts `will-quit`: a settings save still on its way is waited for, 5 s at most; a second
    // quit goes on without it.
    let m = modules.clone();
    host.shutdown.add_ending_at_second_quit(Phase::WillQuit, "the settings save on its way", move |_| {
        let settings = m.settings.clone();
        async move {
            if settings.is_saving() {
                let _ = tokio::time::timeout(Duration::from_millis(5000), settings.when_saved()).await;
            }
        }
    });
    // main.ts `app.on("quit", () => killMakersNow())`: the hidden game switch snapshot makers end
    // with the launcher (a maker left running runs unseen until the PC shuts down). main.ts adds
    // it when it loads, before any module's setup adds its own, so it is the phase's first step.
    // (main.rs calls it again at `RunEvent::Exit`, main.ts's `process.on("exit")`.)
    host.shutdown.add(Phase::Quit, "the game switch snapshot makers", move |_| {
        ppo_dolphin::maker_process::kill_makers_now();
        async {}
    });
    // replays/setup.ts `app.on("quit", ...)`: the indexing workers end with the launcher.
    let m = modules.clone();
    host.shutdown.add(Phase::Quit, "the replay indexing workers", move |_| {
        let replays = m.replays.clone();
        async move { replays.quit().await }
    });
    // electron-updater's `quit` listener: a downloaded update installs on quit.
    let m = modules.clone();
    host.shutdown.add(Phase::Quit, "the update's install on quit", move |info| {
        m.engine.on_app_quit(info.exit_code);
        async {}
    });
}

/// main.ts `playReplayAndShowStats`, up to "Show the stats page": the playback Dolphin installed,
/// the replay's release decided, the replay played when it can be here. Answers whether it plays.
pub async fn play_replay(modules: &Modules, file_path: &str) -> Result<bool, ppo_dolphin_install::error::InstallError> {
    let dolphin = &modules.dolphin;
    // Ensure playback dolphin is actually installed
    dolphin.install_dolphin(ppo_dolphin_base::types::DolphinLaunchType::Playback).await?;
    let d = dolphin.decide_replay_release(&[file_path.to_owned()], ppo_dolphin_base::types::ReplayPlayChoice::Auto).await?;
    let playing = matches!(d.result, ppo_dolphin_base::types::ReplayPlayResult::Playing { .. });
    if playing {
        let mut comm = serde_json::Map::new();
        comm.insert("mode".into(), Value::from("normal"));
        comm.insert("replay".into(), Value::from(file_path));
        // (startFrame: undefined, playAnyway: `d.playAnyway || undefined`: absent when not set.)
        if d.play_anyway {
            comm.insert("playAnyway".into(), Value::Bool(true));
        }
        dolphin.launch_playback_dolphin("playback", comm, d.release.clone(), None).await?;
    }
    Ok(playing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_game_card_is_looked_for_only_in_builds_that_are_there_with_a_card() {
        let build = |json: Value| json.as_object().unwrap().clone();
        // Missing, or without a card: never read (the paths do not exist; reading would answer none too).
        let builds = vec![build(serde_json::json!({ "missing": true, "sdPath": "x" })), build(serde_json::json!({ "sdPath": "" })), build(serde_json::json!({ "sdPath": null }))];
        assert_eq!(find_game_card(builds, "boot.dol", &Value::String("vbrawl".into())).await, None);
    }

    #[test]
    fn random_bytes_are_as_many_as_asked() {
        assert_eq!(random_bytes(16).len(), 16);
        assert_ne!(random_bytes(16), random_bytes(16));
    }
}
