//! Brawl Online's launcher. See ../README.md.
//!
//! `main`, in order: the first steps (`ppo_platform::startup`), the single instance lock, the
//! modules, the app, the window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adapters;
mod applog;
mod browser_windows;
mod dialog;
mod dropped_files;
mod env;
mod file_drag;
mod gamecube_adapter;
mod host;
mod install_modules;
mod interface_zoom;
mod legacy_storage;
mod leveldb;
mod life;
mod links;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod menu;
mod multiview_window;
mod music_tab;
mod notification_sounds;
mod protocols;
mod shell;
mod shutdown;
mod single_instance;
mod skin_cards;
mod song_player;
mod stages_tab;
mod test_accounts;
#[cfg(windows)]
mod taskbar_pins;
#[cfg(windows)]
mod webview2_setup;
#[cfg(windows)]
mod webview_windows;
mod window;

use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::{AppHandle, RunEvent};

/// The app's own notes (a call that failed on its way): on stderr, never in
/// main.log, whose lines are the launcher's (`ppo_core::Scope`).
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("brawl_online") || metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        // Not `eprintln!`, which panics when stderr has closed (the terminal that started the
        // launcher was closed: EPIPE). The note is then lost, as it should be.
        if self.enabled(record.metadata()) {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "[{}] {}", record.level().as_str().to_lowercase(), record.args());
        }
    }

    fn flush(&self) {}
}

/// The launcher's quit, as a menu's Quit asks it.
pub fn quit(app: &AppHandle, host: &Arc<host::Host>) {
    life::quit(app, host, shutdown::QuitInfo { exit_code: 0, for_update: false });
}

fn main() {
    // ORIGINAL_XDG_CURRENT_DESKTOP is set in the launcher's own environment as it starts, so every
    // program the launcher starts has it (ppo_common::node_spawn): first of all, before any thread
    // exists.
    ppo_common::node_spawn::init_child_env();
    let context = tauri::generate_context!();
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(if std::env::var_os("PPO_LOG_DEBUG").is_some() { log::LevelFilter::Debug } else { log::LevelFilter::Info });

    // The first steps, up to the log: the app's name, GTK's input method, a staging build's
    // environment, test mode's profile folder, the legacy profile folder, the log. First of all,
    // before any other thread exists: it sets environment variables.
    let packaged = env::is_packaged();
    let (node_env_development, debug_prod) = env::development_settings(packaged);
    let argv: Vec<String> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let input = ppo_platform::startup::StartInput {
        identity: ppo_platform::AppIdentity { packaged, version: context.package_info().version.to_string(), resources: None },
        argv: argv.clone(),
        node_env_development,
        debug_prod,
    };
    let (prepared, platform_log) = match ppo_platform::startup::start(&input, true) {
        Ok(started) => started,
        Err(err) => {
            // A test switch with a bad value: the error is shown in this box, and the process then
            // stays, with no window and nothing running, until it is stopped from outside. Kept so:
            // the box's title and text, and the process left behind, are what the launcher has always
            // done with a bad switch (only test runs set them).
            log::error!("{err}");
            applog::error_box("A JavaScript error occurred in the main process", &format!("Uncaught Exception:\nError: {err}"));
            loop {
                std::thread::park();
            }
        }
    };
    // Linux: what GTK and WebKitGTK read as they start (the window's class, the renderer's
    // switches), still before any other thread exists.
    #[cfg(target_os = "linux")]
    linux::prepare(prepared.test_mode.active, prepared.remote_debugging_port, linux::stored_hardware_acceleration(&prepared.app.paths.user_data));
    applog::AppLog::install(platform_log.clone());
    let env = env::AppEnv::read(&prepared);

    // Only allow a single app instance in production
    let (second_tx, second_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut lock_obtained = true;
    // (Test mode with a seeder's accounts takes it too: one launcher per account's profile, test_accounts.rs.)
    let _lock = if packaged || test_accounts::wants_single_instance(prepared.test_mode.active) {
        let this_start = single_instance::SecondInstance {
            argv: links::chromium_argv(&argv, cfg!(windows)),
            working_directory: prepared.app.paths.cwd.to_string_lossy().into_owned(),
        };
        match single_instance::request(&env.user_data_dir, &this_start, move |second| {
            // The hand-over returns to the later start once the first launcher has handled it: the
            // first launcher's lines about it come before any of the later start's.
            let (handled_tx, handled_rx) = std::sync::mpsc::channel();
            if second_tx.send((second, handled_tx)).is_ok() {
                let _ = handled_rx.recv_timeout(std::time::Duration::from_secs(2));
            }
        }) {
            Ok(single_instance::Outcome::Obtained(lock)) => Some(lock),
            // The launcher that runs has this start's command line. This start still installs the
            // modules and logs its start lines before it ends (below).
            Ok(single_instance::Outcome::HandedOver) => {
                lock_obtained = false;
                None
            }
            Err(err) => {
                log::warn!("The single instance lock could not be taken: {err}");
                None
            }
        }
    } else {
        None
    };

    // Every module is set up here (install_modules.rs).
    let pending_links = Arc::new(links::PendingLinks::default());
    let mut registry = ppo_ipc::Registry::new();
    shell::register(&mut registry);
    notification_sounds::register(&mut registry);
    song_player::register(&mut registry);
    life::register(&mut registry, pending_links.clone(), platform_log.clone());
    let app_events = Arc::new(install_modules::AppEvents::default());
    gamecube_adapter::register(&mut registry, ppo_ipc::Events::new(app_events.clone()));
    let services = Arc::new(host::services::HostServices::new(env.app_info.clone(), argv.clone(), env.test_mode, env.launcher_dir.clone(), env.node_env_production));
    // The replay database's later steps wait for the app to be ready: the backup's file calls and
    // the driver's start (ppo_database::start; released in `setup` below), so their lines come after
    // `ready` in main.log.
    ppo_database::start::MAIN_LOOP.hold();
    ppo_database::start::DRIVER.hold();
    let modules = {
        let _runtime = tauri::async_runtime::handle().inner().enter();
        let start = if lock_obtained { install_modules::Start::First } else { install_modules::Start::Second };
        match install_modules::install(&mut registry, ppo_ipc::Events::new(app_events.clone()), &services, prepared.flags, start) {
            Ok(modules) => Some(Arc::new(modules)),
            Err(err) => {
                // The settings could not be read: the same box, and the process stays with no
                // window (as for a bad test switch above).
                log::error!("{err}");
                applog::error_box("A JavaScript error occurred in the main process", &format!("Uncaught Exception:\n{}: {}", err.name, err.message));
                loop {
                    std::thread::park();
                }
            }
        }
    };

    // Settings > Advanced > Hardware Acceleration, logged before the app is ready. The web view's
    // own switch is set by webview_windows.rs.
    if let Some(modules) = &modules {
        services.log_hardware_acceleration(modules.settings.get().settings.hardware_acceleration);
    }

    // The lines about the first steps (test mode, the legacy folder, GTK).
    prepared.log_start_lines();

    // A second start: no window is made and no quit phase runs; the process ends with code 0. It
    // has installed the modules (above), becomes ready (the modules' own waits for it go on), and ends at the first moment its runtime has nothing to run
    // (`life::end_when_idle`). What the modules reach by then logs its lines into main.log: the game
    // asset cache's line (right after `ready`), the games' card migration up to its first use of the
    // EmissaryRecomp store (two file calls after `ready`), which logs where its releases come from.
    // Not the replay database's statements: its driver never starts in a second start
    // (ppo_database::start::DRIVER stays held). Nor the slower background work (the ISO check,
    // DolphinTool's run for the mods, the settings' save): `install_modules::Start::Second` leaves
    // those unanswered. So a second start's lines in main.log are the same few every time, and it
    // never writes Settings.
    if !lock_obtained {
        let (services, platform_log, user_data) = (services.clone(), platform_log.clone(), env.user_data_dir.clone());
        let app = tauri::Builder::default()
            .setup(move |_| {
                // Ready: the log's preload file first, then every module waiting for ready goes on.
                life::write_log_preload(&user_data);
                services.ready.set();
                ppo_database::start::MAIN_LOOP.release();
                life::end_when_idle(tauri::async_runtime::handle().inner().clone(), platform_log);
                Ok(())
            })
            .build(context)
            .expect("the launcher did not start");
        app.run(|_, _| {});
        std::process::exit(0);
    }

    let host = Arc::new(host::Host::new(env, registry, pending_links, services));
    app_events.set_host(&host);
    // The log's `ipc` transport (on in an unpackaged run that is not development): every line of
    // this process goes to each window's page on electron-log's channel (`__ELECTRON_LOG_IPC__`),
    // which the bridge posts to the page and the page's electron-log prints on its console. Before
    // the window exists there is no page to send to.
    if prepared.log_ipc {
        let to_pages = Arc::downgrade(&host);
        platform_log.set_ipc(Some(Arc::new(move |message| {
            if let Some(host) = to_pages.upgrade() {
                host.deliver(ppo_platform::log::ipc::CHANNEL, &[message]);
            }
        })));
    }
    if let Some(modules) = modules {
        install_modules::add_quit_steps(&host, &modules);
        host.set_modules(modules);
    }

    let (for_app, for_assets, for_sync, for_setup, for_run) = (host.clone(), host.clone(), host.clone(), host.clone(), host.clone());
    let mut second_rx = Some(second_rx);
    #[cfg(windows)]
    let for_exit_log = platform_log.clone();
    tauri::Builder::default()
        .manage(host)
        .register_asynchronous_uri_scheme_protocol("app", move |_, request, responder| {
            protocols::app(&for_app, request, responder)
        })
        .register_asynchronous_uri_scheme_protocol("game-asset", move |_, request, responder| {
            protocols::game_asset(&for_assets, request, responder)
        })
        .register_asynchronous_uri_scheme_protocol("ppo-sync", move |_, request, responder| {
            protocols::sync(&for_sync, request, responder)
        })
        .invoke_handler(tauri::generate_handler![host::ipc_invoke, host::ipc_send])
        .on_menu_event(|app, event| menu::on_menu_event(app, event.id().as_ref()))
        .setup(move |app| {
            // The app is ready. The log's preload file is written first.
            life::write_log_preload(&for_setup.env.user_data_dir);
            host::hand_over::note_main_thread();
            // Before the first web view: WebKit reads its typing settings once.
            #[cfg(target_os = "macos")]
            mac::webview::typing_as_typed();
            #[cfg(target_os = "linux")]
            linux::after_gtk_start();
            window::set_app(app.handle(), &for_setup);
            for_setup.start(app.handle().clone());
            // macOS has one menu, the app's; Windows and Linux have the window's (window.rs).
            #[cfg(target_os = "macos")]
            app.set_menu(menu::build(app.handle(), &for_setup)?)?;
            #[cfg(target_os = "macos")]
            mac::zoom_keys::follow();
            // Every module that waits for ready goes on (host/ready.rs), and
            // what the replay database did on the event loop goes on (ppo_database::start).
            for_setup.services.ready.set();
            ppo_database::start::MAIN_LOOP.release();
            ppo_database::start::DRIVER.release();
            if let Some(second_rx) = second_rx.take() {
                life::after_ready(app.handle().clone(), for_setup.clone(), argv.clone(), second_rx);
            }
            Ok(())
        })
        .build(context)
        .expect("the launcher did not start")
        .run(move |app, event| match event {
            RunEvent::ExitRequested { code, api, .. } => {
                if life::READY_TO_EXIT.load(Ordering::SeqCst) {
                    return;
                }
                api.prevent_exit();
                // The quit's own closing of the windows.
                if for_run.shutdown.has_begun() {
                    return;
                }
                // Every window closed: on macOS the launcher stays, and its Window menu offers the
                // window again; elsewhere it quits.
                #[cfg(target_os = "macos")]
                if code.is_none() {
                    menu::offer_window_again(app, true);
                    return;
                }
                life::quit(app, &for_run, shutdown::QuitInfo { exit_code: code.unwrap_or(0), for_update: false });
            }
            // The last moment before the process ends, every quit's way (life::quit has run and
            // destroyed the windows): the process ends after its web views' browser processes
            // (webview_windows.rs), so nothing of the launcher outlives it. main.log ends first:
            // nothing is logged after the quit, though the modules' timers still run meanwhile.
            // The snapshot makers are killed again, for an end that never got to the quit's own step
            // (install_modules::add_quit_steps): no snapshot maker outlives the launcher.
            #[cfg(windows)]
            RunEvent::Exit => {
                ppo_dolphin::maker_process::kill_makers_now();
                for_exit_log.end();
                webview_windows::wait_for_browser_processes();
            }
            #[cfg(not(windows))]
            RunEvent::Exit => ppo_dolphin::maker_process::kill_makers_now(),
            // The Dock icon clicked with no window open.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => window::reopen_main(),
            // A link or a file the system opens with the launcher.
            #[cfg(target_os = "macos")]
            RunEvent::Opened { urls } => {
                for url in urls {
                    match url.to_file_path() {
                        Ok(path) if url.scheme() == "file" => links::open_file(app, &for_run, &path.to_string_lossy()),
                        _ => links::open_url(app, &for_run, url.as_str()),
                    }
                }
            }
            _ => {}
        });
}
