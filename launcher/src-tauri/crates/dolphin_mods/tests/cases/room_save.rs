//! Cases of src/room_save.rs.

use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::room_save::*;

use crate::common::TempDir;

fn save_folder(tmp: &TempDir, files: &[(&str, &str)], name: &str) -> String {
    let dir = tmp.join(&[name]);
    std::fs::create_dir_all(&dir).unwrap();
    for (n, text) in files {
        std::fs::write(tmp.join(&[name, n]), text).unwrap();
    }
    dir
}

fn names_sorted(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[tokio::test]
async fn packs_a_brawl_saves_files_in_name_order_collect_vff_left_out_as_a_version_1_pack() {
    let tmp = TempDir::new("room-save-");
    let dir = save_folder(&tmp, &[("banner.bin", "banner"), ("autosv0.bin", "items off"), (COLLECT_VFF, "stages")], "save");
    let packed = pack_room_save(&dir, RoomSaveKind::Wii).await.unwrap().unwrap();
    assert_eq!(packed.key, sha256_hex(&packed.pack));
    assert_eq!(&packed.pack[..6], &[0x42, 0x4f, 0x53, 0x56, 1, 2]);
    let files = unpack_room_save(&packed.pack, &packed.key).unwrap();
    let got: Vec<(String, String)> = files.iter().map(|f| (f.name.clone(), String::from_utf8(f.bytes.clone()).unwrap())).collect();
    assert_eq!(got, vec![("autosv0.bin".to_owned(), "items off".to_owned()), ("banner.bin".to_owned(), "banner".to_owned())]);
    // The same files: the same pack and key.
    assert_eq!(pack_room_save(&dir, RoomSaveKind::Wii).await.unwrap().unwrap().key, packed.key);
}

#[tokio::test]
async fn packs_any_wii_games_whole_save_upper_case_sub_folders_and_empty_folders_as_a_version_2_pack() {
    // Bug report #485: games other than Brawl send the host's save to everyone too (2026-12-05).
    let tmp = TempDir::new("room-save-");
    let dir = save_folder(&tmp, &[("GameData.bin", "stars"), ("banner.bin", "banner"), ("__3a__x", "escaped")], "save");
    std::fs::create_dir_all(tmp.join(&["save", "sub", "empty"])).unwrap();
    std::fs::write(tmp.join(&["save", "sub", "a.dat"]), "deeper").unwrap();
    let packed = pack_room_save(&dir, RoomSaveKind::Wii).await.unwrap().unwrap();
    assert_eq!(packed.pack[4], 2);
    let got: Vec<(String, String, bool)> =
        unpack_room_save(&packed.pack, &packed.key).unwrap().iter().map(|f| (f.name.clone(), String::from_utf8(f.bytes.clone()).unwrap(), f.dir)).collect();
    let want = [("GameData.bin", "stars", false), ("__3a__x", "escaped", false), ("banner.bin", "banner", false), ("sub/a.dat", "deeper", false), ("sub/empty", "", true)];
    assert_eq!(got, want.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), *c)).collect::<Vec<_>>());
}

#[tokio::test]
async fn packs_a_gamecube_cards_gci_files_only() {
    let tmp = TempDir::new("room-save-");
    let dir = save_folder(
        &tmp,
        &[("01-GALE-SuperSmashBros0110290334.gci", "melee"), ("MC_SYSTEM_AREA", "the card's header"), ("notes.txt", "not on the card")],
        "save",
    );
    let packed = pack_room_save(&dir, RoomSaveKind::Gamecube).await.unwrap().unwrap();
    assert_eq!(unpack_room_save(&packed.pack, &packed.key).unwrap().iter().map(|f| f.name.clone()).collect::<Vec<_>>(), vec!["01-GALE-SuperSmashBros0110290334.gci"]);
    let empty = save_folder(&tmp, &[("MC_SYSTEM_AREA", "header")], "empty card");
    assert_eq!(pack_room_save(&empty, RoomSaveKind::Gamecube).await.unwrap(), None);
}

#[tokio::test]
async fn refuses_a_save_that_cannot_go_whole() {
    // A name that is not ASCII (a save copied in by hand), or more files than a pack holds.
    let tmp = TempDir::new("room-save-");
    let accent = save_folder(&tmp, &[("a.bin", "a"), ("café.bin", "b")], "accent");
    assert!(pack_room_save(&accent, RoomSaveKind::Wii).await.unwrap_err().is_room_save_error());
    let many: Vec<(String, &str)> = (0..129).map(|i| (format!("File{i}.bin"), "x")).collect();
    let refs: Vec<(&str, &str)> = many.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    let dir = save_folder(&tmp, &refs, "many");
    assert!(pack_room_save(&dir, RoomSaveKind::Wii).await.unwrap_err().is_room_save_error());
}

#[tokio::test]
async fn is_none_without_save_files() {
    let tmp = TempDir::new("room-save-");
    assert_eq!(pack_room_save(&tmp.join(&["missing"]), RoomSaveKind::Wii).await.unwrap(), None);
    let dir = save_folder(&tmp, &[(COLLECT_VFF, "stages")], "save");
    assert_eq!(pack_room_save(&dir, RoomSaveKind::Wii).await.unwrap(), None);
}

#[tokio::test]
async fn refuses_a_pack_that_is_not_the_keys_or_not_a_pack() {
    let tmp = TempDir::new("room-save-");
    let packed = pack_room_save(&save_folder(&tmp, &[("autosv0.bin", "items off")], "save"), RoomSaveKind::Wii).await.unwrap().unwrap();
    assert!(unpack_room_save(&packed.pack, &"0".repeat(64)).unwrap_err().is_room_save_error());
    let mut tampered = packed.pack.clone();
    tampered[7] = b'x';
    let key = sha256_hex(&tampered);
    assert!(unpack_room_save(&tampered, &key).is_ok());
    // A header naming collect.vff, or a path out of the folder, or one file twice on Windows.
    let header = |version: u8, names: &[&str]| {
        let mut b = vec![0x42, 0x4f, 0x53, 0x56, version, names.len() as u8];
        for name in names {
            b.push(name.len() as u8);
            b.extend_from_slice(name.as_bytes());
            b.extend_from_slice(&[1, 0, 0, 0]);
        }
        b.extend_from_slice(&[0x03, 0x00]);
        b
    };
    for bad in [
        header(1, &[COLLECT_VFF]),
        header(1, &["../a.bin"]),
        header(2, &[COLLECT_VFF]),
        header(2, &["../a.bin"]),
        header(2, &["a/../../b"]),
        header(2, &["/abs"]),
        header(2, &["c:x"]),
        header(2, &["A.bin", "a.bin"]),
    ] {
        assert!(unpack_room_save(&bad, &sha256_hex(&bad)).unwrap_err().is_room_save_error());
    }
}

#[tokio::test]
async fn is_p_s_own_empty_collect_vff_when_it_is_the_one_every_player_has() {
    let tmp = TempDir::new("room-save-");
    let dir = tmp.join(&["NetplaySave", "title", "00010000", "52534245", "data"]);
    std::fs::create_dir_all(&dir).unwrap();
    let file = tmp.join(&["NetplaySave", "title", "00010000", "52534245", "data", COLLECT_VFF]);
    std::fs::write(&file, "empty").unwrap();
    let hash = sha256_hex(b"empty");
    assert_eq!(empty_collect_vff(&tmp.str(), &hash).await.unwrap(), Some(file));
    assert_eq!(empty_collect_vff(&tmp.str(), EMPTY_COLLECT_VFF_SHA256).await.unwrap(), None);
    assert_eq!(empty_collect_vff(&tmp.join(&["nothing"]), &hash).await.unwrap(), None);
}

#[tokio::test]
async fn unpacks_the_rooms_save_with_the_empty_collect_vff_and_the_next_one_clears_the_others() {
    let tmp = TempDir::new("room-save-");
    let packed = pack_room_save(&save_folder(&tmp, &[("autosv0.bin", "items off"), (COLLECT_VFF, "stages")], "save"), RoomSaveKind::Wii).await.unwrap().unwrap();
    let vff = tmp.join(&["empty.vff"]);
    std::fs::write(&vff, "empty").unwrap();
    let user = tmp.join(&["User"]);
    let dir = write_start_save(&user, packed.pack.clone(), &packed.key, Some(vff)).await.unwrap();
    assert_eq!(names_sorted(&dir), vec!["autosv0.bin".to_owned(), COLLECT_VFF.to_owned()]);
    assert_eq!(std::fs::read_to_string(ppo_common::node_path::join(&[&dir, COLLECT_VFF])).unwrap(), "empty");
    let parent = ppo_common::node_path::dirname(&dir);
    std::fs::create_dir(ppo_common::node_path::join(&[&parent, "0123456789abcdef"])).unwrap();
    clear_start_saves(&user, Some(dir.clone())).await;
    assert_eq!(names_sorted(&parent), vec![ppo_common::node_path::basename(&dir)]);
}

#[tokio::test]
async fn unpacks_another_games_save_with_its_folders() {
    let tmp = TempDir::new("room-save-");
    let source = save_folder(&tmp, &[("GameData.bin", "stars")], "save");
    std::fs::create_dir(tmp.join(&["save", "sub"])).unwrap();
    std::fs::write(tmp.join(&["save", "sub", "a.dat"]), "deeper").unwrap();
    let packed = pack_room_save(&source, RoomSaveKind::Wii).await.unwrap().unwrap();
    let dir = write_start_save(&tmp.join(&["User"]), packed.pack.clone(), &packed.key, None).await.unwrap();
    assert_eq!(names_sorted(&dir), vec!["GameData.bin", "sub"]);
    assert_eq!(std::fs::read_to_string(ppo_common::node_path::join(&[&dir, "sub", "a.dat"])).unwrap(), "deeper");
}

#[test]
fn is_brawl_in_any_region() {
    assert!(is_brawl_title(Some("0001000052534245")));
    assert!(is_brawl_title(Some("0001000052534250")));
    assert!(!is_brawl_title(Some("0001000053544b45")));
    assert!(!is_brawl_title(None));
}
