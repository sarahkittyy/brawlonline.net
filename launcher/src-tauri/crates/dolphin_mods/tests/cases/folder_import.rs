//! Cases of src/folder_import.rs.

use ppo_common::node_path::{dirname, join};
use ppo_dolphin_mods::folder_import::*;

use crate::common::{rt, TempDir};

// describe("mod folder import")

fn touch(dir: &TempDir, rel: &str) -> String {
    let p = join(&[&dir.str(), rel]);
    std::fs::create_dir_all(dirname(&p)).unwrap();
    std::fs::write(&p, "x").unwrap();
    p
}

#[test]
fn finds_rex_s_layout_nested_in_the_archive_s_folder_preferring_the_netplay_launcher() {
    let dir = TempDir::new("mods-folder-");
    let root = "REX Release 0½ Hotfix 1 - Dolphin";
    touch(&dir, &format!("{root}/Dolphin.exe"));
    touch(&dir, &format!("{root}/Sys/codehandler.bin"));
    touch(&dir, &format!("{root}/user/Launcher/REX Offline Launcher.elf"));
    let netplay = touch(&dir, &format!("{root}/user/Launcher/REX Netplay Launcher.elf"));
    let sd = touch(&dir, &format!("{root}/user/Wii/sd.raw"));
    let parts = rt().block_on(find_mod_parts(&dir.join(&[root]))).unwrap();
    assert_eq!(parts, FolderParts { name: "REX Release 0½ Hotfix 1".into(), launcher_path: Some(netplay), sd_path: Some(sd) });
}

#[test]
fn finds_brawl_minus_s_layout_and_an_archive_folder_holding_one_dolphin_folder() {
    let dir = TempDir::new("mods-folder-");
    let dol = touch(&dir, "Brawl Minus v5.1.0 (Dolphin)/windows/Launcher/Minus Launcher.dol");
    touch(&dir, "Brawl Minus v5.1.0 (Dolphin)/windows/Sys/GameSettings/RSBE01.ini");
    let parts = rt().block_on(find_mod_parts(&dir.join(&["Brawl Minus v5.1.0 (Dolphin)"]))).unwrap();
    assert_eq!(parts.launcher_path, Some(dol));
    assert_eq!(parts.sd_path, None);
    assert_eq!(parts.name, "Brawl Minus v5.1.0");
}

#[test]
fn finds_brawl_online_s_own_p_from_its_game_files_folder_or_its_user_folder() {
    let dir = TempDir::new("mods-folder-");
    let netplay = touch(&dir, "netplay/User/Launcher/Project+ Netplay Launcher.dol");
    touch(&dir, "netplay/User/Launcher/Project+ Offline Launcher.dol");
    let sd = touch(&dir, "netplay/User/Wii/sd.raw");
    // The card with our plugin, which Play boots: never the one picked.
    touch(&dir, "netplay/pponline-sd/sd.raw");
    touch(&dir, "netplay/Sys/codehandler.bin");
    // (Windows and macOS find our `User` as P+'s `user`: the same file.)
    let same = |p: Option<&str>| p.map(str::to_lowercase);
    for folder in ["netplay", "netplay/User"] {
        let parts = rt().block_on(find_mod_parts(&dir.join(&[folder]))).unwrap();
        assert_eq!(same(parts.launcher_path.as_deref()), same(Some(&netplay)));
        assert_eq!(same(parts.sd_path.as_deref()), same(Some(&sd)));
    }
}

#[test]
fn says_when_there_is_nothing_to_play() {
    let dir = TempDir::new("mods-folder-");
    touch(&dir, "empty/readme.txt");
    let err = rt().block_on(find_mod_parts(&dir.join(&["empty"]))).unwrap_err();
    assert!(err.message.contains("No mod launcher"));
}

#[test]
fn names_and_picks() {
    assert_eq!(pick_launcher(&["a/b.txt".into()]), None);
    assert_eq!(pick_launcher(&["a/z.dol".into(), "a/b.elf".into()]).as_deref(), Some("a/b.elf"));
    assert_eq!(clean_folder_name("C:/x/Project+ v3.1.5 - Dolphin"), "Project+ v3.1.5");
}
