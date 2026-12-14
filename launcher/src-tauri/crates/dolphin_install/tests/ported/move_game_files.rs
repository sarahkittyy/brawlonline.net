//! move_game_files.test.ts

use crate::support::{exists, join, read, read_text, resolve, write, TempDir};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::move_game_files::{
    choose_game_files_target, is_in_install_folder, move_game_files, remove_game_files, GameFilesTarget, GameFilesTargetKind,
    MoveGameFiles, RenameFn,
};
use ppo_dolphin_install::{BoxFuture, InstallError, InstallResult};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

/// The test file's `dir` (beforeEach: a new `case-<n>` folder).
fn case() -> (TempDir, String) {
    let root = TempDir::new("move-game-files-");
    let dir = root.join(&["case-1"]);
    std::fs::create_dir_all(&dir).unwrap();
    (root, dir)
}

/// A netplay folder as the launcher leaves it: the Dolphin build, the User folder, P+'s files, the patched card.
fn make_netplay_folder(netplay: &str) {
    write(&join(&[netplay, "Dolphin.exe"]), "exe");
    write(&join(&[netplay, "Sys", "GameSettings", "x.ini"]), "sys");
    write(
        &join(&[netplay, "dolphin.json"]),
        r#"{"version":"1","executable":"Dolphin.exe","entries":["Dolphin.exe","Sys"],"files":2,"size":6}"#,
    );
    write(&join(&[netplay, "User", "Wii", "sd.raw"]), vec![7u8; 4096]);
    write(&join(&[netplay, "User", "Config", "Dolphin.ini"]), "[General]\n");
    write(&join(&[netplay, "pplus", "pplus.json"]), "{}");
    write(&join(&[netplay, "pponline-sd", "sd.raw"]), vec![8u8; 4096]);
    let card = std::fs::metadata(join(&[netplay, "User", "Wii", "sd.raw"])).unwrap();
    let mtime_ms = {
        let since = card.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap();
        since.as_secs() as f64 * 1e3 + f64::from(since.subsec_nanos()) / 1e6
    };
    let manifest = serde_json::json!({
        "version": 1,
        "source": { "path": resolve(&[netplay, "User", "Wii", "sd.raw"]), "size": card.len(), "mtimeMs": mtime_ms },
        "plugin": { "sha256": "ab", "size": 1, "sdPath": "/Project+/pf/plugins/PPOnline.rel", "from": "x" },
        "updatedAt": "2026-10-12T00:00:00.000Z",
    });
    write(&join(&[netplay, "pponline-sd", "manifest.json"]), serde_json::to_string(&manifest).unwrap());
}

fn manifest_source(netplay: &str) -> String {
    let value: serde_json::Value = serde_json::from_str(&read_text(&join(&[netplay, "pponline-sd", "manifest.json"]))).unwrap();
    value["source"]["path"].as_str().unwrap().to_owned()
}

fn target(folder: String, kind: GameFilesTargetKind) -> GameFilesTarget {
    GameFilesTarget { folder, kind }
}

fn exdev() -> Box<RenameFn> {
    Box::new(|_: String, _: String| -> BoxFuture<'static, InstallResult<()>> {
        Box::pin(async { Err(InstallError::new("cross-device link not permitted").with_code("EXDEV")) })
    })
}

fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names
}

// describe("chooseGameFilesTarget")

#[tokio::test]
async fn moves_into_an_empty_or_missing_folder() {
    let (_root, dir) = case();
    let current = join(&[&dir, "netplay"]);
    std::fs::create_dir(join(&[&dir, "empty"])).unwrap();
    assert_eq!(
        choose_game_files_target(&join(&[&dir, "empty"]), &current, "Brawl Online", None).await.unwrap(),
        target(join(&[&dir, "empty"]), GameFilesTargetKind::Move)
    );
    assert_eq!(
        choose_game_files_target(&join(&[&dir, "new"]), &current, "Brawl Online", None).await.unwrap(),
        target(join(&[&dir, "new"]), GameFilesTargetKind::Move)
    );
}

#[tokio::test]
async fn uses_a_copy_of_the_game_files_the_player_made() {
    // Player feedback 2026-10-12: the netplay folder copied to another drive by hand.
    let (_root, dir) = case();
    make_netplay_folder(&join(&[&dir, "D", "netplay"]));
    assert_eq!(
        choose_game_files_target(&join(&[&dir, "D", "netplay"]), &join(&[&dir, "netplay"]), "Brawl Online", None).await.unwrap(),
        target(join(&[&dir, "D", "netplay"]), GameFilesTargetKind::Adopt)
    );
}

#[tokio::test]
async fn makes_a_folder_of_its_own_inside_a_folder_that_has_other_things() {
    let (_root, dir) = case();
    write(&join(&[&dir, "Games", "other.txt"]), "x");
    assert_eq!(
        choose_game_files_target(&join(&[&dir, "Games"]), &join(&[&dir, "netplay"]), "Brawl Online", None).await.unwrap(),
        target(join(&[&dir, "Games", "Brawl Online"]), GameFilesTargetKind::Move)
    );
    write(&join(&[&dir, "Games", "Brawl Online", "other.txt"]), "x");
    let err = choose_game_files_target(&join(&[&dir, "Games"]), &join(&[&dir, "netplay"]), "Brawl Online", None).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GameFilesMove);
}

#[tokio::test]
async fn refuses_the_folder_in_use_and_folders_inside_it_or_around_it() {
    let (_root, dir) = case();
    let current = join(&[&dir, "data", "netplay"]);
    make_netplay_folder(&current);
    assert!(choose_game_files_target(&current, &current, "Brawl Online", None).await.unwrap_err().message.contains("already in"));
    assert!(choose_game_files_target(&join(&[&current, "sub"]), &current, "Brawl Online", None).await.unwrap_err().message.contains("outside"));
    assert!(choose_game_files_target(&join(&[&dir, "data"]), &current, "Brawl Online", None).await.unwrap_err().message.contains("outside"));
}

// describe("the launcher's install folder")
// A player report 2026-10-19: an update deleted the custom textures, Dolphin settings, hotkeys
// and controller settings. Every update deletes the install folder (NSIS: RMDir /r $INSTDIR).

#[tokio::test]
async fn is_never_a_target_nor_a_folder_inside_it() {
    let (_root, dir) = case();
    let install = join(&[&dir, "Brawl Online"]);
    write(&join(&[&install, "Brawl Online.exe"]), "x");
    let current = join(&[&dir, "netplay"]);
    assert!(choose_game_files_target(&install, &current, "Brawl Online", Some(&install)).await.unwrap_err().message.contains("install folder"));
    assert!(choose_game_files_target(&join(&[&install, "game"]), &current, "Brawl Online", Some(&install))
        .await
        .unwrap_err()
        .message
        .contains("install folder"));
    assert_eq!(
        choose_game_files_target(&join(&[&install, "resources"]), &current, "Brawl Online", Some(&install)).await.unwrap_err().kind,
        ErrorKind::GameFilesMove
    );
}

#[tokio::test]
async fn a_folder_next_to_it_or_around_it_is_fine() {
    let (_root, dir) = case();
    let install = join(&[&dir, "Games", "brawl-online"]);
    write(&join(&[&install, "Brawl Online.exe"]), "x");
    assert_eq!(
        choose_game_files_target(&join(&[&dir, "Games"]), &join(&[&dir, "netplay"]), "Brawl Online", Some(&install)).await.unwrap(),
        target(join(&[&dir, "Games", "Brawl Online"]), GameFilesTargetKind::Move)
    );
    assert!(!is_in_install_folder(&join(&[&dir, "Games"]), Some(&install)));
    assert!(is_in_install_folder(&join(&[&install, "x", "netplay"]), Some(&install)));
    assert!(is_in_install_folder(&install, Some(&install)));
    assert!(!is_in_install_folder(&install, None));
}

// describe("moveGameFiles")

#[tokio::test]
async fn renames_the_data_on_one_drive_and_points_the_patched_card_at_the_moved_one() {
    let (_root, dir) = case();
    let from = join(&[&dir, "netplay"]);
    let to = join(&[&dir, "D", "Brawl Online"]);
    make_netplay_folder(&from);
    let result = move_game_files(MoveGameFiles::new(&from, &to)).await.unwrap();
    assert_eq!(sorted(result.renamed), ["User", "pplus", "pponline-sd"]);
    assert!(result.copied.is_empty());
    assert_eq!(read_text(&join(&[&to, "User", "Config", "Dolphin.ini"])), "[General]\n");
    assert!(exists(&join(&[&to, "pplus", "pplus.json"])));
    assert_eq!(manifest_source(&to), resolve(&[&to, "User", "Wii", "sd.raw"]));
    // The Dolphin build stays for removeGameFiles; the bundled one is installed into `to`.
    assert!(exists(&join(&[&from, "Dolphin.exe"])));
    assert!(!exists(&join(&[&to, "Dolphin.exe"])));
    assert!(!exists(&join(&[&from, "User"])));
}

#[tokio::test]
async fn copies_between_drives_with_progress_keeping_the_sources_until_the_old_folder_is_removed() {
    let (_root, dir) = case();
    let from = join(&[&dir, "netplay"]);
    let to = join(&[&dir, "D", "Brawl Online"]);
    make_netplay_folder(&from);
    let exdev = exdev();
    let seen: Arc<Mutex<Vec<(u64, u64)>>> = Arc::default();
    let seen_in = seen.clone();
    let mut on_progress = move |d: u64, t: u64| -> InstallResult<()> {
        seen_in.lock().unwrap().push((d, t));
        Ok(())
    };
    let result =
        move_game_files(MoveGameFiles { rename: Some(&*exdev), on_progress: Some(&mut on_progress), ..MoveGameFiles::new(&from, &to) }).await.unwrap();
    assert_eq!(sorted(result.copied), ["User", "pplus", "pponline-sd"]);
    let total = 4096 + "[General]\n".len() as u64 + 2 + 4096 + std::fs::metadata(join(&[&from, "pponline-sd", "manifest.json"])).unwrap().len();
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen[0], (0, total));
    assert_eq!(seen[seen.len() - 1], (total, total));
    for i in 1..seen.len() {
        assert!(seen[i].0 >= seen[i - 1].0);
    }
    assert_eq!(read(&join(&[&to, "User", "Wii", "sd.raw"])), vec![7u8; 4096]);
    assert_eq!(manifest_source(&to), resolve(&[&to, "User", "Wii", "sd.raw"]));
    assert!(exists(&join(&[&from, "User", "Wii", "sd.raw"])));

    remove_game_files(&from).await.unwrap();
    assert!(!exists(&from));
}

#[tokio::test]
async fn keeps_a_linked_texture_pack_linked_between_drives_and_never_deletes_it() {
    let (_root, dir) = case();
    let from = join(&[&dir, "netplay"]);
    let to = join(&[&dir, "D", "Brawl Online"]);
    make_netplay_folder(&from);
    let pack = join(&[&dir, "E", "Textures", "RSBE01"]);
    write(&join(&[&pack, "tex1_64x64_abc.png"]), "png");
    let link = join(&[&from, "User", "Load", "Textures", "RSBE01"]);
    std::fs::create_dir_all(ppo_dolphin_base::node_path::dirname(&link)).unwrap();
    // (As players make them: a junction on Windows, which needs no administrator rights.)
    make_folder_link(&pack, &link);
    let exdev = exdev();

    move_game_files(MoveGameFiles { rename: Some(&*exdev), ..MoveGameFiles::new(&from, &to) }).await.unwrap();
    remove_game_files(&from).await.unwrap();

    let moved = join(&[&to, "User", "Load", "Textures", "RSBE01"]);
    assert!(is_link(&moved));
    assert_eq!(read_text(&join(&[&moved, "tex1_64x64_abc.png"])), "png");
    assert_eq!(read_text(&join(&[&pack, "tex1_64x64_abc.png"])), "png");
}

/// `fs.promises.symlink(pack, link, "junction" | "dir")`.
fn make_folder_link(target: &str, link: &str) {
    #[cfg(windows)]
    {
        // `mklink /J`, as a player makes one.
        let status = std::process::Command::new("cmd").args(["/C", "mklink", "/J", link, target]).output().unwrap().status;
        assert!(status.success());
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(target, link).unwrap();
}

/// `lstat(p).isSymbolicLink()`: libuv says so for a junction too.
fn is_link(p: &str) -> bool {
    let meta = std::fs::symlink_metadata(p).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

#[tokio::test]
async fn puts_everything_back_when_a_move_fails_half_way() {
    let (_root, dir) = case();
    let from = join(&[&dir, "netplay"]);
    let to = join(&[&dir, "D", "Brawl Online"]);
    make_netplay_folder(&from);
    let calls = Arc::new(AtomicU32::new(0));
    let flaky: Box<RenameFn> = Box::new(move |a: String, b: String| -> BoxFuture<'static, InstallResult<()>> {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move {
            if call == 2 {
                return Err(InstallError::new("in use").with_code("EBUSY"));
            }
            std::fs::rename(&a, &b).map_err(|err| InstallError::io_dest(&err, "rename", &a, &b))
        })
    });
    let err = move_game_files(MoveGameFiles { rename: Some(&*flaky), ..MoveGameFiles::new(&from, &to) }).await.unwrap_err();
    assert!(err.message.contains("in use"));
    for name in ["User", "pplus", "pponline-sd"] {
        assert!(exists(&join(&[&from, name])));
        assert!(!exists(&join(&[&to, name])));
    }
    assert_eq!(manifest_source(&from), resolve(&[&from, "User", "Wii", "sd.raw"]));
}

// describe("removeGameFiles")

#[tokio::test]
async fn removes_only_the_launchers_files_and_keeps_a_folder_the_player_also_uses() {
    let (_root, dir) = case();
    let games = join(&[&dir, "Games"]);
    make_netplay_folder(&games);
    write(&join(&[&games, "mine.txt"]), "player's");
    remove_game_files(&games).await.unwrap();
    assert_eq!(crate::support::names(&games), ["mine.txt"]);
}
