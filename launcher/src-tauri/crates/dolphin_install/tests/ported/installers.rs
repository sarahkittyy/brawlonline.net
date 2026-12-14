//! windows.ts, linux.ts, macos.ts and extract_dmg.ts have no test file in the original. These
//! tests are the port's own: the zip extraction as node-stream-zip's `extract(null, dest)` does it,
//! and the pure parts of the macOS files (the commands and hdiutil's answer).

use crate::support::{exists, join, read_text, write, Logs, TempDir};
use crate::zip::{make_zip, source};
use ppo_dolphin_install::extract_dmg::{exec_failure_message, mount_command, mount_result, unmount_command};
use ppo_dolphin_install::macos::{app_paths, binary_location};
use ppo_dolphin_install::stream_zip::StreamZip;
use ppo_dolphin_install::windows::{install_dolphin_on_windows, InstallDolphinOnWindows};

#[tokio::test]
async fn windows_clears_sys_and_extracts_the_whole_zip() {
    let dir = TempDir::new("installers-");
    let asset = dir.join(&["dolphin.zip"]);
    let dest = dir.join(&["netplay"]);
    write(&join(&[&dest, "Sys", "old.ini"]), "old");
    write(&join(&[&dest, "User", "keep.txt"]), "mine");
    let zip = make_zip(&[
        source("Dolphin.exe", b"exe".to_vec(), true),
        source("Sys/GameSettings/RSBE01.ini", b"ini ini ini ini".to_vec(), false),
        source("Sys/empty/", Vec::new(), true),
    ]);
    std::fs::write(&asset, zip).unwrap();
    let logs = Logs::default();
    let sink = logs.sink();
    install_dolphin_on_windows(InstallDolphinOnWindows { asset_path: &asset, destination_folder: &dest, log: Some(&sink) }).await.unwrap();
    assert_eq!(logs.lines(), [format!("Extracting {asset} to: {dest}")]);
    assert!(!exists(&join(&[&dest, "Sys", "old.ini"])));
    assert_eq!(read_text(&join(&[&dest, "Dolphin.exe"])), "exe");
    assert_eq!(read_text(&join(&[&dest, "Sys", "GameSettings", "RSBE01.ini"])), "ini ini ini ini");
    assert!(std::path::Path::new(&join(&[&dest, "Sys", "empty"])).is_dir());
    assert_eq!(read_text(&join(&[&dest, "User", "keep.txt"])), "mine");
}

#[test]
fn extract_all_writes_index_named_entries_first_as_a_javascript_object_lists_them() {
    let dir = TempDir::new("installers-");
    let asset = dir.join(&["a.zip"]);
    std::fs::write(
        &asset,
        make_zip(&[source("b", b"1".to_vec(), true), source("10", b"2".to_vec(), true), source("2", b"3".to_vec(), true)]),
    )
    .unwrap();
    let zip = StreamZip::open(&asset).unwrap();
    let out = dir.join(&["out"]);
    std::fs::create_dir_all(&out).unwrap();
    assert_eq!(zip.extract_all(&out).unwrap(), 3);
    assert_eq!(read_text(&join(&[&out, "10"])), "2");
    assert_eq!(read_text(&join(&[&out, "2"])), "3");
}

#[test]
fn the_dmg_commands_and_hdiutils_answer() {
    assert_eq!(mount_command("/tmp/a b.dmg"), "hdiutil mount -nobrowse \"/tmp/a b.dmg\"");
    let stdout = "/dev/disk4          \tGUID_partition_scheme\n/dev/disk4s1        \tApple_HFS                      \t/Volumes/Dolphin 1\n";
    assert_eq!(mount_result(stdout).unwrap(), "/Volumes/Dolphin 1");
    assert_eq!(mount_result("x/Volumes/a\r\nb").unwrap(), "/Volumes/a");
    assert_eq!(mount_result("nothing").unwrap_err().message, "could not extract path out of mount result: nothing");
    assert_eq!(unmount_command("/Volumes/Dolphin 1").unwrap(), "hdiutil unmount \"/Volumes/Dolphin 1\"");
    assert_eq!(unmount_command("/tmp").unwrap_err().message, "path must contain /Volumes/");
    assert_eq!(exec_failure_message("hdiutil x", "bad\n"), "Command failed: hdiutil x\nbad\n");
    assert_eq!(app_paths("/Volumes/D", "/u/netplay"), ("/Volumes/D/Dolphin.app".replace('/', std::path::MAIN_SEPARATOR_STR), "/u/netplay/Dolphin.app".replace('/', std::path::MAIN_SEPARATOR_STR)));
    assert!(binary_location("/u").ends_with(&["Dolphin.app", "Contents", "MacOS", "Dolphin"].join(std::path::MAIN_SEPARATOR_STR)));
}
