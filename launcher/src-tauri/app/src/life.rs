//! The life of the app: what main.ts does around its window. PORT_NOTES.md, "Life of the app", has
//! every step of main.ts with who does it here.
//!
//! - [`register`]: the endpoints main.ts itself answers (`takeBrawlLinks`), and the page's log
//!   lines when this process writes main.log.
//! - [`after_ready`]: main.ts `main()` from `app.whenReady()` on.
//! - [`quit`]: `app.quit()`.

use crate::env::Backend;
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

/// The old main process started the quit itself: this process only waits for it to end.
static MAIN_PROCESS_QUITS: AtomicBool = AtomicBool::new(false);

/// How long the quit waits for the old main process, at most. (Electron sets no limit on the
/// game's Dolphin closing; a main process that no longer answers must not keep a launcher with no
/// window running.)
const QUIT_WAIT: Duration = Duration::from_secs(60);

/// The endpoints of main.ts's own.
pub fn register(registry: &mut ppo_ipc::Registry, links: Arc<PendingLinks>, own_log: Option<Arc<ppo_platform::log::Log>>) {
    // main.ts `ipc_takeBrawlLinks`: the links that arrived, each handed out once.
    registry.handle("takeBrawlLinks", move |_: Value| {
        let links = links.clone();
        async move { Ok(json!({ "links": links.take() })) }
    });

    // electron-log's main side (`log.initialize()`): the page's log calls go to main.log. While the
    // old main process writes the file, its electron-log takes them.
    if let Some(log) = own_log {
        let for_messages = log.clone();
        registry.on_send(ppo_platform::log::renderer::CHANNEL, move |args| {
            let Some(message) = args.first() else { return };
            if let ppo_platform::log::renderer::Outcome::ErrorBox { title, content } = for_messages.renderer_message(message) {
                // (Electron's box holds its main process up; here only this thread.)
                std::thread::spawn(move || crate::applog::error_box(&title, &content));
            }
        });
        registry.handle(ppo_platform::log::renderer::CHANNEL, move |payload: Value| {
            let log = log.clone();
            async move { Ok(log.renderer_invoke(&payload)) }
        });
    }
}

/// The quit's steps while the launcher's modules live in the old main process: its own
/// `before-quit`, `will-quit` and `quit` listeners are what the quit waits for. Each module that
/// moves to Rust adds its own step instead (shutdown.rs; PORT_NOTES.md lists them).
pub fn add_main_process_quit_steps(host: &Arc<Host>) {
    if host.env.backend == Backend::Rust {
        return;
    }
    // main.ts `before-quit`: in the Launch Project+ mode the game's Dolphin closes with the launcher.
    let weak = Arc::downgrade(host);
    host.shutdown.add(Phase::BeforeQuit, "the old main process: the game's Dolphin of Launch Project+", move |_| {
        let host = weak.upgrade();
        async move {
            let Some(host) = host else { return };
            if MAIN_PROCESS_QUITS.load(Ordering::SeqCst) || host.sidecar().is_none_or(|sidecar| sidecar.is_gone()) {
                return;
            }
            match tokio::time::timeout(QUIT_WAIT, host.sidecar_call("sidecar:beforeQuit", json!({}))).await {
                Ok(Ok(_)) => {}
                Ok(Err(err)) => log::warn!("{err}"),
                Err(_) => log::warn!("The launcher's main process did not answer before the quit"),
            }
        }
    });
    // `will-quit` (Discord's connection, Brawlback's, the settings save) and `quit` (the replay
    // workers): the old main process quits as the launcher did, and is waited for.
    let weak = Arc::downgrade(host);
    host.shutdown.add(Phase::WillQuit, "the old main process: its own quit", move |_| {
        let host = weak.upgrade();
        async move {
            let Some(host) = host else { return };
            let Some(sidecar) = host.sidecar().cloned() else { return };
            if sidecar.is_gone() {
                return;
            }
            if !MAIN_PROCESS_QUITS.load(Ordering::SeqCst) {
                sidecar.quit();
            }
            let gone = sidecar.gone();
            let limit = tokio::time::sleep(QUIT_WAIT);
            tokio::pin!(gone, limit);
            loop {
                tokio::select! {
                    () = &mut gone => break,
                    () = &mut limit => {
                        log::warn!("The launcher's main process did not end with the quit");
                        break;
                    }
                    // Electron's second `app.quit()`: its `will-quit` then no longer waits for the settings.
                    () = host.shutdown.asked_again() => sidecar.quit(),
                }
            }
        }
    });
}

/// Electron's `app.quit()` as main.ts has it. See shutdown.rs for the order.
pub fn quit(app: &AppHandle, host: &Arc<Host>, info: QuitInfo) {
    if !host.shutdown.begin() {
        return;
    }
    // A start from now on takes the profile itself, as Chromium's on Linux does (the AppImage
    // update starts the new launcher during this quit).
    #[cfg(target_os = "linux")]
    crate::single_instance::quitting();
    let (app, host) = (app.clone(), host.clone());
    tauri::async_runtime::spawn(async move {
        host.shutdown.run(Phase::BeforeQuit, info).await;
        // Electron closes every window once `before-quit` lets the quit through.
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

/// The old main process quits by itself (a module's `app.quit()`: the updater's install): the
/// launcher ends with it.
pub fn quit_with_the_main_process(app: &AppHandle, host: &Arc<Host>, for_update: bool) {
    MAIN_PROCESS_QUITS.store(true, Ordering::SeqCst);
    quit(app, host, QuitInfo { exit_code: 0, for_update });
}

/// electron-log's `log.initialize()` at `ready`, before main.ts's own listeners: its preload file
/// written into the profile, in every start (ppo_platform::log::preload). A failure is logged as
/// electron-log's `logger.warn(err)` does.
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

/// The end of a second start, after `ready`: Electron's quit asked before the app was ready posts
/// the run loop's QuitWhenIdleClosure once it is ready, so the process ends at the first moment its
/// loop has nothing to run. What the modules do here runs on the async runtime: this ends the
/// process once every worker of `runtime` has been waiting for work (`worker_park_unpark_count` odd)
/// with nothing run between, for [`IDLE_LOOKS`] looks [`IDLE_LOOK`] apart; work handed to a blocking
/// thread wakes a worker when it is done, so a file call under way that ends within that time is
/// waited for, as the original's thread pool's answers were. `log` is ended first (whole lines
/// only: ppo-platform `Log::end`). The looks are made from a thread of their own, so they wake no
/// worker.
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

/// main.ts `main()`, from `app.whenReady()` on. `argv`: this start's command line. `second`: the
/// command lines of later starts (single_instance.rs), each with what to tell once it is handled.
pub fn after_ready(app: AppHandle, host: Arc<Host>, argv: Vec<String>, mut second: tokio::sync::mpsc::UnboundedReceiver<(SecondInstance, std::sync::mpsc::Sender<()>)>) {
    // main.ts `watchMainLoop`: main.log says when this process ran nothing for seconds.
    {
        let _runtime = tauri::async_runtime::handle().inner().enter();
        let _ = ppo_main::hang_watch::watch_main_loop(Arc::new(|message: &str| LOG.warn(message)), Default::default());
    }
    tauri::async_runtime::spawn(async move {
        // `await appUpdater.verifyPendingUpdate(); await noteLaunchVersion(settingsManager, app.getVersion());`
        // While the old main process runs, it does both before it says it is ready
        // (src/tauri/sidecar/main.ts).
        if let Some(sidecar) = host.sidecar() {
            let _ = sidecar.ready().await;
        }
        if let Some(modules) = host.modules() {
            // `main().catch(log.error)`: a failure ends main() here, before the window.
            if let Err(err) = modules.updater.verify_pending_update().await {
                LOG.error(ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(format!("Error: {}", err.message))]));
                return;
            }
            if let Err(err) = ppo_platform::changelog_version::note_launch_version(&modules.settings, &host.services.app_info.version).await {
                LOG.error(ppo_platform::log::format_text(&[ppo_platform::log::Arg::Error(format!("{}: {}", err.name, err.message))]));
                return;
            }
        }
        // `void registerUrlScheme(...)`: not waited for.
        let options = ppo_platform::url_scheme::RegisterOptions { packaged: host.env.packaged, test_mode: host.env.test_mode, exe: host.env.exe.clone() };
        std::thread::spawn(move || ppo_platform::url_scheme::register_url_scheme(&options));
        crate::window::create_window(&app, &host).await;
        // A run from the checkout may show the window-level host services alone (host/try_services.rs).
        crate::host::try_services::run(&host);
        // The renderer checks once as it starts (initialize_app); a launcher left open keeps checking.
        if let Some(modules) = host.modules() {
            modules.updater.start_periodic_checks();
        } else if host.sidecar().is_some() {
            if let Err(err) = host.sidecar_call("sidecar:windowCreated", json!({})).await {
                log::warn!("{err}");
            }
        }
        // Handle a link or a replay file if provided.
        crate::links::at_start(&app, &host, &argv);
        // main.ts `second-instance`.
        while let Some((second, handled)) = second.recv().await {
            crate::links::second_instance(&app, &host, &second.argv);
            let _ = handled.send(());
        }
    });
}
