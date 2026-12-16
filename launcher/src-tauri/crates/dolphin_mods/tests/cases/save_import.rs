//! Cases of src/save_import.rs.

use ppo_dolphin_mods::save_import::*;

use crate::common::save::{file, folder, make_data_bin};
use crate::common::TempDir;

const NSMBW: &str = "00010000534d4e45";
const MKW: &str = "00010004524d4345";

fn hash() -> String {
    format!("14e34197d0329e2e{}", "0".repeat(48))
}

fn banner() -> Vec<u8> {
    vec![7; 0x72a0]
}

fn save_data() -> Vec<u8> {
    (0..2000).map(|i| (i % 251) as u8).collect()
}

fn list_tree(dir: &str) -> Vec<String> {
    fn walk(d: &std::path::Path, rel: &str, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if e.file_type().unwrap().is_dir() {
                out.push(format!("{r}/"));
                walk(&e.path(), &r, out);
            } else {
                out.push(r);
            }
        }
    }
    let mut out = Vec::new();
    walk(std::path::Path::new(dir), "", &mut out);
    out.sort();
    out
}

struct Env {
    tmp: TempDir,
    user: String,
}

impl Env {
    fn new() -> Env {
        let tmp = TempDir::new("save-import-");
        let user = tmp.join(&["netplay", "User"]);
        std::fs::create_dir_all(&user).unwrap();
        Env { tmp, user }
    }
    fn store_data(&self, title_id: &str) -> String {
        title_data_dir(&save_store_dir(&self.user, &hash()), title_id).unwrap()
    }
    fn options(&self, source: &str, title_id: &str, now: Option<f64>) -> ImportSaveOptions {
        ImportSaveOptions { source: source.to_owned(), title_id: title_id.to_owned(), user_folder: self.user.clone(), build_hash: hash(), now }
    }
}

fn j(parts: &[&str]) -> String {
    ppo_common::node_path::join(parts)
}

fn mkdirp(p: &str) {
    std::fs::create_dir_all(p).unwrap();
}

#[test]
fn names_the_store_as_dolphin_does_the_build_hashs_first_16_digits_the_titles_data_folder() {
    let env = Env::new();
    assert_eq!(save_store_dir(&env.user, &hash()), j(&[&env.user, "Saves", "14e34197d0329e2e"]));
    assert_eq!(title_data_dir("S", MKW).unwrap(), j(&["S", "title", "00010004", "524d4345", "data"]));
    assert_eq!(title_id_hex(281476374285893.0).unwrap(), NSMBW);
    assert_eq!(title_game_id(NSMBW).unwrap(), "SMNE");
    assert_eq!(title_game_id("0001000100000002").unwrap(), "0001000100000002");
}

#[tokio::test]
async fn moves_a_builds_save_to_its_new_hash_unless_that_one_has_a_save_already() {
    let env = Env::new();
    let new = "f".repeat(64);
    mkdirp(&env.store_data(NSMBW));
    std::fs::write(j(&[&env.store_data(NSMBW), "save.bin"]), "progress").unwrap();
    assert!(move_save_store(&env.user, &hash(), &new).await.unwrap());
    let moved = j(&[&title_data_dir(&save_store_dir(&env.user, &new), NSMBW).unwrap(), "save.bin"]);
    assert_eq!(std::fs::read_to_string(moved).unwrap(), "progress");
    assert!(!move_save_store(&env.user, &hash(), &new).await.unwrap());
    mkdirp(&env.store_data(NSMBW));
    assert!(!move_save_store(&env.user, &hash(), &new).await.unwrap());
    assert!(!move_save_store(&env.user, &new, &new).await.unwrap());
}

#[test]
fn escapes_nand_names_as_dolphins_host_file_system_does() {
    assert_eq!(escape_nand_name("wiiking2.sav"), "wiiking2.sav");
    assert_eq!(escape_nand_name("a:b?"), "a__3a__b__3f__");
    assert_eq!(escape_nand_name("x__y"), "x__5f____5f__y");
    assert_eq!(escape_nand_name(".."), "__2e____2e__");
}

#[test]
fn reads_a_data_bin_its_title_the_banner_and_every_file_and_folder() {
    let bin = make_data_bin(NSMBW, &banner(), &[file("wiiking2.sav", &save_data()), folder("sub"), file("sub/x.bin", b"hello")]);
    let save = read_data_bin(&bin).unwrap();
    assert_eq!(save.title_id, NSMBW);
    let listed: Vec<(String, Option<usize>)> = save.entries.iter().map(|e| (e.path.clone(), e.data.as_ref().map(Vec::len))).collect();
    assert_eq!(
        listed,
        vec![("banner.bin".into(), Some(0x72a0)), ("wiiking2.sav".into(), Some(2000)), ("sub".into(), None), ("sub/x.bin".into(), Some(5))]
    );
    assert_eq!(save.entries[0].data.as_deref(), Some(banner().as_slice()));
    assert_eq!(save.entries[1].data.as_deref(), Some(save_data().as_slice()));
    assert_eq!(save.entries[3].data.as_deref(), Some(&b"hello"[..]));
}

#[test]
fn refuses_what_is_not_a_save_a_damaged_one_and_file_names_that_leave_the_save() {
    assert!(read_data_bin(&vec![1u8; 0x10000]).unwrap_err().message.contains("not a Wii save"));
    let bin = make_data_bin(NSMBW, &banner(), &[file("a.sav", &save_data())]);
    let mut flipped = bin.clone();
    flipped[100] ^= 1;
    let m = read_data_bin(&flipped).unwrap_err().message;
    assert!(m.contains("damaged") || m.contains("not a Wii save"));
    assert!(read_data_bin(&bin[..bin.len() - 0x3c0 - 64]).unwrap_err().message.contains("cut short"));
    assert!(read_data_bin(&make_data_bin(NSMBW, &banner(), &[file("../evil", &save_data())])).unwrap_err().message.contains("bad name"));
    assert!(read_data_bin(&make_data_bin(NSMBW, &banner(), &[file("a//b", &save_data())])).unwrap_err().message.contains("bad name"));
}

#[tokio::test]
async fn imports_a_data_bin_into_a_store_with_no_save_yet() {
    let env = Env::new();
    let bin_path = env.tmp.join(&["data.bin"]);
    std::fs::write(&bin_path, make_data_bin(NSMBW, &banner(), &[file("wiiking2.sav", &save_data()), file("odd:name", b"x")])).unwrap();
    let result = import_save(env.options(&bin_path, NSMBW, None)).await.unwrap();
    assert_eq!(result.backup, None);
    assert_eq!(result.save.folder, env.store_data(NSMBW));
    assert_eq!(result.save.files, 3.0);
    assert_eq!(result.save.bytes, (0x72a0 + 2000 + 1) as f64);
    assert_eq!(list_tree(&env.store_data(NSMBW)), ["banner.bin", "odd__3a__name", "wiiking2.sav"]);
    assert_eq!(std::fs::read(j(&[&env.store_data(NSMBW), "wiiking2.sav"])).unwrap(), save_data());
    assert_eq!(std::fs::read_dir(j(&[&env.user, "SaveBackups"])).unwrap().count(), 0);
}

#[tokio::test]
async fn refuses_another_games_data_bin_and_leaves_the_store_as_it_was() {
    let env = Env::new();
    mkdirp(&env.store_data(NSMBW));
    std::fs::write(j(&[&env.store_data(NSMBW), "wiiking2.sav"]), "mine").unwrap();
    let bin_path = env.tmp.join(&["data.bin"]);
    std::fs::write(&bin_path, make_data_bin(MKW, &banner(), &[file("rksys.dat", &save_data())])).unwrap();
    let err = import_save(env.options(&bin_path, NSMBW, None)).await.unwrap_err();
    assert!(err.message.contains("This save is for another game (RMCE), not SMNE."));
    assert_eq!(list_tree(&env.store_data(NSMBW)), ["wiiking2.sav"]);
}

#[tokio::test]
async fn imports_from_a_dolphin_user_folder_the_save_it_replaces_kept_as_a_backup() {
    let env = Env::new();
    let dolphin = env.tmp.join(&["Dolphin Emulator"]);
    let nand_save = j(&[&dolphin, "Wii", "title", "00010000", "534d4e45", "data"]);
    mkdirp(&nand_save);
    std::fs::write(j(&[&nand_save, "banner.bin"]), banner()).unwrap();
    std::fs::write(j(&[&nand_save, "wiiking2.sav"]), save_data()).unwrap();
    let store = env.store_data(NSMBW);
    mkdirp(&store);
    std::fs::write(j(&[&store, "wiiking2.sav"]), "fresh").unwrap();
    std::fs::write(j(&[&store, "stale.bin"]), "old").unwrap();
    // 2026-10-19T02:30:00.123Z
    let now = 1_792_377_000_123.0;
    let result = import_save(env.options(&dolphin, NSMBW, Some(now))).await.unwrap();
    assert_eq!(list_tree(&store), ["banner.bin", "wiiking2.sav"]);
    assert_eq!(std::fs::read(j(&[&store, "wiiking2.sav"])).unwrap(), save_data());
    assert_eq!(result.backup, Some(j(&[&env.user, "SaveBackups", "14e34197d0329e2e", "20261019-023000-123", "data"])));
    assert_eq!(list_tree(result.backup.as_ref().unwrap()), ["stale.bin", "wiiking2.sav"]);
    assert_eq!(list_tree(&nand_save), ["banner.bin", "wiiking2.sav"]);
}

#[tokio::test]
async fn keeps_the_newest_backups_only() {
    let env = Env::new();
    let src = env.tmp.join(&["src", "data"]);
    mkdirp(&src);
    std::fs::write(j(&[&src, "a.sav"]), "new").unwrap();
    // Date.UTC(2026, 9, 19, 0, 0, i)
    let base = 1_792_368_000_000.0;
    for i in 0..KEEP_BACKUPS + 2 {
        mkdirp(&env.store_data(NSMBW));
        std::fs::write(j(&[&env.store_data(NSMBW), "a.sav"]), format!("v{i}")).unwrap();
        import_save(env.options(&src, NSMBW, Some(base + i as f64 * 1000.0))).await.unwrap();
    }
    let mut kept: Vec<String> =
        std::fs::read_dir(j(&[&env.user, "SaveBackups", "14e34197d0329e2e"])).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    kept.sort();
    assert_eq!(kept.len(), KEEP_BACKUPS);
    assert_eq!(kept[0], "20261019-000002-000");
}

#[tokio::test]
async fn finds_the_save_in_a_user_folder_a_wii_folder_the_titles_folder_or_its_data_folder() {
    let env = Env::new();
    let wii = env.tmp.join(&["User", "Wii"]);
    let data = j(&[&wii, "title", "00010000", "534d4e45", "data"]);
    mkdirp(&data);
    for picked in [env.tmp.join(&["User"]), wii.clone(), ppo_common::node_path::dirname(&data), data.clone(), env.tmp.str()] {
        assert_eq!(find_nand_save(&picked, NSMBW).await.unwrap(), data);
    }
    let other = j(&[&wii, "title", "00010004", "524d4345", "data"]);
    mkdirp(&other);
    assert!(find_nand_save(&other, NSMBW).await.unwrap_err().message.contains("the save of another game (RMCE), not SMNE"));
    assert!(find_nand_save(&env.tmp.join(&["nothing"]), "000100045a5a4345").await.unwrap_err().message.contains("Wii/title/00010004/5a5a4345/data"));
}

#[tokio::test]
async fn finds_the_save_of_the_dolphin_a_mods_launcher_or_sd_card_is_in_bug_report_144() {
    let env = Env::new();
    let brawl = "0001000052534245";
    let root = env.tmp.join(&["Cobalt 1.33b"]);
    let launcher = j(&[&root, "User", "Launcher", "Project+ Netplay Launcher.dol"]);
    let sd = j(&[&root, "User", "Wii", "sd.raw"]);
    let data = j(&[&root, "User", "Wii", "title", "00010000", "52534245", "data"]);
    mkdirp(&ppo_common::node_path::dirname(&launcher));
    mkdirp(&data);
    assert_eq!(find_dolphin_save_near(vec![Some(launcher.clone()), Some(sd.clone())], brawl).await.unwrap(), None);
    std::fs::write(j(&[&data, "autosv0.bin"]), "rules").unwrap();
    assert_eq!(find_dolphin_save_near(vec![Some(launcher.clone())], brawl).await.unwrap(), Some(data.clone()));
    assert_eq!(find_dolphin_save_near(vec![None, Some(sd.clone())], brawl).await.unwrap(), Some(data.clone()));
    assert_eq!(find_dolphin_save_near(vec![Some(launcher), Some(sd)], NSMBW).await.unwrap(), None);
    assert_eq!(find_dolphin_save_near(vec![Some(env.tmp.join(&["elsewhere", "a", "b", "launcher.dol"]))], brawl).await.unwrap(), None);
}

#[test]
fn knows_where_the_players_own_dolphin_keeps_its_user_folder() {
    let env_of = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| (*v).to_owned());
    assert_eq!(own_dolphin_user_folders("win32", "/home/me", &env_of(&[("APPDATA", "/roaming")]))[0], j(&["/roaming", "Dolphin Emulator"]));
    assert!(own_dolphin_user_folders("win32", "/home/me", &env_of(&[])).contains(&j(&["/home/me", "Documents", "Dolphin Emulator"])));
    assert_eq!(own_dolphin_user_folders("darwin", "/Users/me", &env_of(&[])), vec![j(&["/Users/me", "Library", "Application Support", "Dolphin"])]);
    assert_eq!(own_dolphin_user_folders("linux", "/home/me", &env_of(&[("XDG_DATA_HOME", "/xdg")]))[0], j(&["/xdg", "dolphin-emu"]));
    assert!(own_dolphin_user_folders("linux", "/home/me", &env_of(&[])).contains(&j(&["/home/me", ".var", "app", "org.DolphinEmu.dolphin-emu", "data", "dolphin-emu"])));
}

#[tokio::test]
async fn finds_the_newest_save_of_the_title_in_the_players_own_dolphins_bug_report_193() {
    let env = Env::new();
    let save = |root: &str, text: &str, secs: u64| {
        let data = env.tmp.join(&[root, "Wii", "title", "00010000", "534d4e45", "data"]);
        mkdirp(&data);
        let f = j(&[&data, "wiiking2.sav"]);
        std::fs::write(&f, text).unwrap();
        let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        std::fs::File::options().write(true).open(&f).unwrap().set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t)).unwrap();
        data
    };
    let old = save("Documents", "old", 1_577_836_800);
    let recent = save("AppData", "recent", 1_767_225_600);
    let folders: Vec<String> = ["AppData", "Documents", "none"].iter().map(|f| env.tmp.join(&[f])).collect();
    assert_eq!(find_own_dolphin_save(folders.clone(), NSMBW).await.unwrap().map(|s| s.folder), Some(recent.clone()));
    assert_eq!(find_own_dolphin_save(folders, MKW).await.unwrap(), None);
    assert!(!same_save(&old, &recent).await.unwrap());
    std::fs::write(j(&[&old, "wiiking2.sav"]), "recent").unwrap();
    assert!(same_save(&old, &recent).await.unwrap());
    assert!(!same_save(&env.tmp.join(&["none"]), &env.tmp.join(&["none2"])).await.unwrap());
}

#[tokio::test]
async fn refuses_an_empty_save_and_a_folder_too_big_to_be_one_and_leaves_the_store_as_it_was() {
    let env = Env::new();
    mkdirp(&env.store_data(NSMBW));
    std::fs::write(j(&[&env.store_data(NSMBW), "wiiking2.sav"]), "mine").unwrap();
    let empty = env.tmp.join(&["empty", "data"]);
    mkdirp(&empty);
    assert!(import_save(env.options(&empty, NSMBW, None)).await.unwrap_err().message.contains("no files"));
    let big = env.tmp.join(&["big", "data"]);
    mkdirp(&big);
    for i in 0..1025 {
        std::fs::write(j(&[&big, &format!("f{i}")]), "").unwrap();
    }
    assert!(import_save(env.options(&big, NSMBW, None)).await.unwrap_err().message.contains("too big"));
    assert_eq!(list_tree(&env.store_data(NSMBW)), ["wiiking2.sav"]);
    assert_eq!(std::fs::read_dir(j(&[&env.user, "SaveBackups"])).unwrap().count(), 0);
}
