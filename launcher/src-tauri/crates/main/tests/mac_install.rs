//! The macOS install step (update_engine/mac.rs) with real bundles, codesign, ditto and the
//! installer script, in a temporary folder. Ad-hoc signatures only (a test has no Developer ID): an
//! ad-hoc bundle's designated requirement is its own code hash, so the same bundle is accepted and
//! any other refused, which is what is checked. The update over a Developer ID build is checked by
//! hand on the Mac (packaging/mac/README.md).
#![cfg(target_os = "macos")]

use ppo_main::update_engine::install::{InstallOps, SystemOps};
use ppo_main::update_engine::mac;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("ppo-mac-install-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // The real path (/private/var...), as codesign and the script see it.
    Scratch(dir.canonicalize().unwrap())
}

fn run(cmd: &str, args: &[&str]) {
    let out = Command::new(cmd).args(args).output().unwrap();
    assert!(out.status.success(), "{cmd} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A bundle whose program is a copy of /bin/echo, its Info.plist naming `marker`, signed ad hoc.
fn bundle(at: &Path, marker: &str) -> PathBuf {
    let app = at.join("Brawl Online.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
    std::fs::copy("/bin/echo", app.join("Contents/MacOS/Brawl Online")).unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Brawl Online</string><key>CFBundleIdentifier</key><string>net.brawlonline.launcher.test</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>{marker}</string></dict></plist>\n"
        ),
    )
    .unwrap();
    std::fs::write(app.join("Contents/Resources/marker"), marker).unwrap();
    run("/usr/bin/codesign", &["--force", "--sign", "-", app.to_str().unwrap()]);
    app
}

fn zip_of(app: &Path, zip: &Path) {
    run("/usr/bin/ditto", &["-c", "-k", "--keepParent", app.to_str().unwrap(), zip.to_str().unwrap()]);
}

#[test]
fn the_running_apps_own_bundle_is_staged_and_another_signature_is_refused() {
    let dir = scratch("stage");
    let installed = bundle(&dir.0.join("Applications"), "1");
    let cache = dir.0.join("cache");
    // The same bundle: its requirement (its own hash) is met.
    zip_of(&installed, &dir.0.join("same.zip"));
    let staged = mac::stage(&dir.0.join("same.zip"), &cache, &installed).unwrap();
    assert_eq!(staged.target, installed);
    assert!(staged.app.starts_with(cache.join("installing")), "{}", staged.app.display());
    assert_eq!(std::fs::read_to_string(staged.app.join("Contents/Resources/marker")).unwrap(), "1");
    // Another bundle (another hash): refused, as Squirrel.Mac refuses an update another key signed.
    let other = bundle(&dir.0.join("build"), "2");
    zip_of(&other, &dir.0.join("other.zip"));
    let err = mac::stage(&dir.0.join("other.zip"), &cache, &installed).unwrap_err();
    assert!(err.message.contains("did not pass validation"), "{}", err.message);
    // Not a bundle at all.
    std::fs::write(dir.0.join("empty.txt"), "x").unwrap();
    run("/usr/bin/ditto", &["-c", "-k", dir.0.join("empty.txt").to_str().unwrap(), dir.0.join("empty.zip").to_str().unwrap()]);
    let err = mac::stage(&dir.0.join("empty.zip"), &cache, &installed).unwrap_err();
    assert!(err.message.contains("Could not find an application bundle"), "{}", err.message);
    // An unsigned running app has no requirement to check against.
    let unsigned = dir.0.join("unsigned/Brawl Online.app");
    std::fs::create_dir_all(unsigned.join("Contents/MacOS")).unwrap();
    std::fs::write(unsigned.join("Contents/MacOS/Brawl Online"), "#!/bin/sh\n").unwrap();
    let err = mac::stage(&dir.0.join("same.zip"), &cache, &unsigned).unwrap_err();
    assert!(err.message.starts_with("Could not get code signature for running application"), "{}", err.message);
}

/// The launcher's own spawn (tokio's process reactor, as in the running app) of the installer.
fn spawn_sh(args: &[String]) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _in = rt.enter();
    SystemOps.spawn_detached("/bin/sh", args, None).unwrap();
}

fn wait_for(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "waited a minute for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn the_installer_waits_for_the_process_then_swaps_the_bundle() {
    let dir = scratch("swap");
    let installed = bundle(&dir.0.join("Applications"), "1");
    let update = bundle(&dir.0.join("cache/installing/update.1"), "2");
    let staged = mac::Staged { app: update.clone(), target: installed.clone() };
    // A process that stands for the launcher: the installer must wait for its end.
    let mut launcher = Command::new("/bin/sleep").arg("2").spawn().unwrap();
    let log = dir.0.join("install.log");
    let args = mac::install_args(launcher.id(), &staged, false, &log);
    spawn_sh(&args);
    std::thread::sleep(Duration::from_millis(800));
    // Still the old app while the "launcher" runs.
    assert_eq!(std::fs::read_to_string(installed.join("Contents/Resources/marker")).unwrap(), "1");
    launcher.wait().unwrap();
    wait_for("the install", || std::fs::read_to_string(&log).is_ok_and(|t| t.contains("installed ")));
    assert_eq!(std::fs::read_to_string(installed.join("Contents/Resources/marker")).unwrap(), "2");
    assert!(!update.exists());
    // Nothing left beside it.
    let left: Vec<String> = std::fs::read_dir(dir.0.join("Applications")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, ["Brawl Online.app"]);
    // Still a valid bundle.
    run("/usr/bin/codesign", &["--verify", "--deep", "--strict", installed.to_str().unwrap()]);
}

#[test]
fn an_update_that_cannot_be_moved_in_puts_the_old_app_back() {
    let dir = scratch("back");
    let installed = bundle(&dir.0.join("Applications"), "1");
    let staged = mac::Staged { app: dir.0.join("missing/Brawl Online.app"), target: installed.clone() };
    let log = dir.0.join("install.log");
    // A process that has already ended.
    let mut ended = Command::new("/usr/bin/true").spawn().unwrap();
    ended.wait().unwrap();
    spawn_sh(&mac::install_args(ended.id(), &staged, false, &log));
    wait_for("the failed install", || std::fs::read_to_string(&log).is_ok_and(|t| t.contains("put back")));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(std::fs::read_to_string(installed.join("Contents/Resources/marker")).unwrap(), "1");
}

#[test]
fn an_app_in_a_folder_that_cannot_be_written_is_refused() {
    let dir = scratch("readonly");
    let installed = bundle(&dir.0.join("Applications"), "1");
    run("/bin/chmod", &["a-w", dir.0.join("Applications").to_str().unwrap()]);
    let err = mac::check_target(&installed).unwrap_err();
    run("/bin/chmod", &["u+w", dir.0.join("Applications").to_str().unwrap()]);
    assert!(err.message.contains("cannot be written to"), "{}", err.message);
    mac::check_target(&installed).unwrap();
}
