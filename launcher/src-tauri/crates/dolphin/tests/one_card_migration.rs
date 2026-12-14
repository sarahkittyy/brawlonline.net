//! one_card_migration.test.ts: the start's move to one SD card per game (DolphinManager.startCardMigration,
//! mods/one_card.ts) on real folders and real FAT cards: the copies an older launcher made (installPluginOnSdCard)
//! take their game's card's place, or go.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};
use ppo_common::node_path::{dirname, join};
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions};
use ppo_dolphin_install::sd_card::{install_plugin_on_sd_card, sha256, PluginBinary, SdFile, SdFileHash, SdInstallOptions};
use ppo_dolphin_install::sd_card_in_place::{prepare_card_in_place, read_in_place_state, InPlaceOptions};
use ppo_emissary::emissary::{EmissaryOptions, EmissaryRecomp};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::sync::Arc;

struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

const PLUGIN: &str = "/Cobalt/pf/plugins/PPOnline.rel";
const MENU: &str = "/Cobalt/pf/menu3/data.cmnu";

fn plugin() -> PluginBinary {
    PluginBinary { data: pattern(5000, 2), sha256: sha256(&pattern(5000, 2)), source: "PPOnline.rel".into() }
}

fn menu() -> Vec<u8> {
    pattern(3000, 1)
}

fn fixed_menu() -> Vec<u8> {
    pattern(2900, 3)
}

fn read_on_card(image: &str, sd_path: &str) -> Option<Vec<u8>> {
    let mut fat = FatImage::open(image).unwrap();
    let out = if fat.exists(sd_path).unwrap() { Some(fat.read_file(sd_path).unwrap()) } else { None };
    fat.close().unwrap();
    out
}

fn make_card(file: &str, files: &[(&str, Vec<u8>)]) {
    std::fs::create_dir_all(dirname(file)).unwrap();
    make_empty_fat32_image(file, EmptyFat32 { clusters: 70000, ..EmptyFat32::default() }).unwrap();
    let mut vol = Fat32Volume::open_with(file, true).unwrap();
    for (sd_path, data) in files {
        vol.write_file(sd_path, data).unwrap();
    }
    vol.close().unwrap();
}

/// An older launcher's copy of `card` (`<netplay>/pponline-sd-<id>`), as it made them.
async fn old_copy(netplay: &str, id: &str, card: &str, files: Vec<SdFile>) -> String {
    let output_dir = join(&[netplay, &format!("pponline-sd-{id}")]);
    let plugin = plugin();
    install_plugin_on_sd_card(SdInstallOptions { sd_path: Some(PLUGIN), files: &files, ..SdInstallOptions::new(card, &output_dir, &plugin) })
        .await
        .unwrap();
    join(&[&output_dir, "sd.raw"])
}

struct Case {
    _tmp: tempfile::TempDir,
    dir: String,
    netplay: String,
    manager: DolphinManager,
}

fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("one-card-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host));
    let netplay = manager.netplay_folder();
    Case { _tmp: tmp, dir, netplay, manager }
}

fn json(file: &str) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

fn copy_dirs(netplay: &str) -> Vec<String> {
    std::fs::read_dir(netplay)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|d| d.starts_with("pponline-sd"))
        .collect()
}

#[cfg(windows)]
fn ino(file: &str) -> u64 {
    // (Node's `ino` on Windows is the file index; two names of one file have the same.)
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let f = std::fs::File::open(file).unwrap();
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    assert_ne!(unsafe { GetFileInformationByHandle(f.as_raw_handle() as _, &mut info) }, 0);
    (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)
}

#[cfg(unix)]
fn ino(file: &str) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(file).unwrap().ino()
}

mod one_sd_card_per_game {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn puts_the_copy_of_a_downloaded_games_card_in_its_place_and_deletes_an_older_releases_copy() {
        let Case { netplay, manager, .. } = &case();
        let card = join(&[netplay, "games", "cobalt-x", "sd.raw"]);
        make_card(&card, &[(MENU, menu())]);
        // Cobalt 1.34's copy, made from the card before 1.35 was written over it.
        let old = old_copy(netplay, "cobalt-1.34", &card, Vec::new()).await;
        let later = std::time::SystemTime::now() + std::time::Duration::from_millis(5000);
        std::fs::File::options().write(true).open(&card).unwrap().set_modified(later).unwrap();
        let copy = old_copy(netplay, "cobalt-1.35", &card, vec![SdFile { sd_path: MENU.into(), data: fixed_menu() }]).await;
        // The game's card written while online, on the copy (a save): kept, since the copy becomes the card.
        let mut vol = Fat32Volume::open_with(&copy, true).unwrap();
        vol.write_file("/Cobalt/save.bin", b"written online").unwrap();
        vol.close().unwrap();
        // EmissaryRecomp's link to the copy it last played on, and to the old one.
        let recomp = join(&[netplay, "emissary-recomp"]);
        for d in ["UserData", "playback/UserData", "snapshot-maker/UserData"] {
            std::fs::create_dir_all(join(&[&recomp, d])).unwrap();
        }
        std::fs::hard_link(&copy, join(&[&recomp, "UserData", "sd.raw"])).unwrap();
        std::fs::hard_link(&old, join(&[&recomp, "playback", "UserData", "sd.raw"])).unwrap();
        let root = recomp.clone();
        manager.set_emissary(Arc::new(move || {
            EmissaryRecomp::new(EmissaryOptions::new(root.clone(), Arc::new(|| None), Arc::new(|| false), Arc::new(String::new)))
        }));

        manager.start_card_migration().await;

        assert_eq!(copy_dirs(netplay), Vec::<String>::new());
        assert_eq!(read_on_card(&card, PLUGIN), Some(plugin().data));
        assert_eq!(read_on_card(&card, MENU), Some(fixed_menu()));
        assert_eq!(read_on_card(&card, "/Cobalt/save.bin"), Some(b"written online".to_vec()));
        // The recomp's link is the card now; its link to the old copy is gone with it.
        assert_eq!(ino(&join(&[&recomp, "UserData", "sd.raw"])), ino(&card));
        assert!(!std::path::Path::new(&join(&[&recomp, "playback", "UserData", "sd.raw"])).exists());
        // The card's own files are kept: Play offline gets the card as it came.
        let written: Vec<String> = read_in_place_state(&card).await.unwrap().written.into_iter().map(|w| w.sd_path).collect();
        assert_eq!(written, vec![PLUGIN.to_owned(), MENU.to_owned()]);
        prepare_card_in_place(InPlaceOptions::new(&card, &[])).await.unwrap();
        assert_eq!(read_on_card(&card, PLUGIN), None);
        assert_eq!(read_on_card(&card, MENU), Some(menu()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_game_that_was_the_players_own_copy_gets_the_copy_as_the_launchers_card_their_files_stay() {
        let Case { dir, netplay, manager, .. } = &case();
        let theirs = join(&[dir, "REX Dolphin", "sd.raw"]);
        let their_launcher = join(&[dir, "REX Dolphin", "REX Launcher.elf"]);
        make_card(&theirs, &[(MENU, menu())]);
        std::fs::write(&their_launcher, "launcher").unwrap();
        let game_dir = join(&[netplay, "games", "rex"]);
        std::fs::create_dir_all(&game_dir).unwrap();
        let record = serde_json::json!({
            "id": "rex",
            "name": "REX",
            "release": "0.5",
            "launcherName": "REX Launcher.elf",
            "complete": true,
            "own": { "launcherPath": their_launcher, "sdPath": theirs },
        });
        std::fs::write(join(&[&game_dir, "installed.json"]), record.to_string()).unwrap();
        let their_bytes = std::fs::read(&theirs).unwrap();
        old_copy(netplay, "rex-0.5", &theirs, Vec::new()).await;

        manager.start_card_migration().await;

        let card = join(&[&game_dir, "sd.raw"]);
        assert_eq!(read_on_card(&card, PLUGIN), Some(plugin().data));
        assert_eq!(std::fs::read_to_string(join(&[&game_dir, "launcher", "REX Launcher.elf"])).unwrap(), "launcher");
        let after = json(&join(&[&game_dir, "installed.json"]));
        assert!(after.get("own").is_none());
        assert_eq!(after["complete"], serde_json::json!(true));
        assert_eq!(std::fs::read(&theirs).unwrap(), their_bytes);
        assert!(!std::path::Path::new(&join(&[netplay, "pponline-sd-rex-0.5"])).exists());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn deletes_the_copy_of_a_card_the_player_added_and_a_game_that_was_their_own_copy_with_none_is_not_whole() {
        let Case { dir, netplay, manager, .. } = &case();
        let theirs = join(&[dir, "Their Cobalt", "sd.raw"]);
        make_card(&theirs, &[(MENU, menu())]);
        old_copy(netplay, "cobalt-1.35", &theirs, Vec::new()).await;
        let game_dir = join(&[netplay, "games", "rex"]);
        std::fs::create_dir_all(&game_dir).unwrap();
        let their_rex = join(&[dir, "REX Dolphin", "sd.raw"]);
        let record = serde_json::json!({ "id": "rex", "release": "0.5", "launcherName": null, "complete": true, "own": { "sdPath": their_rex } });
        std::fs::write(join(&[&game_dir, "installed.json"]), record.to_string()).unwrap();

        manager.start_card_migration().await;

        assert!(!std::path::Path::new(&join(&[netplay, "pponline-sd-cobalt-1.35"])).exists());
        assert!(std::path::Path::new(&theirs).exists());
        let after = json(&join(&[&game_dir, "installed.json"]));
        assert_eq!(after["complete"], serde_json::json!(false));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_games_folder_every_profile_shares_staging_keeps_its_cards_as_they_are_and_each_profile_its_copy() {
        let Case { dir, netplay, manager, .. } = &case();
        let shared = join(&[dir, "staging-shared", "games"]);
        let shared_card = join(&[&shared, "cobalt-x", "sd.raw"]);
        make_card(&shared_card, &[(MENU, menu())]);
        std::fs::create_dir_all(netplay).unwrap();
        make_folder_link(&shared, &join(&[netplay, "games"]));
        let card = join(&[netplay, "games", "cobalt-x", "sd.raw"]);
        let before = std::fs::read(&shared_card).unwrap();
        old_copy(netplay, "cobalt-1.35", &card, vec![SdFile { sd_path: MENU.into(), data: fixed_menu() }]).await;

        manager.start_card_migration().await;

        assert_eq!(std::fs::read(&shared_card).unwrap(), before);
        assert_eq!(read_on_card(&join(&[netplay, "pponline-sd-cobalt-1.35", "sd.raw"]), PLUGIN), Some(plugin().data));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn p_s_copy_takes_the_place_of_p_s_card() {
        let Case { netplay, manager, .. } = &case();
        let card = join(&[netplay, "User", "Wii", "sd.raw"]);
        make_card(&card, &[("/Project+/a.txt", menu())]);
        let plugin = plugin();
        install_plugin_on_sd_card(SdInstallOptions::new(&card, &join(&[netplay, "pponline-sd"]), &plugin)).await.unwrap();

        manager.start_card_migration().await;

        assert!(!std::path::Path::new(&join(&[netplay, "pponline-sd"])).exists());
        assert_eq!(read_on_card(&card, "/Project+/pf/plugins/PPOnline.rel"), Some(plugin.data.clone()));
        assert_eq!(
            read_in_place_state(&card).await.unwrap().written,
            vec![SdFileHash { sd_path: "/Project+/pf/plugins/PPOnline.rel".into(), sha256: plugin.sha256.clone() }]
        );
    }
}

/// `fs.promises.symlink(target, link, "junction")`.
fn make_folder_link(target: &str, link: &str) {
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd").args(["/C", "mklink", "/J", link, target]).output().unwrap().status;
        assert!(status.success());
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link).unwrap();
}
