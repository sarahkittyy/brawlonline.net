//! The manager's fingerprint of what game switch snapshots are made from (DolphinManager::snapshot_fingerprint): the
//! makers set the games up again only when it changes (board card, 2026-12-15). Not a port: the Electron launcher sets
//! them up on every look.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions};
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_dolphin_mods::types::ModBuild;
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Host;

impl DolphinHost for Host {
    fn env(&self, _name: &str) -> Option<String> {
        None
    }

    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

fn write(file: &str, text: &str) {
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_fingerprint_changes_with_what_goes_into_a_snapshot_and_only_then() {
    let tmp = tempfile::Builder::new().prefix("snapshot-fingerprint-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let m = DolphinManager::new(settings.clone(), app, Arc::new(Host));
    let user = m.get_installation(DolphinLaunchType::Netplay).user_folder().to_owned();
    let ini = join(&[&user, "Config", "Dolphin.ini"]);
    write(&ini, "[Core]\nCPUCore = 1\n[Online]\nDelay = 4\n");
    let save = join(&[&user, "Wii", "title", "00010000", "52534245", "data"]);
    write(&join(&[&save, "autosv0.bin"]), "save");
    let card = join(&[&dir, "games", "cobalt", "sd.raw"]);
    write(&card, "card");
    let builds: Arc<Mutex<Vec<ModBuild>>> = Arc::new(Mutex::new(Vec::new()));
    {
        let builds = builds.clone();
        m.set_mod_builds(Some(Arc::new(move || builds.lock().unwrap().clone())));
    }

    let mut was = m.snapshot_fingerprint().await.expect("a fingerprint");
    assert_eq!(m.snapshot_fingerprint().await.as_deref(), Some(was.as_str()), "nothing changed");

    let mut changed = |what: &str, same: bool, now: Option<String>| {
        let now = now.expect("a fingerprint");
        assert_eq!(now == was, same, "{what}");
        was = now;
    };

    write(&ini, "[Core]\nCPUCore = 1\n[Online]\nDelay = 6\n");
    changed("a setting no snapshot holds", true, m.snapshot_fingerprint().await);
    write(&ini, "[Core]\nCPUCore = 4\n[Online]\nDelay = 6\n");
    changed("a setting a snapshot holds", false, m.snapshot_fingerprint().await);

    write(&join(&[&save, "autosv1.bin"]), "save");
    changed("a save file added", false, m.snapshot_fingerprint().await);
    write(&join(&[&save, "autosv1.bin"]), "saved again");
    changed("a save file written", false, m.snapshot_fingerprint().await);

    write(&join(&[&user, "Wii", "sd.raw"]), "P+ card");
    changed("Project+'s card", false, m.snapshot_fingerprint().await);

    builds.lock().unwrap().push(ModBuild { id: "cobalt".into(), name: "Cobalt".into(), sd_path: Some(card.clone()), ..ModBuild::default() });
    changed("a game added", false, m.snapshot_fingerprint().await);
    write(&card, "card, written");
    changed("its card written", false, m.snapshot_fingerprint().await);

    let _ = settings.update_setting("isoPath", join(&[&dir, "brawl.iso"])).await;
    changed("a setting of the launcher", false, m.snapshot_fingerprint().await);
    changed("nothing more", true, m.snapshot_fingerprint().await);
}
