//! The main folder.

use crate::support::{join, resolve, write, TempDir};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::main_folder::{
    choose_main_folder, first_start_main_folder, is_own_replay_folder, rebase_path, rebase_settings, FirstStart, FolderMove, RebaseSettingsInput,
};
use ppo_settings::types::SettingUpdate;
use serde_json::{json, Value};

/// The test file's `dir` (beforeEach: a new `case-<n>` folder).
fn case() -> (TempDir, String) {
    let root = TempDir::new("main-folder-");
    let dir = root.join(&["case-1"]);
    std::fs::create_dir_all(&dir).unwrap();
    (root, dir)
}

// chooseMainFolder

#[tokio::test]
async fn is_the_folder_itself_when_it_is_missing_empty_or_already_a_brawl_online_folder() {
    let (_root, dir) = case();
    assert_eq!(choose_main_folder(&join(&[&dir, "new"]), "Brawl Online").await.unwrap(), join(&[&dir, "new"]));
    std::fs::create_dir(join(&[&dir, "empty"])).unwrap();
    assert_eq!(choose_main_folder(&join(&[&dir, "empty"]), "Brawl Online").await.unwrap(), join(&[&dir, "empty"]));
    write(&join(&[&dir, "bo", "Game Files", "User", "x"]), "x");
    write(&join(&[&dir, "bo", "Replays", "2026-10", "a.brep"]), "x");
    write(&join(&[&dir, "bo", "desktop.ini"]), "x");
    assert_eq!(choose_main_folder(&join(&[&dir, "bo"]), "Brawl Online").await.unwrap(), join(&[&dir, "bo"]));
}

#[tokio::test]
async fn makes_a_folder_of_its_own_inside_a_folder_that_has_other_things() {
    let (_root, dir) = case();
    write(&join(&[&dir, "Games", "other.txt"]), "x");
    assert_eq!(choose_main_folder(&join(&[&dir, "Games"]), "Brawl Online").await.unwrap(), join(&[&dir, "Games", "Brawl Online"]));
}

#[tokio::test]
async fn refuses_when_that_folder_has_other_things_too() {
    let (_root, dir) = case();
    write(&join(&[&dir, "Games", "other.txt"]), "x");
    write(&join(&[&dir, "Games", "Brawl Online", "mine.txt"]), "x");
    assert_eq!(choose_main_folder(&join(&[&dir, "Games"]), "Brawl Online").await.unwrap_err().kind, ErrorKind::MainFolder);
}

// rebasePath

#[test]
fn moves_the_folder_and_what_is_inside_it_nothing_else() {
    let move_ = FolderMove { from: resolve(&["/x/old"]), to: resolve(&["/y/new"]) };
    assert_eq!(rebase_path(&move_.from, &move_), Some(move_.to.clone()));
    assert_eq!(rebase_path(&join(&[&move_.from, "2026-10", "a.brep"]), &move_), Some(join(&[&move_.to, "2026-10", "a.brep"])));
    assert_eq!(rebase_path(&format!("{}er", move_.from), &move_), None);
    assert_eq!(rebase_path(&ppo_dolphin_base::node_path::dirname(&move_.from), &move_), None);
}

// rebaseSettings

fn clip(p: &str) -> Value {
    json!({
        "path": p,
        "startFrame": 1,
        "endFrame": 2,
        "savedAt": "2026-10-25T00:00:00Z",
        "date": "2026-10-25T00:00:00Z",
        "players": [],
        "isTeams": false,
        "recorderPort": null,
    })
}

fn update(key: &str, value: Value) -> SettingUpdate {
    SettingUpdate::new(key, value)
}

#[test]
fn changes_the_paths_inside_the_moved_folder() {
    let from = resolve(&["/data/Documents/Brawl Online"]);
    let to = resolve(&["/games/Brawl Online/Replays"]);
    let inside = join(&[&from, "2026-10", "a|b.brep"]);
    let elsewhere = resolve(&["/elsewhere/c.brep"]);
    let extra = [join(&[&from, "Spectated"]), resolve(&["/slippi"])];
    let clips_folder = join(&[&from, "My Clips"]);
    let favorites = [format!("{inside}|combo|120"), format!("{elsewhere}|lrz|5")];
    let starred = [inside.clone(), elsewhere.clone()];
    let clips = [clip(&inside), clip(&elsewhere)];
    let removed = [format!("{inside}|0|700"), format!("{elsewhere}|5|9")];
    let updates = rebase_settings(
        RebaseSettingsInput { extra_slp_paths: &extra, clips_folder: Some(&clips_folder), favorite_highlights: &favorites, favorite_replays: &starred, manual_clips: &clips, removed_hotkey_clips: &removed },
        &[FolderMove { from: from.clone(), to: to.clone() }],
    );
    let expected = vec![
        update("extraSlpPaths", json!([join(&[&to, "Spectated"]), resolve(&["/slippi"])])),
        update("clipsFolder", json!(join(&[&to, "My Clips"]))),
        update("favoriteHighlights", json!([format!("{}|combo|120", join(&[&to, "2026-10", "a|b.brep"])), format!("{elsewhere}|lrz|5")])),
        update("favoriteReplays", json!([join(&[&to, "2026-10", "a|b.brep"]), &elsewhere])),
        update("manualClips", json!([clip(&join(&[&to, "2026-10", "a|b.brep"])), clip(&elsewhere)])),
        update("removedHotkeyClips", json!([format!("{}|0|700", join(&[&to, "2026-10", "a|b.brep"])), format!("{elsewhere}|5|9")])),
    ];
    ppo_common::assert_json_eq!(serde_json::to_value(&updates).unwrap(), serde_json::to_value(&expected).unwrap());
}

#[test]
fn changes_nothing_when_no_path_is_inside_it() {
    let from = resolve(&["/data/Documents/Brawl Online"]);
    let to = resolve(&["/games/Brawl Online/Replays"]);
    let extra = [resolve(&["/slippi"])];
    let updates = rebase_settings(
        RebaseSettingsInput { extra_slp_paths: &extra, clips_folder: None, favorite_highlights: &[], favorite_replays: &[], manual_clips: &[], removed_hotkey_clips: &[] },
        &[FolderMove { from, to }],
    );
    assert!(updates.is_empty());
}

// isOwnReplayFolder

#[test]
fn is_the_default_replay_folder_or_the_brawl_online_folders() {
    let def = resolve(&["/data/Documents/Brawl Online"]);
    assert!(is_own_replay_folder(&def, &def, None));
    assert!(is_own_replay_folder(&resolve(&["/bo/Replays"]), &def, Some(&resolve(&["/bo"]))));
}

#[test]
fn is_never_a_replay_folder_the_player_chose() {
    let def = resolve(&["/data/Documents/Brawl Online"]);
    assert!(!is_own_replay_folder(&resolve(&["/slippi"]), &def, None));
    assert!(!is_own_replay_folder(&resolve(&["/slippi"]), &def, Some(&resolve(&["/bo"]))));
}

// first_start_main_folder (bug report #1075)

/// `first_start_main_folder` for a launcher in `<dir>/Z/Brawl Online`: `Z` is a drive of its own with `free` bytes.
fn first_start(dir: &str, profile: &str, free: f64) -> Option<String> {
    let other = join(&[dir, "Z"]);
    let drive_of = |p: &str| if p.starts_with(&other) { "other".to_owned() } else { "system".to_owned() };
    first_start_main_folder(&FirstStart {
        install_folder: Some(&join(&[dir, "Z", "Brawl Online"])),
        user_data: &join(&[dir, profile]),
        drive_of: &drive_of,
        free_bytes: &|_| Some(free),
    })
}

#[test]
fn a_new_install_on_another_drive_keeps_its_files_beside_the_launcher() {
    let (_root, dir) = case();
    write(&join(&[&dir, "Z", "Brawl Online", "Brawl Online.exe"]), "x");
    let folder = join(&[&dir, "Z", "Brawl Online Files"]);
    assert_eq!(first_start(&dir, "C", 50e9), Some(folder.clone()));
    assert!(std::path::Path::new(&join(&[&folder, "Game Files"])).is_dir());
    // Installed again: the files of the time before are used.
    write(&join(&[&folder, "Game Files", "User", "x"]), "x");
    assert_eq!(first_start(&dir, "C", 50e9), Some(folder));
}

#[test]
fn a_new_install_keeps_the_defaults_on_the_profiles_drive_without_room_or_beside_other_things() {
    let (_root, dir) = case();
    let folder = join(&[&dir, "Z", "Brawl Online Files"]);
    assert_eq!(first_start(&dir, "Z", 50e9), None);
    assert_eq!(first_start(&dir, "C", 2e9), None);
    assert!(!std::path::Path::new(&folder).exists());
    write(&join(&[&folder, "other.txt"]), "x");
    assert_eq!(first_start(&dir, "C", 50e9), None);
}
