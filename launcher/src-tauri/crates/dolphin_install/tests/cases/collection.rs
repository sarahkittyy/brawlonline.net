//! The trophies, stickers and Subspace saves of a Brawl save.

use crate::support::{exists, join, read, TempDir};
use ppo_dolphin_install::brawl_save::*;
use ppo_dolphin_install::collection::*;

const TROPHIES: usize = 0x848;
const STICKERS: usize = 0xd60;

fn sealed(mut record: Vec<u8>) -> Vec<u8> {
    let crc = crc32fast::hash(&record[..0xc67c]);
    record[0xc67c..].copy_from_slice(&crc.to_be_bytes());
    record
}

/// An autosv file: 0x11 everywhere (tags, rules, unlocks), and of each of the 1,652 `count`.
fn record(count: u8) -> Vec<u8> {
    let mut out = vec![0x11; 0xc680];
    for pair in out[TROPHIES..0x1530].chunks_exact_mut(2) {
        pair.copy_from_slice(&[if count > 0 { 0x80 } else { 0 }, count]);
    }
    out[0x15b0..0x163c].fill(if count > 0 { 0x55 } else { 0 });
    sealed(out)
}

fn with(mut record: Vec<u8>, at: usize, count: u8) -> Vec<u8> {
    record[at..at + 2].copy_from_slice(&[0x80, count]);
    sealed(record)
}

/// What vBrawl's codes write: the 546 trophies and 700 stickers, nothing after them.
fn filled(mut record: Vec<u8>) -> Vec<u8> {
    for (from, n) in [(TROPHIES, 546), (STICKERS, 700)] {
        for pair in record[from..from + n * 2].chunks_exact_mut(2) {
            pair.copy_from_slice(&[0x80, 99]);
        }
    }
    sealed(record)
}

fn subspace(name: &[u8]) -> Vec<u8> {
    let mut slot = vec![0; 0x4934];
    slot[0x10..0x10 + name.len()].copy_from_slice(name);
    let crc = crc32fast::hash(&slot[..0x4930]);
    slot[0x4930..].copy_from_slice(&crc.to_be_bytes());
    let mut out = slot.repeat(51);
    out.extend([0; 4]);
    out
}

struct Rig {
    tmp: TempDir,
}

impl Rig {
    fn new() -> Rig {
        Rig { tmp: TempDir::new("collection-") }
    }
    fn user(&self) -> String {
        self.tmp.join(&["User"])
    }
    fn nand(&self) -> String {
        self.tmp.join(&["User", "Wii"])
    }
    fn file(&self, name: &str) -> String {
        join(&[&brawl_save_dir(&self.nand()), name])
    }
    fn write(&self, bytes: &[u8]) {
        std::fs::create_dir_all(brawl_save_dir(&self.nand())).unwrap();
        for name in ["autosv0.bin", "autosv1.bin"] {
            std::fs::write(self.file(name), bytes).unwrap();
        }
    }
    async fn start(&self) -> bool {
        keep_collection(&self.user(), &self.nand()).await.unwrap()
    }
    fn assert_is(&self, bytes: &[u8]) {
        assert!(read(&self.file("autosv0.bin")) == bytes);
        assert!(read(&self.file("autosv1.bin")) == bytes);
    }
}

#[tokio::test]
async fn a_players_own_save_starts_without_the_templates_collection_and_a_replays_with_it() {
    let tmp = TempDir::new("collection-seed-");
    let template = tmp.join(&["NetplaySave"]);
    let data = brawl_save_dir(&template);
    std::fs::create_dir_all(&data).unwrap();
    for (name, bytes) in [
        ("autosv0.bin", record(99)),
        ("autosv1.bin", record(99)),
        ("advsv0.bin", subspace(b"TABOO")),
        ("advsv1.bin", subspace(b"TABOO")),
        ("banner.bin", vec![7; BRAWL_BANNER_SIZE as usize]),
    ] {
        std::fs::write(join(&[&data, name]), bytes).unwrap();
    }
    let templates = [template];

    let own = tmp.join(&["Wii"]);
    let seeded = ensure_brawl_save(EnsureBrawlSave { empty_collection: true, ..EnsureBrawlSave::new(&own, &templates) }).await.unwrap();
    assert_eq!(seeded.action(), "seeded");
    let file = |nand: &str, name: &str| read(&join(&[&brawl_save_dir(nand), name]));
    for n in ["0", "1"] {
        // Everything else in the file is the template's, and the checksum the game asks for is right.
        assert!(file(&own, &format!("autosv{n}.bin")) == record(0));
        assert!(file(&own, &format!("advsv{n}.bin")) == subspace(b""));
    }
    assert!(file(&own, "banner.bin") == vec![7; BRAWL_BANNER_SIZE as usize]);

    // The template itself, and a playback Dolphin's save, keep it.
    let playback = tmp.join(&["playback"]);
    ensure_brawl_save(EnsureBrawlSave::new(&playback, &templates)).await.unwrap();
    assert!(file(&playback, "autosv0.bin") == record(99));
    assert!(file(&templates[0], "advsv0.bin") == subspace(b"TABOO"));
}

#[tokio::test]
async fn a_save_the_player_has_is_never_emptied() {
    let r = Rig::new();
    r.write(&record(99));
    std::fs::write(r.file("banner.bin"), vec![7; BRAWL_BANNER_SIZE as usize]).unwrap();
    let nand = r.nand();
    let again = ensure_brawl_save(EnsureBrawlSave { empty_collection: true, ..EnsureBrawlSave::new(&nand, &[]) }).await.unwrap();
    assert_eq!(again.action(), "present");
    // 99 of everything with nothing kept from before: theirs, however they got it.
    assert!(!r.start().await);
    r.assert_is(&record(99));
    assert!(!exists(&join(&[&r.user(), "SaveCollection.bin"])));
}

#[tokio::test]
async fn what_a_mods_codes_wrote_goes_and_the_players_own_comes_back() {
    let r = Rig::new();
    let own = with(with(record(0), TROPHIES + 20, 1), STICKERS + 8, 3);
    r.write(&own);
    assert!(!r.start().await);
    r.assert_is(&own);

    // vBrawl was played: its codes' 99s, and a tag made there, which stays.
    let mut after = filled(own.clone());
    after[0x3000] = 0x42;
    r.write(&with(after, TROPHIES + 6, 100));
    assert!(r.start().await);
    let mut back = own.clone();
    back[0x3000] = 0x42;
    r.assert_is(&sealed(back.clone()));

    // More of their own later is what is kept from then on.
    let more = with(back, STICKERS + 40, 1);
    r.write(&more);
    assert!(!r.start().await);
    r.write(&filled(more.clone()));
    assert!(r.start().await);
    r.assert_is(&more);
    assert!(!r.start().await);
}

#[tokio::test]
async fn a_file_the_game_did_not_write_whole_is_left_alone() {
    let r = Rig::new();
    assert!(!r.start().await);
    let own = with(record(0), STICKERS, 1);
    r.write(&own);
    r.start().await;
    let mut torn = filled(own);
    torn[0xc67c] ^= 1;
    r.write(&torn);
    assert!(!r.start().await);
    r.assert_is(&torn);
    assert!(without_collection("autosv0.bin", &torn).is_none());
    assert!(without_collection("autosv0.bin", b"save").is_none());
    assert!(without_collection("collect.vff", &record(99)).is_none());
}
