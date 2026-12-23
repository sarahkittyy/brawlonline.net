//! The bundled Dolphin's install failing, and what the page is told (bug report #1001: Play stayed on
//! "Installing Dolphin 0%" until the launcher was closed).
#![cfg(windows)]

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::os::windows::fs::OpenOptionsExt;
use std::sync::{Arc, Mutex};

struct Host {
    bundle: String,
}

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }

    fn env(&self, name: &str) -> Option<String> {
        (name == "PPO_BUNDLED_DOLPHIN").then(|| self.bundle.clone())
    }
}

#[tokio::test]
async fn an_install_that_fails_outside_the_set_up_ends_the_progress_and_so_does_the_next_that_works() {
    let tmp = tempfile::Builder::new().prefix("bundled-install-failed-").tempdir().unwrap();
    let bundle = tmp.path().join("bundle");
    std::fs::create_dir_all(&bundle).unwrap();
    let exe = bundle.join("Dolphin.exe");
    std::fs::write(&exe, "exe").unwrap();
    let manifest = r#"{"version":"1.0.0","executable":"Dolphin.exe","entries":["Dolphin.exe"],"files":1,"size":3}"#;
    std::fs::write(bundle.join("dolphin.json"), manifest).unwrap();

    let mut app = AppInfo::for_tests(tmp.path());
    app.packaged = true;
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host { bundle: bundle.to_string_lossy().into_owned() }));
    let events: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = events.clone();
    let _subscription = manager.subscribe(move |e| {
        let event = serde_json::to_value(e).unwrap();
        seen.lock().unwrap().push(event["type"].as_str().unwrap().to_owned());
    });
    let taken = || std::mem::take(&mut *events.lock().unwrap());

    // Held without sharing: its copy fails, after the install began.
    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&exe).unwrap();
    manager.bundled_dolphin_ready().await;
    let failed = taken();
    assert_eq!(failed.first().map(String::as_str), Some("DOWNLOAD_START"), "{failed:?}");
    assert_eq!(failed.last().map(String::as_str), Some("DOWNLOAD_COMPLETE"), "{failed:?}");

    drop(held);
    manager.bundled_dolphin_ready().await;
    let worked = taken();
    assert_eq!(worked.first().map(String::as_str), Some("DOWNLOAD_START"), "{worked:?}");
    assert_eq!(worked.last().map(String::as_str), Some("DOWNLOAD_COMPLETE"), "{worked:?}");

    // Nothing to install: the page is told nothing.
    manager.bundled_dolphin_ready().await;
    assert_eq!(taken(), Vec::<String>::new());
}
