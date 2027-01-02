//! Every module of the launcher, made and set up in order, with the managers handed from one to
//! the next.
//!
//! The adapters between crates are in adapters.rs; what the setups ask of the app is the host
//! services (host/services.rs). What each module does at quit is added to the quit by
//! [`add_quit_steps`]; what is done with the managers after the app is ready is in life.rs.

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

/// The unscoped log.
const LOG: Scope = Scope::new("");

/// The modules [`install`] made: what the app and the quit use afterwards.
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
/// the app has them. An event sent before there is a window reaches nobody.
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
/// before the app is ready).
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
        // The error text of a window asked for before the app is ready.
        self.0.hand_over_windows().ok_or_else(|| "Cannot create BrowserWindow before app is ready".to_owned())
    }
}

/// `n` random bytes from the system.
fn random_bytes(n: usize) -> Vec<u8> {
    let mut bytes = vec![0; n];
    getrandom::fill(&mut bytes).expect("the system's random bytes");
    bytes
}

/// The updater's log: the unscoped log's levels.
fn updater_log() -> ppo_main::app_updater::UpdaterLog {
    ppo_main::app_updater::UpdaterLog {
        debug: Arc::new(|m| LOG.debug(m)),
        info: Arc::new(|m| LOG.info(m)),
        warn: Arc::new(|m| LOG.warn(m)),
        error: Arc::new(|m| LOG.error(m)),
    }
}

/// A failed task nobody waited for: the log's line for it.
fn unhandled_rejection(error: &str) {
    LOG.error(format!("Unhandled rejection {error}"));
}

/// Whether this is the launcher's first start or a second one (main.rs, `!lock_obtained`), which
/// sets the modules up and then ends while another launcher runs.
///
/// A second start's modules get as far as the game asset cache's line and the games' card
/// migration, and stop at the first wait on each of these paths, so the second start leaves the
/// first launcher's work and files alone:
/// - the ISO check (`checkIso`: the disc's details and the cache's file) never answers;
/// - the mods' DolphinTool waits for the bundled Dolphin's check forever: no "Bundled Dolphin
///   ...: unchanged", no game's disc read for Other Games, its hash or its "is in Other Games"
///   (the first launcher does those);
/// - the Settings file's asynchronous save is never done, so a line such as "... starts with the
///   codes" comes again at the next start (a synchronous save still writes);
/// - the games catalog's fetch never answers: no "the list of games could not be read", not even
///   from a closed local port.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Start {
    First,
    Second,
}

/// A wait a second start never sees the end of (above).
fn never<T: Send + 'static>() -> BoxFuture<'static, T> {
    futures::future::pending().boxed()
}

/// The Settings file as the second start sees it: read and `setSync` as always, `set` never done.
struct SecondStartSettings(ppo_settings::settings_file::SettingsFile);

impl ppo_settings::settings_file::SettingsStore for SecondStartSettings {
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

/// Makes and sets up every module, in order. Called inside the async runtime, before the app is ready.
pub fn install(registry: &mut Registry, events: Events, s: &Arc<HostServices>, flags: ppo_platform::flags::ConfigFlags, start: Start) -> Result<Modules, ppo_settings::SettingsError> {
    let app = s.app_info.clone();
    let env = s.env();
    let user_data = s.user_data();
    let is_packaged = s.is_packaged();
    let dolphin_host = Arc::new(AppDolphinHost(s.clone()));

    // The settings.
    let settings = match start {
        Start::First => SettingsManager::new(&app, events.clone())?,
        Start::Second => SettingsManager::with_store(
            Arc::new(SecondStartSettings(ppo_settings::settings_file::SettingsFile::new(&app.paths.user_data))),
            ppo_settings::default_settings::default_app_settings(&app),
            events.clone(),
        )?,
    };

    // The update engine, and the app updater over it.
    let urls = ppo_accounts::config::resolve_service_urls(&*env);
    let website = urls.website.clone();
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
                // Not packaged: the development update config in release/app.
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

    // The Dolphin manager.
    let dolphin = DolphinManager::new(settings.clone(), app.clone(), dolphin_host.clone());
    // Before any module reads the game files' folder.
    if matches!(start, Start::First) && !s.test_mode_active {
        dolphin.choose_first_start_folder();
    }
    // A game starts only while the launcher is up to date.
    {
        let updater = updater.clone();
        dolphin.set_launch_gate(Arc::new(move || {
            let updater = updater.clone();
            async move { updater.assert_up_to_date().await.map_err(adapters::launch_gate_error) }.boxed()
        }));
    }
    let brawl_builds = crate::skin_cards::brawl_builds(&dolphin);
    // The updater asks the Dolphin manager whether it is busy.
    {
        let dolphin = dolphin.clone();
        updater.set_busy_check(move || dolphin.is_busy());
    }
    // Dolphin's endpoints.
    let dolphin = ppo_dolphin::setup::setup(registry, events.clone(), dolphin, dolphin_host);
    // Accounts, and the services' addresses.
    let accounts = ppo_accounts::setup::setup(
        registry,
        events.clone(),
        ppo_accounts::setup::AccountsSetup { app: app.clone(), env: env.clone(), test_mode_active: s.test_mode_active },
    );
    let accounts_manager = accounts.accounts_manager.clone();
    let accounts_api = accounts.service_urls.accounts_api.clone();
    let matchmaking_host = accounts.service_urls.matchmaking_host.clone();
    // mm's games table from the server in place of the built-in one (a new mod release needs no launcher release).
    ppo_accounts::games_table::setup(
        registry,
        events.clone(),
        ppo_accounts::client::AccountsHttpClient::new(
            accounts_api.clone(),
            format!("{}-launcher/{}", ppo_common::product::PRODUCT_SLUG, ppo_common::constants::app_version()),
        ),
        app.paths.user_data.clone(),
    );
    // The page's start waits for the account's record and ranked profile: asked for now, not when it
    // gets there (`AccountsManager::prefetch_at_start`). After ready: Linux decrypts the stored session only then.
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
    // Social.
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
    // Discord's activity.
    let discord = ppo_social::discord::setup::setup(registry, discord_setup(&dolphin, netplay_online_dir));
    // Spectating.
    match ppo_spectate::setup::setup_with_multiview(
        registry,
        events.clone(),
        ppo_spectate::setup::SpectateSetup {
            accounts_api: accounts_api.clone(),
            session_token,
            dolphin: Arc::new(dolphin.clone()),
            settings: Arc::new(SpectateSettingsOf(settings.clone())),
        },
        Arc::new(crate::multiview_window::AppMultiviewWindow),
    ) {
        // A game to watch is looked up in the social stream's live games feed before the list is fetched.
        Ok((spectate, multiview)) => {
            for client in std::iter::once(&spectate).chain(multiview.clients()) {
                let social = social.clone();
                client.set_live_list(Arc::new(move |uid: &str| social.live_feed_list(uid)));
            }
            crate::multiview_window::set_multiview(multiview);
        }
        // (A setup that fails is logged as an uncaught exception; the other modules go on.)
        Err(err) => LOG.error(format!("Uncaught Exception: {}", err.js_string())),
    }
    // Replays. The replay database opens on a thread of its own; the start waits for its first
    // steps here, so their lines come before the next module's (ppo_database::start).
    let database_started = ppo_database::start::expect_create();
    let replays = install_replays(registry, &events, s, &settings, &dolphin);
    if !database_started.wait(Duration::from_secs(60)) {
        log::warn!("The replay database's first steps did not come in 60 s");
    }
    // Settings' endpoints.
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
    // Mods.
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
    // Games.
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
    let games_store = games.catalog_url().to_owned();
    // The training pack behind the lab button (P+ Training Mode Mod): the build the games catalog pins.
    {
        let games = games.clone();
        let replay_settings = settings.clone();
        let pinned: Arc<dyn Fn() -> futures::future::BoxFuture<'static, Option<ppo_project_punch::types::ProjectPunchRelease>> + Send + Sync> = Arc::new(move || {
            let games = games.games();
            async move {
                let t = games.training().await?;
                ppo_project_punch::project_punch::pinned_release(&t.version, &t.url, t.size as f64, &t.sha256)
            }
            .boxed()
        });
        ppo_project_punch::setup::setup(
            registry,
            events.clone(),
            ppo_project_punch::setup::PunchSetup {
                dolphin: Arc::new(dolphin.clone()),
                env: env.clone(),
                is_packaged,
                fetch: None,
                other_pplus_build: None,
                pinned: Some(pinned),
                // The player's newest Project+ replays go on the card for its Replays list.
                replay_folders: Some(Arc::new(move || {
                    let settings = replay_settings.get().settings;
                    std::iter::once(settings.root_slp_path).chain(settings.extra_slp_paths).collect()
                })),
            },
        );
    }
    {
        let ready = s.ready.wait();
        tokio::spawn(async move {
            ready.await;
            games.when_ready();
        });
    }
    // Game switch snapshots made ahead in the background, a minute after the start.
    {
        let (ready, dolphin) = (s.ready.wait(), dolphin.clone());
        tokio::spawn(async move {
            ready.await;
            tokio::time::sleep(Duration::from_secs(60)).await;
            dolphin.start_snapshot_makers();
        });
    }
    // The disc check.
    let iso_game_data = ppo_main::check_iso::iso_game_data_reader(Arc::new(dolphin.clone()));
    let iso_checker = Arc::new(ppo_main::check_iso::IsoChecker::new(user_data.clone(), events.clone()));
    let check_iso = {
        let (iso_checker, iso_game_data) = (iso_checker.clone(), iso_game_data.clone());
        move |iso_path: String| match start {
            Start::First => iso_checker.check_iso(&iso_path, iso_game_data.clone()),
            Start::Second => never(),
        }
    };
    // Game assets.
    let game_assets = install_game_assets(registry, &events, s, &settings, &dolphin, &mods, Arc::new(check_iso.clone()));
    // The Music tab (docs/design/music.md).
    let music = crate::music_tab::music(&dolphin, PathBuf::from(&user_data), PathBuf::from(game_assets.cache_dir()), brawl_builds.clone());
    ppo_music::setup::setup(registry, events.clone(), &music);
    // The Stages tab (docs/design/stages.md).
    let stages = crate::stages_tab::stages(&dolphin, PathBuf::from(&user_data), PathBuf::from(game_assets.cache_dir()), brawl_builds.clone(), website.clone());
    // The Skins page (docs/design/skins.md): costume previews by the render Dolphin, the Project+ HD textures, and what is
    // brought in there, songs and stages too.
    let (preview, shelf) = ppo_skins::setup::setup(
        registry,
        events.clone(),
        ppo_skins::setup::SkinsSetup {
            dolphin: Arc::new(dolphin.clone()),
            user_data: user_data.clone(),
            builds: brawl_builds.clone(),
            website: website.clone(),
            api: accounts_api.clone(),
            games: games_store,
            songs: Some(Arc::new(ppo_music::setup::PageSongs(music.clone()))),
            stages: Some(Arc::new(ppo_stages::setup::PageStages(stages.clone()))),
        },
    );
    ppo_stages::setup::setup(registry, events.clone(), &stages, preview);
    // Its profiles (docs/design/skin-profiles.md), and the Wii page's card, which is made of one.
    let downloads = s.app_for_main().downloads_path();
    let profiles = ppo_profiles::setup::setup(
        registry,
        events.clone(),
        ppo_profiles::setup::ProfilesSetup {
            user_data: PathBuf::from(&user_data),
            dolphin: Arc::new(dolphin.clone()),
            shelf,
            stages: stages.clone(),
            music: music.clone(),
            save_as: Arc::new(move |name, ending| {
                let options = ppo_main::setup::SaveDialogOptions {
                    default_path: ppo_common::node_path::join(&[&downloads, &format!("{name}.{ending}")]),
                    filters: vec![(ending.to_uppercase(), vec![ending.to_owned()])],
                };
                async move {
                    let chosen = crate::host::save_dialog::show_save_dialog(options).await;
                    chosen.file_path.filter(|p| !chosen.canceled && !p.is_empty()).map(PathBuf::from)
                }
                .boxed()
            }),
            show: Arc::new(|file| crate::host::shell_ops::show_item_in_folder(&file.to_string_lossy())),
        },
    );
    let wii_card = crate::skin_cards::wii_card(&dolphin, PathBuf::from(&user_data), music.clone(), stages.clone(), profiles, website);
    ppo_wii_card::setup::setup(registry, events.clone(), wii_card);
    // The Brawl builds read their cards through the player's own skins, stages and music (ppo-skins card_list.rs).
    dolphin.set_build_cards(Arc::new(crate::skin_cards::SkinCards::new(PathBuf::from(&user_data), &dolphin, brawl_builds, music, stages)));
    // EmissaryRecomp.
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
    // The Dolphin manager reaches EmissaryRecomp through it.
    dolphin.set_emissary(Arc::new(move || emissary.emissary()));
    // Brawlback.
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
    // ppo-main's endpoints (the browser windows are the app's own: browser_windows.rs).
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
            network: Arc::new(ppo_main::network_diagnostics::NetworkEnv {
                matchmaking: (matchmaking_host, ppo_main::port_check::MATCHMAKING_PORT),
                ..Default::default()
            }),
        },
    );
    engine.set_listener(Arc::new(update_events));
    // `getAppBootstrapSync`: ppo-main leaves it to the app (`LEFT_TO_THE_APP`).
    {
        let (app, updater, test_mode, is_development) = (app.clone(), updater.clone(), s.test_mode_active, !s.node_env_production);
        registry.handle_sync("getAppBootstrapSync", move || {
            let update_state = updater.get_update_state().map(|state| serde_json::to_value(state).expect("an update state is JSON"));
            let env = ppo_platform::bootstrap::BootstrapEnv { is_development, test_mode, flags: &flags };
            let mut bootstrap = serde_json::to_value(ppo_platform::bootstrap::get_app_bootstrap(&app, env, update_state)).expect("the bootstrap is JSON");
            // Test mode: a staging seeder's accounts and the account to log in as (test_accounts.rs).
            crate::test_accounts::add_to_bootstrap(&mut bootstrap, test_mode);
            Ok(bootstrap)
        });
    }
    // `openTestAccount` (test mode only): another launcher as one of the seeder's accounts (test_accounts.rs).
    {
        let (user_data, exe, argv, packaged, test_mode) =
            (s.app_info.paths.user_data.clone(), s.app_info.paths.exe.clone(), s.argv.clone(), s.app_info.packaged, s.test_mode_active);
        registry.handle_wire("openTestAccount", move |wire: serde_json::Value| {
            let (user_data, exe, argv) = (user_data.clone(), exe.clone(), argv.clone());
            async move {
                let email = match ppo_common::js_payload::prop(&ppo_common::js_payload::of(&wire), "email") {
                    ppo_common::js_value::JsValue::String(email) => email,
                    _ => String::new(),
                };
                if !test_mode {
                    return Err(ppo_ipc::IpcError::new("Test accounts are for test mode."));
                }
                tokio::task::spawn_blocking(move || crate::test_accounts::open_test_account(&email, &user_data, &exe, &argv, packaged))
                    .await
                    .map_err(|err| ppo_ipc::IpcError::new(err.to_string()))?
                    .map_err(ppo_ipc::IpcError::new)?;
                Ok(serde_json::json!({ "success": true }))
            }
        });
    }

    Ok(Modules { settings, dolphin, updater, engine, discord, brawlback, replays, game_assets })
}

/// The downloaded installer's signature check, its lines on the unscoped log.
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

/// Discord's calls of the Dolphin manager, of the game status read and of the replay header read.
fn discord_setup(dolphin: &DolphinManager, netplay_online_dir: Arc<dyn Fn() -> IpcResult<PathBuf> + Send + Sync>) -> ppo_social::discord::setup::DiscordSetup {
    let (d1, d2, d3, d4, d5) = (dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone(), dolphin.clone());
    ppo_social::discord::setup::DiscordSetup {
        is_netplay_running: Arc::new(move || d1.is_netplay_running()),
        running_plus_family: Arc::new(move || d2.running_plus_family()),
        running_other_game: Arc::new(move || d3.running_other_game()),
        netplay_online_dir,
        // The playback Dolphin: the instance "playback".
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
        // The online folder's game status, when it is fresh.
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
        // A replay's header: its stage, build and players.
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

/// The replays module, and what it gives the Dolphin manager.
fn install_replays(registry: &mut Registry, events: &Events, s: &Arc<HostServices>, settings: &SettingsManager, dolphin: &DolphinManager) -> ppo_replays::setup::Replays {
    let (s1, s2, s3, s4, s5, s6, s7) =
        (settings.clone(), settings.clone(), settings.clone(), settings.clone(), settings.clone(), settings.clone(), settings.clone());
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
            removed_hotkey_clips: Arc::new(move || s7.get().settings.removed_hotkey_clips),
            root_slp_path: Arc::new(move || s5.get_root_slp_path()),
            spectate_dir: Arc::new(move || d1.spectate_dir()),
            room_watch_dir: Arc::new(move || {
                ppo_common::node_path::join(&[&d2.netplay_online_dir(), ppo_dolphin_base::room_watch_files::ROOM_WATCH_FOLDER])
            }),
            save_spectated: Arc::new(move || s6.get_save_spectated_games()),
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
                if let Some(watching) = adapters::watching(&event.instance_id, &event.status) {
                    replays.on_watching(watching);
                }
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

/// The game assets module with the disc check and [`find_game_card`], and what it hangs on the
/// settings and the Dolphin manager.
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

/// The game's card: the first build that is there, has a card, and whose card the card check
/// says is `game`. (`game` as the page sent it: one that is no text matches no card.)
async fn find_game_card(builds: Vec<serde_json::Map<String, Value>>, boot: &str, game: &Value) -> Option<ppo_game_assets::game_stage_icons::GameCard> {
    // Else the card of another release that uses the same tables (Cobalt 1.35's for a replay of it, with 1.35.2 here).
    let mut same_tables = None;
    for build in builds {
        if adapters::truthy(build.get("missing").unwrap_or(&Value::Null)) || !adapters::truthy(build.get("sdPath").unwrap_or(&Value::Null)) {
            continue;
        }
        let sd_path = build.get("sdPath").and_then(Value::as_str).map(str::to_owned);
        let launcher_path = build.get("launcherPath").and_then(Value::as_str).map(str::to_owned);
        let card = ppo_dolphin_mods::plus_family::identify_plus_family_card(&ppo_dolphin_mods::plus_family::PlusFamilyGame { sd_path: sd_path.clone(), launcher_path }, boot).await;
        let (Some(card), Some(game)) = (card, game.as_str()) else { continue };
        let found = ppo_game_assets::game_stage_icons::GameCard { sd_path: sd_path.unwrap_or_default(), folder: card.build.folder };
        if card.build.id == game {
            return Some(found);
        }
        use ppo_common::games_catalog::tables_of;
        if tables_of(&card.build.id) == tables_of(game) {
            same_tables.get_or_insert(found);
        }
    }
    same_tables
}

/// What the modules do at quit, phase by phase, in the order they run.
pub fn add_quit_steps(host: &Arc<Host>, modules: &Arc<Modules>) {
    // In the Launch Project+ mode the game's Dolphin closes with the launcher. (An update's quit
    // skips this phase.)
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
    // Discord's connection closes.
    let m = modules.clone();
    host.shutdown.add(Phase::WillQuit, "Discord's connection", move |_| {
        m.discord.close();
        async {}
    });
    // Brawlback's quit.
    let m = modules.clone();
    host.shutdown.add(Phase::WillQuit, "Brawlback", move |_| {
        m.brawlback.quit();
        async {}
    });
    // A settings save still on its way is waited for, 5 s at most; a second quit goes on without
    // it.
    let m = modules.clone();
    host.shutdown.add_ending_at_second_quit(Phase::WillQuit, "the settings save on its way", move |_| {
        let settings = m.settings.clone();
        async move {
            if settings.is_saving() {
                let _ = tokio::time::timeout(Duration::from_millis(5000), settings.when_saved()).await;
            }
        }
    });
    // The hidden game switch snapshot makers end with the launcher (a maker left running runs
    // unseen until the PC shuts down). It is the phase's first step. (main.rs calls it again at
    // `RunEvent::Exit`.)
    host.shutdown.add(Phase::Quit, "the game switch snapshot makers", move |_| {
        ppo_dolphin::maker_process::kill_makers_now();
        async {}
    });
    // The replay indexing workers end with the launcher.
    let m = modules.clone();
    host.shutdown.add(Phase::Quit, "the replay indexing workers", move |_| {
        let replays = m.replays.clone();
        async move { replays.quit().await }
    });
    // A downloaded update installs on quit.
    let m = modules.clone();
    host.shutdown.add(Phase::Quit, "the update's install on quit", move |info| {
        m.engine.on_app_quit(info.exit_code);
        async {}
    });
}

/// A replay file opened with the launcher, up to showing its stats (host.rs): the playback
/// Dolphin installed, the replay's release decided, the replay played when it can be here.
/// Answers whether it plays.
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
        // (No startFrame; playAnyway only when it is set.)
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
