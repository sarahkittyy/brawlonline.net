//! The life of the app around its window.
//!
//! - [`register`]: the endpoints the app answers itself (`takeBrawlLinks`), and the page's log
//!   lines (electron-log's renderer side in the page), written to main.log.
//! - [`after_ready`]: from the moment the app is ready: the pending update's check, the launch
//!   version, the `brawlonline:` scheme's registration, the window, the periodic update checks, the
//!   links and files of this start and of later ones.
//! - [`quit`]: the quit, in the phases of shutdown.rs.
//! - [`end_when_idle`]: the end of a second start (main.rs).

use crate::host::Host;
use crate::links::PendingLinks;
use crate::shutdown::{Phase, QuitInfo};
use crate::single_instance::SecondInstance;
use ppo_core::Scope;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Manager};

const LOG: Scope = Scope::new("");

/// Every step of the quit has run: the exit that follows is let through (main.rs).
pub static READY_TO_EXIT: AtomicBool = AtomicBool::new(false);

/// The endpoints the app answers itself.
pub fn register(registry: &mut ppo_ipc::Registry, links: Arc<PendingLinks>, log: Arc<ppo_platform::log::Log>) {
    // The links that arrived, each handed out once.
    registry.handle("takeBrawlLinks", move |_: Value| {
        let links = links.clone();
        async move { Ok(json!({ "links": links.take() })) }
    });

    // The main side of electron-log's channel: the page's log calls go to main.log.
    let for_messages = log.clone();
    registry.on_send(ppo_platform::log::renderer::CHANNEL, move |args| {
        let Some(message) = args.first() else { return };
        if let ppo_platform::log::renderer::Outcome::ErrorBox { title, content } = for_messages.renderer_message(message) {
            // (The box holds only this thread up.)
            std::thread::spawn(move || crate::applog::error_box(&title, &content));
        }
    });
    registry.handle(ppo_platform::log::renderer::CHANNEL, move |payload: Value| {
        let log = log.clone();
        async move { Ok(log.renderer_invoke(&payload)) }
    });
}

/// The launcher's quit. See shutdown.rs for the order.
pub fn quit(app: &AppHandle, host: &Arc<Host>, info: QuitInfo) {
    if !host.shutdown.begin() {
        return;
    }
    if let Some(watch) = host.start_watch.get() {
        watch.closing();
    }
    // A start from now on takes the profile itself, as Chromium's on Linux does (the AppImage
    // update starts the new launcher during this quit).
    #[cfg(target_os = "linux")]
    crate::single_instance::quitting();
    let (app, host) = (app.clone(), host.clone());
    tauri::async_runtime::spawn(async move {
        host.shutdown.run(Phase::BeforeQuit, info).await;
        // Every window closes once the BeforeQuit phase lets the quit through.
        let on_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            for window in on_main.webview_windows().into_values() {
                let _ = window.destroy();
            }
            #[cfg(windows)]
            crate::webview_windows::let_go_of_web_views();
        });
        host.shutdown.run(Phase::WillQuit, info).await;
        host.shutdown.run(Phase::Quit, info).await;
        READY_TO_EXIT.store(true, Ordering::SeqCst);
        app.exit(info.exit_code);
    });
}

/// At `ready`, before anything else: electron-log's preload file written into the profile
/// (`electron-log-preload.js`), in every start (ppo_platform::log::preload). A failure is a warning.
pub fn write_log_preload(user_data: &std::path::Path) {
    if let Err(err) = ppo_platform::log::preload::write(user_data) {
        let path = user_data.join(ppo_platform::log::preload::FILE_NAME);
        LOG.warn(format!("Error: {}", ppo_platform::node_error::message(&err, "open", &path, None)));
    }
}

/// How often [`end_when_idle`] looks at the runtime's workers, and how many looks in a row must
/// find them all waiting with nothing done between.
const IDLE_LOOK: Duration = Duration::from_millis(5);
const IDLE_LOOKS: u32 = 4;
/// A runtime that never rests (a module that polls in a loop) does not keep a second start alive.
const IDLE_AT_MOST: Duration = Duration::from_secs(10);

/// The end of a second start, after `ready`: the process ends at the first moment it has nothing
/// to run. What the modules do here runs on the async runtime: this ends the process once every
/// worker of `runtime` has been waiting for work (`worker_park_unpark_count` odd) with nothing run
/// between, for [`IDLE_LOOKS`] looks [`IDLE_LOOK`] apart; work handed to a blocking thread wakes a
/// worker when it is done, so a file call under way that ends within that time is waited for.
/// `log` is ended first (whole lines only: ppo-platform `Log::end`). The looks are made from a
/// thread of their own, so they wake no worker.
pub fn end_when_idle(runtime: tokio::runtime::Handle, log: Arc<ppo_platform::log::Log>) {
    std::thread::spawn(move || {
        let metrics = runtime.metrics();
        let look = || (0..metrics.num_workers()).map(|worker| metrics.worker_park_unpark_count(worker)).collect::<Vec<_>>();
        let began = std::time::Instant::now();
        let mut last = look();
        let mut quiet = 0;
        while quiet < IDLE_LOOKS && began.elapsed() < IDLE_AT_MOST {
            std::thread::sleep(IDLE_LOOK);
            let now = look();
            let resting = now.iter().all(|count| count % 2 == 1);
            quiet = if resting && now == last { quiet + 1 } else { 0 };
            last = now;
        }
        log.end();
        std::process::exit(0);
    });
}

/// The watch of a running start: main.log says when the page, the window thread or the runtime has stopped under one.
fn watch_starts(app: &AppHandle) -> ppo_main::start_watch::StartWatch {
    use ppo_main::start_watch::{Limits, Probes, StartWatch};
    let runtime = tauri::async_runtime::handle().inner().clone();
    let (for_window, for_page) = (app.clone(), app.clone());
    StartWatch::new(
        Arc::new(|message: &str| LOG.warn(message)),
        Probes {
            on_runtime: Box::new(move |answer| drop(runtime.spawn(async move { answer() }))),
            on_window_thread: Box::new(move |answer| {
                let app = for_window.clone();
                let _ = for_window.run_on_main_thread(move || {
                    let Some(window) = crate::window::main_window(&app) else { return answer("no window".into()) };
                    let shown = if window.is_visible().unwrap_or(false) { "shown" } else { "hidden" };
                    let minimized = if window.is_minimized().unwrap_or(false) { ", minimized" } else { "" };
                    let focused = if window.is_focused().unwrap_or(false) { "focused" } else { "not focused" };
                    answer(format!("{shown}{minimized}, {focused}"));
                });
            }),
            in_page: Box::new(move |answer| {
                let Some(window) = crate::window::main_window(&for_page) else { return };
                let answer = std::sync::Mutex::new(Some(answer));
                let _ = window.eval_with_callback("document.visibilityState", move |text| {
                    if let Some(answer) = answer.lock().unwrap().take() {
                        answer(text);
                    }
                });
            }),
        },
        Limits::default(),
    )
}

/// The launcher from the moment the app is ready. `argv`: this start's command line. `second`: the
/// command lines of later starts (single_instance.rs), each with what to tell once it is handled.
pub fn after_ready(app: AppHandle, host: Arc<Host>, argv: Vec<String>, mut second: tokio::sync::mpsc::UnboundedReceiver<(SecondInstance, std::sync::mpsc::Sender<()>)>) {
    // main.log says when this process's runtime ran nothing for seconds, and when its blocking threads or its window
    // thread didn't.
    {
        let _runtime = tauri::async_runtime::handle().inner().enter();
        let _ = ppo_main::hang_watch::watch_main_loop(Arc::new(|message: &str| LOG.warn(message)), Default::default());
        let _ = ppo_main::hang_watch::watch_blocking_pool(Arc::new(|message: &str| LOG.warn(message)), Default::default());
        let window_thread = app.clone();
        let _ = ppo_main::hang_watch::watch_window_thread(
            Arc::new(|message: &str| LOG.warn(message)),
            Arc::new(move |work| window_thread.run_on_main_thread(work).is_ok()),
            Default::default(),
        );
        let _ = host.start_watch.set(watch_starts(&app));
    }
    tauri::async_runtime::spawn(async move {
        // The pending update's check, then the launch version (for the changelog), before the window.
        if let Some(modules) = host.modules() {
            // A failure is logged and ends the start here, before the window.
            if let Err(err) = modules.updater.verify_pending_update().await {
                LOG.error(ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(format!("Error: {}", err.message))]));
                return;
            }
            if let Err(err) = ppo_platform::changelog_version::note_launch_version(&modules.settings, &host.services.app_info.version).await {
                LOG.error(ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(format!("{}: {}", err.name, err.message))]));
                return;
            }
        }
        // The `brawlonline:` scheme's registration: not waited for.
        let options = ppo_platform::url_scheme::RegisterOptions { packaged: host.env.packaged, test_mode: host.env.test_mode, exe: host.env.exe.clone() };
        std::thread::spawn(move || ppo_platform::url_scheme::register_url_scheme(&options));
        crate::window::create_window(&app, &host).await;
        #[cfg(windows)]
        if host.env.packaged && !host.env.test_mode {
            crate::taskbar_pins::refresh_after_install(host.env.exe.clone());
        }
        // A run from the checkout may show the window-level host services alone (host/try_services.rs).
        crate::host::try_services::run(&host);
        // The renderer checks once as it starts (initialize_app); a launcher left open keeps checking,
        // and checks by itself 30 s in when the page made no check (a page that failed to start).
        if let Some(modules) = host.modules() {
            modules.updater.start_periodic_checks();
        }
        // Handle a link or a replay file if provided.
        crate::links::at_start(&app, &host, &argv);
        // The command lines of later starts, as they come.
        while let Some((second, handled)) = second.recv().await {
            crate::links::second_instance(&app, &host, &second.argv);
            let _ = handled.send(());
        }
    });
}
