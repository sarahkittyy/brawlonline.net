//! DolphinManager::remove_project_plus on real folders (the app and the settings file are
//! stand-ins): Settings > Mod Versions' Remove on Project+'s own release.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions, ProjectPlusLook, TestHooks};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::fetch::{Fetch, Request, Response};
use ppo_dolphin_install::remote_zip::crc32;
use ppo_dolphin_install::InstallError;
use ppo_emissary::emissary::{EmissaryOptions, EmissaryRecomp};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// `dialog.showMessageBox` answers the first button; no window.
struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

fn write(p: &str, content: &str) {
    std::fs::create_dir_all(Path::new(p).parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

struct Case {
    _tmp: tempfile::TempDir,
    netplay: String,
    manager: DolphinManager,
}

/// The versions store's fetch as on a PC without a connection: no test reads the hosted index.
struct Offline;

impl Fetch for Offline {
    fn fetch<'a>(&'a self, _request: Request<'a>) -> BoxFuture<'a, Result<Response, InstallError>> {
        async { Err(InstallError::of(ErrorKind::Type, "fetch failed")) }.boxed()
    }
}

fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("remove-project-plus-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host));
    manager.set_test_hooks(TestHooks { pplus_versions_fetch: Some(Arc::new(Offline)), ..TestHooks::default() });
    let netplay = join(&[&dir, "userData", "netplay"]);
    Case { _tmp: tmp, netplay, manager }
}

fn state_of(file: &str) -> &'static str {
    if exists(file) {
        "card here"
    } else {
        "card gone"
    }
}

/// A zip of `files`, stored.
fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut parts, mut central) = (Vec::<u8>::new(), Vec::<u8>::new());
    for (name, data) in files {
        let offset = parts.len() as u32;
        // Method, time and date (zero: stored), the CRC, both sizes, the name's length.
        let mut shared = vec![0u8; 6];
        shared.extend(crc32(data, 0).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((data.len() as u32).to_le_bytes());
        shared.extend((name.len() as u16).to_le_bytes());
        parts.extend(b"PK\x03\x04\x14\0\0\0");
        parts.extend(&shared);
        parts.extend([0u8; 2]);
        parts.extend(name.as_bytes());
        parts.extend(*data);
        central.extend(b"PK\x01\x02\x14\0\x14\0\0\0");
        central.extend(&shared);
        central.extend([0u8; 12]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let mut end = b"PK\x05\x06\0\0\0\0".to_vec();
    end.extend((files.len() as u16).to_le_bytes());
    end.extend((files.len() as u16).to_le_bytes());
    end.extend((central.len() as u32).to_le_bytes());
    end.extend((parts.len() as u32).to_le_bytes());
    end.extend([0u8; 2]);
    parts.extend(central);
    parts.extend(end);
    parts
}

/// A PC whose Project+ release is the one given (`PPO_PPLUS_RELEASE`).
struct HostWithRelease(String);

impl DolphinHost for HostWithRelease {
    fn env(&self, name: &str) -> Option<String> {
        (name == "PPO_PPLUS_RELEASE").then(|| self.0.clone())
    }

    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

mod remove_project_plus {
    use super::*;

    /// Bug report #1094: a replay played after Project+ was removed gets its files again, which the Play button shows.
    /// The button was left at "Extracting Project+ 100%", as only Play, Download and start-up ended the set-up.
    #[tokio::test]
    async fn a_replay_that_gets_the_files_again_ends_the_set_up_the_play_button_shows() {
        for whole in [true, false] {
            let tmp = tempfile::Builder::new().prefix("remove-project-plus-").tempdir().unwrap();
            let dir = tmp.path().to_string_lossy().into_owned();
            let app = AppInfo::for_tests(&dir);
            let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
            let mut files: Vec<(&str, &[u8])> = vec![
                ("user/Wii/sd.raw", b"a card"),
                ("user/Launcher/Project+ Netplay Launcher.dol", b"dol"),
                ("user/Launcher/Project+ Offline Launcher.dol", b"dol"),
            ];
            // Without a save template the release's zip can't be used: the set-up fails.
            if whole {
                files.push(("Sys/NetplaySave/title/data.bin", b"save"));
            }
            let zip = make_zip(&files);
            // The download an earlier start left there: no request is made.
            let kept = join(&[&dir, "userData", "netplay", "pplus", "downloads", "pplus-9.9.9.zip"]);
            std::fs::create_dir_all(Path::new(&kept).parent().unwrap()).unwrap();
            std::fs::write(&kept, &zip).unwrap();
            let sha256 = ppo_dolphin_install::pplus_release::sha256_file(&kept, None).await.unwrap();
            let release = serde_json::json!({ "version": "9.9.9", "url": "http://127.0.0.1:9/none.zip", "size": zip.len(), "sha256": sha256 });
            let manager = DolphinManager::new(settings, app, Arc::new(HostWithRelease(release.to_string())));
            manager.set_test_hooks(TestHooks { pplus_versions_fetch: Some(Arc::new(Offline)), ..TestHooks::default() });
            let events = Arc::new(Mutex::new(Vec::<String>::new()));
            let heard = events.clone();
            let _subscription = manager.subscribe(move |event| {
                let event = serde_json::to_value(event).unwrap();
                heard.lock().unwrap().push(event["type"].as_str().unwrap().to_owned());
            });

            // (The older release itself then fails to come: this PC is offline.)
            assert!(manager.prepare_pplus_release("3.1.5", None, None, None).await.is_err());

            let card = join(&[&dir, "userData", "netplay", "User", "Wii", "sd.raw"]);
            assert_eq!(exists(&card), whole);
            let events = events.lock().unwrap();
            assert_eq!(events.first().map(String::as_str), Some("DOWNLOAD_START"), "{events:?}");
            assert_eq!(events.last().map(String::as_str), Some("DOWNLOAD_COMPLETE"), "{events:?}");
            assert!(!manager.is_busy());
        }
    }

    #[tokio::test]
    async fn deletes_the_card_play_boots_and_what_is_kept_beside_it_keeps_what_the_other_games_need_and_the_look_first() {
        let Case { _tmp, netplay, manager } = case();
        let card = join(&[&netplay, "User", "Wii", "sd.raw"]);
        let netplay_launcher = join(&[&netplay, "User", "Launcher", "Project+ Netplay Launcher.dol"]);
        let save = join(&[&netplay, "pplus", "NetplaySave", "title", "data.bin"]);
        let mod_card = join(&[&netplay, "games", "cobalt-x", "sd.raw"]);
        write(&card, "the player's card");
        // What the launcher kept beside it (sd_card_in_place: the plugin written into the card itself).
        write(&join(&[&format!("{card}.online"), "state.json"]), "{}");
        write(&netplay_launcher, "dol");
        write(&save, "save");
        write(&mod_card, "a mod's card");
        // EmissaryRecomp's links: its play one to P+'s card, its playback one to a mod's card (that one stays).
        let recomp = join(&[&netplay, "emissary-recomp"]);
        std::fs::create_dir_all(join(&[&recomp, "UserData"])).unwrap();
        std::fs::create_dir_all(join(&[&recomp, "playback", "UserData"])).unwrap();
        std::fs::hard_link(&card, join(&[&recomp, "UserData", "sd.raw"])).unwrap();
        std::fs::hard_link(&mod_card, join(&[&recomp, "playback", "UserData", "sd.raw"])).unwrap();
        let root = recomp.clone();
        manager.set_emissary(Arc::new(move || {
            EmissaryRecomp::new(EmissaryOptions::new(root.clone(), Arc::new(|| None), Arc::new(|| false), Arc::new(String::new)))
        }));
        let steps = Arc::new(Mutex::new(Vec::<String>::new()));
        let (kept, refreshed, look_card) = (steps.clone(), steps.clone(), card.clone());
        manager.set_project_plus_look(Some(ProjectPlusLook {
            keep: Arc::new(move |c: String| {
                kept.lock().unwrap().push(format!("keep {}", state_of(&c)));
                async { Ok(()) }.boxed()
            }),
            refresh: Arc::new(move || {
                refreshed.lock().unwrap().push(format!("refresh {}", state_of(&look_card)));
                async { Ok(()) }.boxed()
            }),
        }));

        assert!(!manager.project_plus_removed().await);
        let before = manager.pplus_version_states().await.unwrap();
        assert_eq!(before.current_card_bytes.0, "the player's card".len() as f64);

        manager.remove_project_plus().await.unwrap();

        assert_eq!(*steps.lock().unwrap(), vec!["keep card here".to_owned(), "refresh card gone".to_owned()]);
        assert!(!exists(&card));
        assert!(!exists(&format!("{card}.online")));
        assert!(!exists(&join(&[&recomp, "UserData", "sd.raw"])));
        assert!(exists(&join(&[&recomp, "playback", "UserData", "sd.raw"])));
        // What a mod needs of Project+'s release, and the mods themselves, stay.
        assert!(exists(&netplay_launcher));
        assert!(exists(&save));
        assert!(exists(&mod_card));
        // Start-up no longer gets it; Mod Versions shows it as not here.
        assert!(manager.project_plus_removed().await);
        assert_eq!(manager.pplus_version_states().await.unwrap().current_card_bytes.0, 0.0);
    }

    #[tokio::test]
    async fn removes_the_card_when_keeping_the_look_fails() {
        let Case { _tmp, netplay, manager } = case();
        let card = join(&[&netplay, "User", "Wii", "sd.raw"]);
        write(&card, "the player's card");
        manager.set_project_plus_look(Some(ProjectPlusLook {
            keep: Arc::new(|_| async { Err(InstallError::new("no disc")) }.boxed()),
            refresh: Arc::new(|| async { Ok(()) }.boxed()),
        }));
        manager.remove_project_plus().await.unwrap();
        assert!(!exists(&card));
        assert!(manager.project_plus_removed().await);
    }

    /// Its `rm(card, { force: true })` is libuv's (ppo-common's `node_fs::rm`, proved against Node by
    /// ppo-common's node_fs_calls golden): a read-only card is deleted, and a card another program
    /// holds open shared for delete is left pending, its name taken until that program closes it
    /// (Rust's delete freed the name at once).
    #[cfg(windows)]
    #[tokio::test]
    async fn deletes_a_read_only_card_and_leaves_a_held_one_pending_as_node_does() {
        use std::os::windows::fs::OpenOptionsExt;
        let Case { _tmp, netplay, manager } = case();
        let card = join(&[&netplay, "User", "Wii", "sd.raw"]);
        write(&card, "the player's card");
        let mut permissions = std::fs::metadata(&card).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&card, permissions).unwrap();
        manager.remove_project_plus().await.unwrap();
        assert!(!exists(&card));

        let Case { _tmp, netplay, manager } = case();
        let card = join(&[&netplay, "User", "Wii", "sd.raw"]);
        write(&card, "the player's card");
        // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&card).unwrap();
        manager.remove_project_plus().await.unwrap();
        assert!(manager.project_plus_removed().await);
        // Pending: a new file of that name can't be made while the other program has it open.
        assert!(std::fs::write(&card, "new").is_err());
        drop(held);
        assert!(!exists(&card));
        std::fs::write(&card, "new").unwrap();
    }
}
