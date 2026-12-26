//! One Subspace save per mod (subspace_saves.rs), over folders as the launcher has them.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use ppo_dolphin_mods::subspace_saves::{subspace_before_main_sync, subspace_before_store_sync, subspace_game, subspace_stores};
use ppo_dolphin_mods::types::ModBuild;

const SLOT: usize = 0x4934;
const DATA: &str = "title/00010000/52534245/data";

/// A slot named `name` (zeros: an empty one), with its checksum.
fn slot(name: &str) -> Vec<u8> {
    let mut s = vec![0; SLOT];
    s[0x10..0x10 + name.len()].copy_from_slice(name.as_bytes());
    let mut crc = flate2::Crc::new();
    crc.update(&s[..SLOT - 4]);
    s[SLOT - 4..].copy_from_slice(&crc.sum().to_be_bytes());
    s
}

/// A save of these: slot 0 the first, then each in the list.
pub fn save(names: &[&str]) -> Vec<u8> {
    let mut out = slot(names.first().unwrap_or(&""));
    for i in 0..50 {
        out.extend(slot(names.get(i).unwrap_or(&"")));
    }
    out.extend([0; 4]);
    out
}

fn names(bytes: &[u8]) -> Vec<String> {
    assert_eq!(bytes.len(), SLOT * 51 + 4);
    (1..51)
        .map(|i| String::from_utf8(bytes[i * SLOT + 0x10..i * SLOT + 0x24].to_vec()).unwrap().trim_end_matches('\0').to_owned())
        .filter(|n| !n.is_empty())
        .collect()
}

struct Rig {
    dir: PathBuf,
    /// Each write is a minute after the last.
    clock: SystemTime,
}

impl Rig {
    fn new() -> Rig {
        let dir = std::env::temp_dir().join(format!("ppo-subspace-{}", uuid::Uuid::new_v4()));
        let mut r = Rig { dir, clock: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000) };
        r.write(&format!("NetplaySave/{DATA}"), &save(&["TABOO"]));
        r
    }
    fn user(&self) -> String {
        self.dir.to_string_lossy().into_owned()
    }
    fn nand(&self) -> String {
        self.dir.join("Wii").to_string_lossy().into_owned()
    }
    fn store(&self, id: &str) -> String {
        self.dir.join("Saves").join(id).to_string_lossy().into_owned()
    }
    /// A game's save folder as the game leaves it, tags and rules in autosv.
    fn write(&mut self, folder: &str, bytes: &[u8]) {
        let dir = self.dir.join(folder);
        fs::create_dir_all(&dir).unwrap();
        self.clock += Duration::from_secs(60);
        for name in ["advsv0.bin", "advsv1.bin"] {
            fs::write(dir.join(name), bytes).unwrap();
            fs::File::options().write(true).open(dir.join(name)).unwrap().set_modified(self.clock).unwrap();
        }
        if !dir.join("autosv0.bin").exists() {
            fs::write(dir.join("autosv0.bin"), format!("tags of {folder}")).unwrap();
        }
    }
    fn write_main(&mut self, names: &[&str]) {
        self.write(&format!("Wii/{DATA}"), &save(names));
    }
    fn write_store(&mut self, id: &str, names: &[&str]) {
        self.write(&format!("Saves/{id}/{DATA}"), &save(names));
    }
    fn read(&self, folder: &str) -> Vec<u8> {
        let dir = self.dir.join(folder);
        let bytes = fs::read(dir.join("advsv0.bin")).unwrap();
        assert_eq!(bytes, fs::read(dir.join("advsv1.bin")).unwrap());
        assert_eq!(fs::read_to_string(dir.join("autosv0.bin")).unwrap(), format!("tags of {folder}"), "autosv is never touched");
        bytes
    }
    fn main(&self) -> Vec<String> {
        names(&self.read(&format!("Wii/{DATA}")))
    }
    fn stored(&self, id: &str) -> Vec<String> {
        names(&self.read(&format!("Saves/{id}/{DATA}")))
    }
    fn home(&self, game: &str, stores: &[&str]) {
        let stores: Vec<String> = stores.iter().map(|s| self.store(s)).collect();
        subspace_before_main_sync(&self.user(), &self.nand(), game, &stores, &|_| {}).unwrap();
    }
    fn room(&self, game: &str, store: &str) -> Option<Vec<u8>> {
        subspace_before_store_sync(&self.user(), &self.nand(), game, &self.store(store), &|_| {}).unwrap()
    }
    fn backups(&self) -> Vec<Vec<String>> {
        let Ok(dir) = fs::read_dir(self.dir.join("SaveBackups").join("Subspace")) else { return Vec::new() };
        let mut found: Vec<Vec<String>> = dir.map(|e| names(&fs::read(e.unwrap().path()).unwrap())).collect();
        found.sort();
        found
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_rooms_progress_is_in_play_offline_and_goes_back_and_forth() {
    // The report: played in a private room, then Play offline had only what every new player has.
    let mut r = Rig::new();
    r.write_main(&["TABOO"]);
    r.write_store("p", &["US", "TABOO"]);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["US", "TABOO"]);
    assert!(r.backups().is_empty());
    // Played on offline, then a room again, then offline again: one save, no slot twice.
    r.write_main(&["US 2", "TABOO"]);
    assert_eq!(r.room("pplus", "p"), None);
    assert_eq!(r.stored("p"), ["US 2", "TABOO"]);
    r.write_store("p", &["US 3", "TABOO"]);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["US 3", "TABOO"]);
    // A save the player deletes in the game stays deleted.
    r.write_main(&["TABOO B"]);
    r.room("pplus", "p");
    assert_eq!(r.stored("p"), ["TABOO B"]);
    assert!(r.backups().is_empty());
}

#[test]
fn progress_in_both_is_all_kept_and_backed_up() {
    for home_first in [true, false] {
        let mut r = Rig::new();
        r.write_main(&["OFFLINE", "TABOO"]);
        r.write_store("p", &["HOSTED", "TABOO"]);
        if home_first {
            r.home("pplus", &["p"]);
            r.room("pplus", "p");
        } else {
            r.room("pplus", "p");
            r.home("pplus", &["p"]);
        }
        assert_eq!(r.main(), ["HOSTED", "TABOO", "OFFLINE"], "home first: {home_first}");
        assert_eq!(r.stored("p"), r.main());
        assert_eq!(r.backups(), [["HOSTED", "TABOO"], ["OFFLINE", "TABOO"]]);
        // Once.
        r.home("pplus", &["p"]);
        r.room("pplus", "p");
        assert_eq!(r.main(), ["HOSTED", "TABOO", "OFFLINE"]);
        assert_eq!(r.backups().len(), 2);
    }
}

#[test]
fn a_previous_data_saved_to_no_number_is_kept_too() {
    let mut r = Rig::new();
    let with_previous = |previous: &str, list: &[&str]| {
        let mut bytes = save(list);
        bytes[..SLOT].copy_from_slice(&slot(previous));
        bytes
    };
    r.write(&format!("Saves/p/{DATA}"), &with_previous("HOSTED", &["TABOO"]));
    r.write(&format!("Wii/{DATA}"), &with_previous("OFFLINE", &["TABOO"]));
    r.home("pplus", &["p"]);
    let main = r.read(&format!("Wii/{DATA}"));
    assert_eq!(main[..SLOT], slot("OFFLINE"));
    assert_eq!(names(&main), ["TABOO", "HOSTED"]);
}

#[test]
fn each_mod_has_its_own_and_starts_with_what_home_had() {
    let mut r = Rig::new();
    r.write_main(&["BEFORE"]);
    r.write_store("x", &["REX ROOM"]);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["BEFORE"]);
    r.write_main(&["PPLUS"]);
    r.home("rex", &["x"]);
    assert_eq!(r.main(), ["REX ROOM", "BEFORE"]);
    r.write_main(&["REX 2", "BEFORE"]);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["PPLUS"]);
    r.home("rex", &["x"]);
    assert_eq!(r.main(), ["REX 2", "BEFORE"]);
    // Training Mode, a search: nothing of these runs, the main save stays REX's.
    r.room("pplus", "p");
    assert_eq!(r.main(), ["REX 2", "BEFORE"]);
}

#[test]
fn a_new_or_damaged_save_never_takes_the_place_of_progress() {
    let mut r = Rig::new();
    r.write_main(&["MINE"]);
    r.home("pplus", &[]);
    // The NAND's save made anew, P+'s template and an empty one.
    for fresh in [&["TABOO"][..], &[]] {
        r.write_main(fresh);
        r.home("pplus", &[]);
        assert_eq!(r.main(), ["MINE"]);
    }
    // Cut short: nothing is written, in it or from it.
    let cut = &save(&["CUT"])[..5000];
    r.write(&format!("Wii/{DATA}"), cut);
    let main = r.nand();
    assert!(subspace_before_main_sync(&r.user(), &main, "rex", &[], &|_| {}).is_err());
    assert_eq!(r.read(&format!("Wii/{DATA}")), cut);
    r.write_main(&["MINE 2"]);
    r.home("pplus", &[]);
    assert_eq!(r.main(), ["MINE 2"]);
    // A store's, with the others going on.
    r.write(&format!("Saves/p/{DATA}"), cut);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["MINE 2"]);
    assert_eq!(r.read(&format!("Saves/p/{DATA}")), cut);
    assert!(subspace_before_store_sync(&r.user(), &main, "pplus", &r.store("p"), &|_| {}).is_err());
    assert_eq!(r.read(&format!("Saves/p/{DATA}")), cut);
}

#[test]
fn a_store_with_no_save_yet_gets_it_beside_the_one_its_room_starts_from() {
    let mut r = Rig::new();
    r.write_main(&["MINE"]);
    let start = r.room("pplus", "p").expect("the save to start from");
    assert_eq!(names(&start), ["MINE"]);
    assert!(!r.dir.join("Saves/p/title").exists());
    // What the room wrote back continues it.
    r.write_store("p", &["MINE 2"]);
    r.home("pplus", &["p"]);
    assert_eq!(r.main(), ["MINE 2"]);
    assert!(r.backups().is_empty());
}

#[test]
fn stopped_halfway_no_mod_takes_anothers() {
    let mut r = Rig::new();
    r.write_main(&["PPLUS"]);
    r.home("pplus", &[]);
    r.write_store("x", &["REX"]);
    r.home("rex", &["x"]);
    let before = r.read(&format!("Wii/{DATA}"));
    let mark = r.dir.join("SubspaceSaves/main.json");
    let rex = fs::read_to_string(&mark).unwrap();
    r.home("pplus", &[]);
    // The next start was REX's and stopped before its files were written; and just after, before its last mark.
    let own = |bytes: &[u8]| {
        use sha2::{Digest, Sha256};
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let pplus = r.read(&format!("Wii/{DATA}"));
    let half = format!(r#"{{"owner":"rex","own":"{}","game":""}}"#, own(&pplus));
    assert!(rex.contains(r#""owner":"rex""#));
    for left in [&pplus, &before] {
        r.write(&format!("Wii/{DATA}"), left);
        fs::write(&mark, &half).unwrap();
        r.home("pplus", &[]);
        assert_eq!(r.main(), ["PPLUS"]);
        r.home("rex", &["x"]);
        assert_eq!(r.main(), ["REX", "PPLUS"]);
    }
    assert!(r.backups().len() <= 2);
}

#[test]
fn full_slots_keep_the_rest_in_the_backup() {
    let mut r = Rig::new();
    let a: Vec<String> = (0..30).map(|i| format!("A{i}")).collect();
    let b: Vec<String> = (0..30).map(|i| format!("B{i}")).collect();
    r.write_main(&a.iter().map(String::as_str).collect::<Vec<_>>());
    r.write_store("p", &b.iter().map(String::as_str).collect::<Vec<_>>());
    r.home("pplus", &["p"]);
    let main = r.main();
    assert_eq!(main.len(), 50);
    assert_eq!(main[..30], b);
    assert_eq!(main[30..], a[..20]);
    let backups = r.backups();
    assert!(backups.contains(&a) && backups.contains(&b));
}

#[test]
fn a_build_plays_the_save_of_its_mod() {
    let title = Some(Some("0001000052534245".to_owned()));
    let build = |hash: &str| ModBuild { hash: Some(hash.repeat(64)), title_id: title.clone(), ..Default::default() };
    let pplus = ModBuild { built_in: Some(true), ..build("a") };
    let rex = ModBuild { built_in: Some(true), catalog_id: Some("rex".into()), ..build("b") };
    let known = &ppo_dolphin_mods::plus_family::plus_family_builds()[0];
    let copy = ModBuild { plus_family: Some(Some(known.id.clone())), ..build("c") };
    let brawl = ModBuild { built_in: Some(true), built_in_game: Some(ppo_dolphin_mods::types::BuiltInGame::Brawl), ..build("d") };
    let other = ModBuild { title_id: Some(Some("00010000534d4e45".into())), ..pplus.clone() };
    assert_eq!(subspace_game(&pplus).as_deref(), Some("pplus"));
    assert_eq!(subspace_game(&rex).as_deref(), Some("rex"));
    assert_eq!(subspace_game(&copy), known.catalog_id.clone().or(Some(known.id.clone())));
    assert_eq!((subspace_game(&brawl), subspace_game(&other)), (None, None));
    let stores = subspace_stores(&[pplus.clone(), rex, pplus, brawl], "pplus", "/u");
    assert_eq!(stores.len(), 1);
    assert!(stores[0].replace('\\', "/").ends_with("/Saves/aaaaaaaaaaaaaaaa"));
}

#[test]
fn a_makers_save_with_p_plus_finished_ones_adds_none_to_a_player_who_starts_with_none() {
    let mut r = Rig::new();
    r.write_main(&[]);
    r.home("rex", &[]);
    // The store of the mod's rooms, as its makers ship it.
    r.write_store("rex", &["TABOO"]);
    assert_eq!(r.room("rex", "rex"), None);
    assert!(r.stored("rex").is_empty());
    r.home("rex", &["rex"]);
    assert!(r.main().is_empty());
    // One with progress of the player's still counts, with all there is in it.
    r.write_store("rex", &["US", "TABOO"]);
    r.home("rex", &["rex"]);
    assert_eq!(r.main(), ["US", "TABOO"]);
}
