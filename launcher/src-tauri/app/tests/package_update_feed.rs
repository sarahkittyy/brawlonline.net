//! Work package 23 (PORT_NOTES.md, "Packaging (23)"): the update engine (electron-updater's, ported in
//! ppo-main) against the feed and installer that packaging/win/package.mjs made, served from 127.0.0.1 (run
//! again only when connections of this computer to itself did not get through: ppo_common::testing::loopback).
//! It runs as a launcher of the version before (0.2.48, the Electron launcher's last) would: the check,
//! the download into the pending folder with its SHA-512, and the installer's signature check, once
//! with the package's own app-update.yml and once with the installed signed launcher's (a publisher
//! named). The installer is never started.
//!
//! Not part of `cargo test`: it needs a made package. With PSModulePath unset (Windows PowerShell,
//! which the signature check runs, cannot load its Security module with PowerShell 7's) and a short
//! PATH (System32, Windows, Wbem, WindowsPowerShell\v1.0: through a very long one, cmd.exe finds
//! neither chcp nor powershell.exe, and the check is skipped as electron-updater skips it), and in the
//! release profile with package.mjs' build settings so the packaged build is reused:
//!   PPO_PACKAGED=1 NODE_ENV=production cargo test --release -p brawl-online-launcher \
//!     --test package_update_feed --no-run
//! then the test program it names, with PPO_PACKAGE_OUT=<out>, PPO_PACKAGE_SCRATCH=<empty folder>
//! and that PATH: `<program> --ignored --nocapture`.
#![cfg(windows)]

use ppo_main::app_updater::{EngineConfig, UpdateEngine, UpdaterLog};
use ppo_main::update_engine::install::SystemOps;
use ppo_main::update_engine::js_value::{json_stringify, JsValue};
use ppo_main::update_engine::rules::{CodedError, DownloadProgress};
use ppo_main::update_engine::{AutoUpdater, EngineApp, EngineEnv, EngineListener};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The launcher the update comes to: the Electron launcher's last version.
const RUNNING_VERSION: &str = "0.2.48";

#[derive(Default)]
struct Record {
    logs: Mutex<Vec<String>>,
    events: Mutex<Vec<String>>,
    requests: Mutex<Vec<String>>,
}

fn serve(listener: TcpListener, files: Vec<(String, Vec<u8>)>, record: Arc<Record>) {
    std::thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let (files, record) = (files.clone(), record.clone());
            std::thread::spawn(move || answer(socket, &files, &record));
        }
    });
}

fn answer(mut socket: TcpStream, files: &[(String, Vec<u8>)], record: &Record) {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 65536];
    loop {
        match socket.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&chunk[..n]),
        }
        while let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
            buffer.drain(..end + 4);
            let target = head.split("\r\n").next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
            record.requests.lock().unwrap().push(head.split("\r\n").next().unwrap_or("").to_string());
            let path = target.split('?').next().unwrap_or("");
            let found = files.iter().find(|(name, _)| path == format!("/updates/launcher/{name}"));
            let (status, body): (&str, &[u8]) = match found {
                Some((_, bytes)) => ("200 OK", bytes),
                None => ("404 Not Found", b"no such file"),
            };
            let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n", body.len());
            if socket.write_all(head.as_bytes()).is_err() || socket.write_all(body).is_err() {
                return;
            }
        }
    }
}

struct App;
impl EngineApp for App {
    fn before_quit_for_update(&self) {}
    fn quit(&self) {}
    fn show_notification(&self, _: &str, _: &str) {}
}

fn to_json(v: &JsValue) -> String {
    json_stringify(v, "", &|_, _| None).unwrap_or_default()
}

struct Listener(Arc<Record>);
impl EngineListener for Listener {
    fn checking_for_update(&self) {
        self.0.events.lock().unwrap().push("checking-for-update".into());
    }
    fn update_available(&self, info: &JsValue) {
        self.0.events.lock().unwrap().push(format!("update-available {}", to_json(info)));
    }
    fn update_not_available(&self, info: &JsValue) {
        self.0.events.lock().unwrap().push(format!("update-not-available {}", to_json(info)));
    }
    fn download_progress(&self, _: &DownloadProgress) {}
    fn update_downloaded(&self, info: &JsValue) {
        self.0.events.lock().unwrap().push(format!("update-downloaded {}", to_json(info)));
    }
    fn update_cancelled(&self, info: &JsValue) {
        self.0.events.lock().unwrap().push(format!("update-cancelled {}", to_json(info)));
    }
    fn error(&self, e: &CodedError, message: &str) {
        self.0.events.lock().unwrap().push(format!("error {} {:?}: {message}", e.name, e.code));
    }
    fn appimage_filename_updated(&self, _: &str) {}
}

fn logger(record: &Arc<Record>) -> UpdaterLog {
    let at = |level: &'static str| {
        let record = record.clone();
        Arc::new(move |m: &str| record.logs.lock().unwrap().push(format!("[{level}] {m}"))) as Arc<dyn Fn(&str) + Send + Sync>
    };
    UpdaterLog { debug: at("debug"), info: at("info"), warn: at("warn"), error: at("error") }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64
}

fn random_bytes(n: usize) -> Vec<u8> {
    let mut x = now_ms() as u64 ^ (std::process::id() as u64) << 20 | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

struct Outcome {
    record: Arc<Record>,
    downloaded: Result<Vec<String>, CodedError>,
    pending: PathBuf,
}

/// One launcher of RUNNING_VERSION, packaged, with `app_update_yml` as its resources\app-update.yml,
/// checking the feed at `feed` and downloading what it offers (electron-updater's autoDownload).
async fn update_once(scratch: &Path, name: &str, app_update_yml: &str, resources: &Path, feed: String) -> Outcome {
    let dir = scratch.join(name);
    // (what a run that failed left)
    let _ = std::fs::remove_dir_all(&dir);
    let user_data = dir.join("userData");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&user_data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    let config = dir.join("app-update.yml");
    std::fs::write(&config, app_update_yml).unwrap();
    let record = Arc::new(Record::default());
    let env = EngineEnv {
        platform: "win32".into(),
        arch: "x64".into(),
        version: RUNNING_VERSION.into(),
        app_name: "Brawl Online".into(),
        is_packaged: true,
        user_data: user_data.to_string_lossy().into_owned(),
        base_cache_path: cache.to_string_lossy().into_owned(),
        app_update_config_path: config.to_string_lossy().into_owned(),
        resources_path: resources.to_string_lossy().into_owned(),
        os_release: "10.0.22631".into(),
        accept_language: "en-US".into(),
        now: Arc::new(now_ms),
        random_bytes: Arc::new(random_bytes),
        log: logger(&record),
    };
    // `None`: the real signature check (update_signature.rs, PowerShell's Get-AuthenticodeSignature).
    let updater = AutoUpdater::new(env, Arc::new(App), Arc::new(SystemOps), None);
    updater.set_listener(Arc::new(Listener(record.clone())));
    updater.configure(EngineConfig {
        auto_install_on_app_quit: false,
        auto_download: true,
        disable_web_installer: true,
        disable_differential_download: true,
        feed_url: feed,
        force_dev_update_config: false,
    });
    let check = updater.check().await.expect("the check").expect("an answer (the engine runs packaged)");
    assert!(check.is_update_available, "the feed's version is newer than {RUNNING_VERSION}");
    let downloaded = check.download.expect("autoDownload starts the download").1.await;
    let _ = updater.close_connections().await;
    Outcome { record, downloaded, pending: cache.join("brawl-online-launcher-updater").join("pending") }
}

fn show(name: &str, o: &Outcome) {
    println!("== {name}");
    for line in o.record.events.lock().unwrap().iter() {
        println!("event: {line}");
    }
    for line in o.record.logs.lock().unwrap().iter() {
        println!("log: {line}");
    }
    println!("downloaded: {:?}", o.downloaded.as_ref().map_err(|e| format!("{}: {}", e.name, e.message)));
    if let Ok(entries) = std::fs::read_dir(&o.pending) {
        for entry in entries.flatten() {
            println!("pending: {} ({} bytes)", entry.file_name().to_string_lossy(), entry.metadata().map(|m| m.len()).unwrap_or(0));
        }
    }
}

#[test]
#[ignore = "needs a package made by packaging/win/package.mjs (PPO_PACKAGE_OUT) and PPO_PACKAGE_SCRATCH"]
fn the_electron_launchers_updater_takes_the_tauri_installer_from_the_feed() {
    // The engine reaches the feed over TCP (Electron's net, which has no socketPath): run again only when
    // connections of this computer to itself did not get through while it ran (ppo_common::testing::loopback).
    ppo_common::testing::loopback::again_when_held_up_blocking("the_electron_launchers_updater_takes_the_tauri_installer_from_the_feed", the_updater_takes_it_once);
}

fn the_updater_takes_it_once() {
    let out = PathBuf::from(std::env::var("PPO_PACKAGE_OUT").expect("PPO_PACKAGE_OUT"));
    let scratch = PathBuf::from(std::env::var("PPO_PACKAGE_SCRATCH").expect("PPO_PACKAGE_SCRATCH"));
    let latest = std::fs::read(out.join("latest.yml")).expect("latest.yml");
    let latest_text = String::from_utf8(latest.clone()).unwrap();
    let installer_name = latest_text.lines().find_map(|l| l.strip_prefix("path: ")).expect("latest.yml's path").trim().to_string();
    let installer = std::fs::read(out.join(&installer_name)).expect("the installer");
    let resources = out.join("win-unpacked").join("resources");
    let built_yml = std::fs::read_to_string(resources.join("app-update.yml")).expect("the package's app-update.yml");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let feed = format!("http://127.0.0.1:{port}/updates/launcher");
    let served = Arc::new(Record::default());
    serve(listener, vec![("latest.yml".into(), latest), (installer_name.clone(), installer.clone())], served.clone());

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(600), async {
            // 1. The package's own app-update.yml (unsigned build: no publisherName).
            let unsigned = update_once(&scratch, "as-built", &built_yml, &resources, feed.clone()).await;
            show("app-update.yml as built", &unsigned);
            let files = unsigned.downloaded.as_ref().expect("the download and its checks pass");
            assert_eq!(std::fs::read(&files[0]).unwrap(), installer, "the pending installer is the served one");
            assert!(!built_yml.contains("publisherName"), "an unsigned build names no publisher, so the signature check is skipped");

            // 2. The installed Electron launcher's app-update.yml (signed: its publisher named). The
            // installer here is unsigned, so the check must refuse it as electron-updater does.
            let signed_yml = format!("{built_yml}publisherName:\n  - Sarah Ohlin\n");
            let signed = update_once(&scratch, "as-installed", &signed_yml, &resources, feed.clone()).await;
            show("app-update.yml with publisherName", &signed);
            let error = signed.downloaded.as_ref().expect_err("an unsigned installer is refused when a publisher is named");
            assert!(error.message.contains("not signed by the application owner"), "{}", error.message);
            assert!(!signed.pending.join(&installer_name).exists(), "a refused installer is not left as the pending update");
        })
        .await
        .expect("done within 10 minutes");
    });
    for line in served.requests.lock().unwrap().iter() {
        println!("served: {line}");
    }
}
