//! move_main_folder.test.ts: DolphinManager.moveMainFolder on real folders (Electron is a stand-in;
//! the settings are the real SettingsManager on the case's own userData).

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::{join, relative};
use ppo_core::AppInfo;
use ppo_dolphin::manager::{
    DolphinHost, DolphinManager, MainFolderGameFiles, MainFolderMoveResult, MainFolderReplays, MessageBoxOptions, TestHooks,
};
use ppo_dolphin_install::main_folder::FolderMove;
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// `dialog.showMessageBox` answers the first button; no window.
struct Host;

impl DolphinHost for Host {
    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

struct Case {
    _tmp: tempfile::TempDir,
    dir: String,
    manager: DolphinManager,
    rebased: Arc<Mutex<Vec<FolderMove>>>,
}

impl Case {
    fn settings(&self) -> ppo_settings::SettingsSchema {
        self.manager.settings().get().settings
    }
}

fn write(p: &str, content: &str) {
    std::fs::create_dir_all(Path::new(p).parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

fn case() -> Case {
    let tmp = tempfile::Builder::new().prefix("move-main-folder-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let manager = DolphinManager::new(settings, app, Arc::new(Host));
    manager.set_test_hooks(TestHooks {
        bundled_dolphin_ready: Some(Arc::new(|| async {}.boxed())),
        install_dolphin: Some(Arc::new(|_| async { Ok(()) }.boxed())),
        ..TestHooks::default()
    });
    let rebased = Arc::new(Mutex::new(Vec::new()));
    let told = rebased.clone();
    manager.set_replay_path_rebaser(Arc::new(move |folder_move| {
        told.lock().unwrap().push(folder_move);
        async { Ok(()) }.boxed()
    }));
    Case { _tmp: tmp, dir, manager, rebased }
}

struct Layout {
    netplay: String,
    replays: String,
    replay: String,
}

/// The game files where the launcher leaves them, and replays with a clip and a spectated game.
async fn legacy_layout(case: &Case) -> Layout {
    let netplay = join(&[&case.dir, "userData", "netplay"]);
    write(&join(&[&netplay, "User", "Config", "Dolphin.ini"]), "[General]\n");
    write(&join(&[&netplay, "User", "Wii", "sd.raw"]), "card");
    write(&join(&[&netplay, "pplus", "pplus.json"]), "{}");
    write(&join(&[&netplay, "Dolphin.exe"]), "exe");
    write(
        &join(&[&netplay, "dolphin.json"]),
        &json!({ "version": "1", "executable": "Dolphin.exe", "entries": ["Dolphin.exe"], "files": 1, "size": 3 }).to_string(),
    );
    let replays = case.settings().root_slp_path;
    let _ = std::fs::remove_dir_all(&replays);
    let replay = join(&[&replays, "2026-10", "Game_1.brep"]);
    write(&replay, "replay");
    write(&join(&[&replays, "Highlights", "combo.mp4"]), "video");
    write(&join(&[&replays, "Spectated", "s.brep"]), "spectated");
    case.manager.settings().update_setting("favoriteHighlights", vec![format!("{replay}|combo|10")]).await.unwrap();
    Layout { netplay, replays, replay }
}

mod move_main_folder {
    use super::*;

    #[tokio::test]
    async fn moves_the_game_files_and_the_launchers_replay_folder_into_the_chosen_folder() {
        let case = case();
        let Layout { netplay, replays, replay } = legacy_layout(&case).await;
        let picked = join(&[&case.dir, "D", "Brawl"]);

        let result = case.manager.move_main_folder(&picked).await.unwrap();

        assert_eq!(
            result,
            Some(MainFolderMoveResult {
                folder: picked.clone(),
                game_files: MainFolderGameFiles::Moved,
                replays: MainFolderReplays::Moved,
                replays_error: None,
                left_behind: vec![],
            })
        );
        let game_files = join(&[&picked, "Game Files"]);
        let new_replays = join(&[&picked, "Replays"]);
        assert!(exists(&join(&[&game_files, "User", "Wii", "sd.raw"])));
        assert!(exists(&join(&[&game_files, "pplus", "pplus.json"])));
        assert!(!exists(&join(&[&netplay, "User"])));
        assert!(exists(&join(&[&new_replays, "2026-10", "Game_1.brep"])));
        assert!(exists(&join(&[&new_replays, "Highlights", "combo.mp4"])));
        assert!(exists(&join(&[&new_replays, "Spectated", "s.brep"])));
        assert!(!exists(&replays));
        let settings = case.settings();
        assert_eq!(settings.main_folder.as_deref(), Some(picked.as_str()));
        assert_eq!(settings.game_files_folder.as_deref(), Some(game_files.as_str()));
        assert_eq!(settings.root_slp_path, new_replays);
        assert_eq!(settings.clips_folder, None);
        assert_eq!(settings.favorite_highlights, vec![format!("{}|combo|10", join(&[&new_replays, &relative(&replays, &replay)]))]);
        assert_eq!(
            *case.rebased.lock().unwrap(),
            vec![FolderMove { from: netplay, to: game_files }, FolderMove { from: replays, to: new_replays }]
        );
    }

    #[tokio::test]
    async fn makes_a_brawl_online_folder_inside_a_folder_that_has_other_things() {
        let case = case();
        legacy_layout(&case).await;
        write(&join(&[&case.dir, "Games", "other.txt"]), "x");

        let result = case.manager.move_main_folder(&join(&[&case.dir, "Games"])).await.unwrap();

        assert_eq!(result.map(|r| r.folder), Some(join(&[&case.dir, "Games", "Brawl Online"])));
        assert!(exists(&join(&[&case.dir, "Games", "other.txt"])));
        assert!(exists(&join(&[&case.dir, "Games", "Brawl Online", "Game Files", "User"])));
    }

    #[tokio::test]
    async fn leaves_a_replay_folder_the_player_chose_where_it_is() {
        let case = case();
        legacy_layout(&case).await;
        let mine = join(&[&case.dir, "My Replays"]);
        write(&join(&[&mine, "a.brep"]), "x");
        case.manager.settings().update_setting("rootSlpPath", &mine).await.unwrap();
        let picked = join(&[&case.dir, "D", "Brawl"]);

        let result = case.manager.move_main_folder(&picked).await.unwrap().unwrap();

        assert_eq!((result.game_files, result.replays), (MainFolderGameFiles::Moved, MainFolderReplays::Kept));
        assert_eq!(case.settings().root_slp_path, mine);
        assert!(exists(&join(&[&mine, "a.brep"])));
        assert!(!exists(&join(&[&picked, "Replays"])));
    }

    #[tokio::test]
    async fn moves_everything_again_from_one_brawl_online_folder_to_another() {
        let case = case();
        legacy_layout(&case).await;
        let first = join(&[&case.dir, "first"]);
        let second = join(&[&case.dir, "second"]);
        case.manager.move_main_folder(&first).await.unwrap();

        let result = case.manager.move_main_folder(&second).await.unwrap().unwrap();

        assert_eq!(
            (result.folder.as_str(), result.game_files, result.replays),
            (second.as_str(), MainFolderGameFiles::Moved, MainFolderReplays::Moved)
        );
        assert!(exists(&join(&[&second, "Game Files", "User", "Wii", "sd.raw"])));
        assert!(exists(&join(&[&second, "Replays", "2026-10", "Game_1.brep"])));
        assert!(!exists(&first));
        assert_eq!(case.settings().root_slp_path, join(&[&second, "Replays"]));
        let err = case.manager.move_main_folder(&second).await.unwrap_err();
        assert!(err.message.contains("already in"), "{}", err.message);
    }

    #[tokio::test]
    async fn moves_nothing_when_a_part_of_it_cant_go_there() {
        let case = case();
        let Layout { netplay, replays, .. } = legacy_layout(&case).await;
        let picked = join(&[&case.dir, "D", "Brawl"]);
        write(&join(&[&picked, "Replays", "someone else's.brep"]), "x");

        let err = case.manager.move_main_folder(&picked).await.unwrap_err();
        assert!(err.message.contains("not empty"), "{}", err.message);

        assert!(exists(&join(&[&netplay, "User", "Wii", "sd.raw"])));
        assert!(exists(&join(&[&replays, "2026-10", "Game_1.brep"])));
        assert_eq!(case.settings().main_folder, None);
        assert_eq!(case.settings().game_files_folder, None);
    }

    #[tokio::test]
    async fn refuses_a_folder_inside_the_replay_folder() {
        let case = case();
        let Layout { netplay, replays, .. } = legacy_layout(&case).await;

        let err = case.manager.move_main_folder(&join(&[&replays, "BO"])).await.unwrap_err();
        assert!(err.message.contains("your replays are there"), "{}", err.message);

        assert!(exists(&join(&[&netplay, "User"])));
    }
}
