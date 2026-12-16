//! Cases of src/gc_save.rs.

use ppo_dolphin_mods::gc_save::*;

use crate::common::gc::{card, gci, Save};
use crate::common::TempDir;

fn hash() -> String {
    format!("14e34197d0329e2e{}", "0".repeat(48))
}

fn melee() -> Save {
    Save { game: "GALE".into(), maker: None, name: "SuperSmashBros0110290334".into(), modified: None, blocks: 3, fill: 0x10 }
}

fn smb2() -> Save {
    Save { game: "GM2E".into(), maker: Some("8P".into()), name: "super_monkey_ball_2.dat".into(), modified: None, blocks: 2, fill: 0x40 }
}

fn names(dir: &str) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

fn write(path: &str, data: &[u8]) {
    std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
    std::fs::write(path, data).unwrap();
}

#[test]
fn reads_a_gci_and_refuses_what_is_not_one() {
    let save = read_gci(&gci(&melee())).unwrap();
    assert_eq!((save.game_code.as_str(), save.maker.as_str(), save.file_name.as_str()), ("GALE", "01", "SuperSmashBros0110290334"));
    assert_eq!(save.data.len(), DENTRY_SIZE + 3 * GC_BLOCK_SIZE);
    assert!(read_gci(&gci(&melee())[..DENTRY_SIZE + GC_BLOCK_SIZE]).unwrap_err().message.contains("not a GameCube save"));
    assert!(read_gci(&[0u8; 100]).unwrap_err().message.contains("not a GameCube save"));
}

#[test]
fn names_a_save_as_dolphins_gci_folders_do() {
    assert_eq!(gci_file_name("01", "GALE", "SuperSmashBros0110290334"), "01-GALE-SuperSmashBros0110290334.gci");
    assert_eq!(gci_file_name("8P", "GM2E", "a/b:c"), "8P-GM2E-a__2f__b__3a__c.gci");
}

#[test]
fn takes_every_save_off_a_card_image_following_the_block_map() {
    let saves = read_card_image(&card(&[melee(), smb2()], &[vec![9, 5, 30], vec![6, 7]], false)).unwrap();
    assert_eq!(saves.iter().map(|s| s.game_code.as_str()).collect::<Vec<_>>(), vec!["GALE", "GM2E"]);
    // The blocks in the map's order, after the card's entry: the same bytes as Dolphin's export.
    assert_eq!(&saves[0].data[DENTRY_SIZE..], &gci(&melee())[DENTRY_SIZE..]);
    assert_eq!(&saves[1].data[DENTRY_SIZE..], &gci(&smb2())[DENTRY_SIZE..]);
    assert_eq!(read_gci(&saves[0].data).unwrap().file_name, melee().name);
}

#[test]
fn reads_the_newer_directory_of_the_two() {
    let saves = read_card_image(&card(&[melee()], &[vec![5, 6, 7]], true)).unwrap();
    assert_eq!(saves.iter().map(|s| s.game_code.as_str()).collect::<Vec<_>>(), vec!["GALE"]);
}

#[test]
fn skips_a_save_whose_chain_is_broken() {
    let mut c = card(&[melee()], &[vec![5, 6, 7]], false);
    // Block 6 now ends the save one block early.
    for copy in [3, 4] {
        let at = copy * GC_BLOCK_SIZE + 0xa + (6 - 5) * 2;
        c[at..at + 2].copy_from_slice(&[0xff, 0xff]);
    }
    assert_eq!(read_card_image(&c).unwrap(), vec![]);
}

#[tokio::test]
async fn finds_the_games_saves_in_a_dolphin_user_folder_the_newest_of_each() {
    let dir = TempDir::new("gc-save-");
    let user = dir.join(&["Dolphin Emulator"]);
    let card_a = dir.join(&["Dolphin Emulator", "GC", "USA", "Card A"]);
    let newer_melee = Save { modified: Some(2000), ..melee() };
    write(&dir.join(&["Dolphin Emulator", "GC", "USA", "Card A", "01-GALE-SuperSmashBros0110290334.gci"]), &gci(&newer_melee));
    write(&dir.join(&["Dolphin Emulator", "GC", "USA", "Card A", "8P-GM2E-super_monkey_ball_2.dat.gci"]), &gci(&smb2()));
    // The raw card has an older copy of the Melee save.
    write(&dir.join(&["Dolphin Emulator", "GC", "MemoryCardA.USA.raw"]), &card(&[Save { fill: 0x77, ..melee() }], &[vec![5, 6, 7]], false));
    let saves = read_gc_saves(&user, "GALE01").await.unwrap();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].modified, 2000);
    assert_eq!(saves[0].data, gci(&newer_melee));
    // A GCI folder itself, and its region folder.
    assert_eq!(read_gc_saves(&card_a, "GM2E8P").await.unwrap().len(), 1);
    assert_eq!(read_gc_saves(&dir.join(&["Dolphin Emulator", "GC", "USA"]), "GM2E8P").await.unwrap().len(), 1);
}

#[tokio::test]
async fn says_when_the_save_is_another_games() {
    let dir = TempDir::new("gc-save-");
    let file = dir.join(&["smb2.gci"]);
    write(&file, &gci(&smb2()));
    assert_eq!(read_gc_saves(&file, "GALE01").await.unwrap_err().message, "This save is for another game (GM2E8P), not GALE01.");
    // The same game code under another maker: a hack's save.
    assert_eq!(read_gc_saves(&file, "GM2EBJ").await.unwrap_err().message, "This save is for another game (GM2E8P), not GM2EBJ.");
    let raw = dir.join(&["card.raw"]);
    write(&raw, &card(&[smb2()], &[vec![5, 6]], false));
    assert_eq!(read_gc_saves(&raw, "GALE01").await.unwrap_err().message, "This memory card has no save of GALE01 (it has GM2E8P).");
    assert!(read_gc_saves(&dir.str(), "GALE01").await.unwrap_err().message.contains("There's no save of GALE01 in this folder"));
}

#[tokio::test]
async fn imports_into_the_builds_store_the_saves_there_before_kept_aside() {
    let dir = TempDir::new("gc-save-");
    let user = dir.join(&["netplay"]);
    let store = gc_save_dir(&user, &hash());
    assert_eq!(store, dir.join(&["netplay", "Saves", "14e34197d0329e2e", "GC"]));
    let in_store = |name: &str| ppo_common::node_path::join(&[&store, name]);
    write(&in_store("01-GALE-old.gci"), &gci(&Save { name: "old".into(), ..melee() }));
    write(&in_store("01-GALE-old.gci.deleted"), b"x");
    assert_eq!(summarize_gc_save(&store).await.unwrap().files, 1.0);

    let raw = dir.join(&["MemoryCardA.USA.raw"]);
    write(&raw, &card(&[melee(), smb2()], &[vec![5, 6, 7], vec![8, 9]], false));
    // new Date("2026-10-23T03:00:00Z")
    let now = ppo_common::js_date::make_day(2026.0, 9.0, 23.0) * ppo_common::js_date::MS_PER_DAY + ppo_common::js_date::make_time(3.0, 0.0, 0.0, 0.0);
    let result = import_gc_save(ImportGcSaveOptions { source: raw, game_id: "GALE01".into(), user_folder: user.clone(), build_hash: hash(), now: Some(now) })
        .await
        .unwrap();
    assert_eq!(names(&store), vec!["01-GALE-SuperSmashBros0110290334.gci"]);
    assert_eq!(std::fs::read(in_store("01-GALE-SuperSmashBros0110290334.gci")).unwrap(), gci(&melee()));
    assert_eq!(result.save.files, 1.0);
    assert_eq!(result.backup.as_deref(), Some(dir.join(&["netplay", "SaveBackups", "14e34197d0329e2e", "20261023-030000-000", "GC"]).as_str()));
    let mut backed = names(result.backup.as_deref().unwrap());
    backed.sort();
    assert_eq!(backed, vec!["01-GALE-old.gci", "01-GALE-old.gci.deleted"]);
    // Nothing left of the import's staging.
    assert_eq!(names(&dir.join(&["netplay", "SaveBackups"])).into_iter().filter(|n| n.starts_with('.')).count(), 0);
}

#[tokio::test]
async fn leaves_the_store_as_it_was_when_the_source_has_no_save_of_the_game() {
    let dir = TempDir::new("gc-save-");
    let user = dir.join(&["netplay"]);
    let store = gc_save_dir(&user, &hash());
    write(&ppo_common::node_path::join(&[&store, "01-GALE-old.gci"]), &gci(&Save { name: "old".into(), ..melee() }));
    let file = dir.join(&["smb2.gci"]);
    write(&file, &gci(&smb2()));
    let err = import_gc_save(ImportGcSaveOptions { source: file, game_id: "GALE01".into(), user_folder: user, build_hash: hash(), now: None }).await.unwrap_err();
    assert!(err.message.contains("another game"));
    assert_eq!(names(&store), vec!["01-GALE-old.gci"]);
}
