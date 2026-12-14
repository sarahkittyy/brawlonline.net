//! Brawl Online's launcher, the Tauri one. See ../PORTING.md.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod env;
mod host;
mod protocols;
mod shell;
mod sidecar;
mod window;

use std::sync::Arc;
use tauri::Manager;

fn main() {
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
            window::open_main(app.handle(), &for_setup)?;
            let _ = app.get_webview_window(window::MAIN_WINDOW);
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("the launcher did not start");
}
