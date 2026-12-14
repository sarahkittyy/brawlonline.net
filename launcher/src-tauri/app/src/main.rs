//! Brawl Online's launcher, the Tauri one. See ../PORTING.md.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod browser_windows;
mod dialog;
mod dropped_files;
mod env;
mod file_drag;
mod host;
mod interface_zoom;
mod menu;
mod protocols;
mod shell;
mod sidecar;
#[cfg(windows)]
mod webview_windows;
mod window;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, RunEvent};

/// This process's own log lines, on stderr until the launcher's log file is here.
// TODO(port): from ppo-platform (main.log, with electron-log's format and levels).
struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target().starts_with("brawl_online") || metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("[{}] {}", record.level().as_str().to_lowercase(), record.args());
        }
    }

    fn flush(&self) {}
}

/// A quit has been asked for, and what has to end first has ended.
static QUITTING: AtomicBool = AtomicBool::new(false);
static READY_TO_EXIT: AtomicBool = AtomicBool::new(false);

/// What ending the launcher waits for, at most. (Electron sets no limit on the first part; a main
/// process that no longer answers must not keep a launcher with no window running.)
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Electron's `app.quit()` as main.ts has it: the game's Dolphin of the Launch Project+ mode closes
/// first (`before-quit`), a save of the settings still on its way is waited for (`will-quit`, 5 s at
/// most), then the launcher ends.
// TODO(port): both are the dolphin and settings modules' (the "sidecar:beforeQuit" handler).
pub fn quit(app: &AppHandle, host: &Arc<host::Host>) {
    quit_with(app, host, 0);
}

fn quit_with(app: &AppHandle, host: &Arc<host::Host>, code: i32) {
    if QUITTING.swap(true, Ordering::SeqCst) {
        return;
    }
    let (app, host) = (app.clone(), host.clone());
    tauri::async_runtime::spawn(async move {
        match tokio::time::timeout(QUIT_WAIT, host.sidecar_call("sidecar:beforeQuit", serde_json::json!({}))).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => log::warn!("{err}"),
            Err(_) => log::warn!("The launcher's main process did not answer before the quit"),
        }
        READY_TO_EXIT.store(true, Ordering::SeqCst);
        app.exit(code);
    });
}

fn main() {
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(if std::env::var_os("PPO_LOG_DEBUG").is_some() { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    let env = env::AppEnv::read();
    let mut registry = ppo_ipc::Registry::new();
    shell::register(&mut registry);
    let host = Arc::new(host::Host::new(env, registry));

    let (for_app, for_assets, for_sync, for_setup, for_run) = (host.clone(), host.clone(), host.clone(), host.clone(), host.clone());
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
            for_setup.start(app.handle().clone());
            // menu.ts: macOS has one menu, the app's; Windows and Linux have the window's (window.rs).
            #[cfg(target_os = "macos")]
            app.set_menu(menu::build(app.handle(), &for_setup)?)?;
            window::open_main(app.handle(), &for_setup);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the launcher did not start")
        .run(move |app, event| match event {
            RunEvent::ExitRequested { code, api, .. } => {
                if READY_TO_EXIT.load(Ordering::SeqCst) {
                    return;
                }
                api.prevent_exit();
                // main.ts `window-all-closed`: on macOS the launcher stays, and its Window menu
                // offers the window again; elsewhere it quits.
                #[cfg(target_os = "macos")]
                if code.is_none() {
                    menu::offer_window_again(app, true);
                    return;
                }
                quit_with(app, &for_run, code.unwrap_or(0));
            }
            // main.ts `activate`: the Dock icon clicked with no window open.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => window::reopen_main(),
            _ => {}
        });
}
