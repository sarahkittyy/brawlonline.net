//! Brawl Online's launcher, the Tauri one. See ../PORTING.md.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod env;
mod host;
mod protocols;
mod shell;
mod sidecar;
#[cfg(windows)]
mod webview_windows;
mod window;

use std::sync::Arc;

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

fn main() {
    let _ = log::set_logger(&StderrLog);
    log::set_max_level(if std::env::var_os("PPO_LOG_DEBUG").is_some() { log::LevelFilter::Debug } else { log::LevelFilter::Info });
    let env = env::AppEnv::read();
    let mut registry = ppo_ipc::Registry::new();
    shell::register(&mut registry);
    let host = Arc::new(host::Host::new(env, registry));

    let (for_app, for_assets, for_sync, for_setup) = (host.clone(), host.clone(), host.clone(), host.clone());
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
        .setup(move |app| {
            for_setup.start(app.handle().clone());
            window::open_main(app.handle(), &for_setup);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the launcher did not start");
}
