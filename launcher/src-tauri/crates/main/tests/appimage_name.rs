//! appimage_name.test.ts's cases against `keep_appimage_name`: the downloaded AppImage takes the
//! running one's name before electron-updater's install step, so the update replaces that file.

use ppo_dolphin_base::node_path;
use ppo_main::update_engine::install::{self, keep_appimage_name};
use std::path::Path;
use std::sync::Mutex;

/// AppImageUpdater.doInstall, as far as the name goes (the test's FakeUpdater): the running file is
/// replaced in place when the downloaded one has its name or its name holds no version, else the
/// new file goes next to it under the downloaded file's name.
fn fake_do_install(app_image: &str, from: &str, installed: &Mutex<Vec<String>>) -> bool {
    let destination = install::appimage_destination(app_image, from);
    let destination = if destination == app_image {
        destination
    } else {
        node_path::join(&[&node_path::dirname(app_image), &node_path::basename(from)])
    };
    std::fs::remove_file(app_image).unwrap();
    std::fs::write(&destination, std::fs::read(from).unwrap()).unwrap();
    std::fs::remove_file(from).unwrap();
    installed.lock().unwrap().push(destination);
    true
}

struct Dirs {
    dir: std::path::PathBuf,
    apps: String,
    pending: String,
}

impl Dirs {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("appimage-name-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let apps = dir.join("Applications");
        let pending = dir.join("pending");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&pending).unwrap();
        Dirs { apps: apps.to_string_lossy().into_owned(), pending: pending.to_string_lossy().into_owned(), dir }
    }
}

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn env_of(running: &str) -> Vec<(String, String)> {
    vec![("APPIMAGE".to_string(), running.to_string())]
}

#[test]
fn replaces_a_versioned_app_image_under_its_own_name() {
    let d = Dirs::new("versioned");
    let running = node_path::join(&[&d.apps, "Brawl-Online-0.2.3-x86_64.AppImage"]);
    let downloaded = node_path::join(&[&d.pending, "Brawl-Online-0.2.5-x86_64.AppImage"]);
    std::fs::write(&running, "old").unwrap();
    std::fs::write(&downloaded, "new").unwrap();
    let installed = Mutex::new(Vec::new());
    let answer = keep_appimage_name(&install::SystemOps, &|_| {}, Some(&downloaded), &env_of(&running), |path| fake_do_install(&running, path.unwrap(), &installed));
    assert!(answer);
    assert_eq!(*installed.lock().unwrap(), vec![running.clone()]);
    assert_eq!(std::fs::read_to_string(&running).unwrap(), "new");
    assert!(!Path::new(&node_path::join(&[&d.apps, "Brawl-Online-0.2.5-x86_64.AppImage"])).exists());
}

#[test]
fn leaves_a_name_without_a_version_as_electron_updater_does() {
    let d = Dirs::new("unversioned");
    let running = node_path::join(&[&d.apps, "BrawlOnline.AppImage"]);
    let downloaded = node_path::join(&[&d.pending, "Brawl-Online-0.2.5-x86_64.AppImage"]);
    std::fs::write(&running, "old").unwrap();
    std::fs::write(&downloaded, "new").unwrap();
    let installed = Mutex::new(Vec::new());
    keep_appimage_name(&install::SystemOps, &|_| {}, Some(&downloaded), &env_of(&running), |path| fake_do_install(&running, path.unwrap(), &installed));
    assert_eq!(*installed.lock().unwrap(), vec![running.clone()]);
    assert_eq!(std::fs::read_to_string(&running).unwrap(), "new");
}

#[test]
fn installs_as_before_when_the_download_cannot_be_renamed() {
    let d = Dirs::new("missing");
    let running = node_path::join(&[&d.apps, "Brawl-Online-0.2.3-x86_64.AppImage"]);
    let missing = node_path::join(&[&d.pending, "Brawl-Online-0.2.5-x86_64.AppImage"]);
    std::fs::write(&running, "old").unwrap();
    let calls = Mutex::new(Vec::new());
    let answer = keep_appimage_name(&install::SystemOps, &|_| {}, Some(&missing), &env_of(&running), |path| {
        calls.lock().unwrap().push(path.map(String::from));
        false
    });
    assert!(!answer);
    // Called once, with the download's own path.
    assert_eq!(*calls.lock().unwrap(), vec![Some(missing.clone())]);
}

#[test]
fn does_nothing_outside_an_app_image() {
    let d = Dirs::new("outside");
    let downloaded = node_path::join(&[&d.pending, "Brawl-Online-0.2.5-x86_64.AppImage"]);
    std::fs::write(&downloaded, "new").unwrap();
    let calls = Mutex::new(0);
    keep_appimage_name(&install::SystemOps, &|_| {}, Some(&downloaded), &[], |_| {
        *calls.lock().unwrap() += 1;
        true
    });
    assert_eq!(*calls.lock().unwrap(), 1);
    assert!(Path::new(&downloaded).exists());
}
