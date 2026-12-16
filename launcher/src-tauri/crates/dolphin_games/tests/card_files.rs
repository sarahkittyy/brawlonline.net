//! A card made from its files' pieces (card.files), each case on FAT16 and FAT32.

mod common;

use common::*;
use ppo_brawl_assets::testing::fat_image::{build_fat, pattern, BuildFat, Node};
use ppo_dolphin_games::card_files::{assemble_from_files, list_download_bytes, local_pieces, parse_card_files, AssembleFromFiles, AssembleSource, FILE_PIECE};
use ppo_dolphin_games::card_files_testing::{known_of, make_list, Corrupt};
use ppo_dolphin_games::pack::{PackProgress, ProgressPhase, RangeFetch};
use ppo_dolphin_games::types::StoreFile;
use ppo_dolphin_games::GamesError;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

fn big(n: usize, seed: u32) -> Vec<u8> {
    pattern(n, seed)
}

/// Release 1: a few folders of files, one fragmented, one over a piece long.
fn release1() -> Vec<Node> {
    vec![
        Node::dir(
            "rex_",
            vec![
                Node::dir("pf", vec![Node::file("a.pac", big(70_000, 1)), Node::file("b.pac", big(9_000, 2)).fragment()]),
                Node::file("song.brstm", big(FILE_PIECE as usize + 300_000, 3)),
                Node::file("RSBE01.GCT", big(2_000, 4)),
            ],
        ),
        Node::file("boot.elf", big(40_000, 5)),
    ]
}

/// Release 2: a file first (everything after it moves), one file changed, one new, one gone.
fn release2() -> Vec<Node> {
    vec![
        Node::file("new.brstm", big(150_000, 9)),
        Node::dir(
            "rex_",
            vec![
                Node::dir("pf", vec![Node::file("a.pac", big(70_000, 1)), Node::file("b.pac", big(9_000, 2)).fragment()]),
                Node::file("song.brstm", big(FILE_PIECE as usize + 300_000, 3)),
                Node::file("RSBE01.GCT", big(2_000, 44)),
            ],
        ),
    ]
}

fn one(fat: u8) -> Vec<u8> {
    build_fat(&BuildFat { fat, partitioned: false, tree: release1() })
}
fn two(fat: u8) -> Vec<u8> {
    build_fat(&BuildFat { fat, partitioned: fat == 32, tree: release2() })
}

/// A RangeFetch over files in memory, counting what it serves.
fn memory_fetch(files: Vec<(&str, Vec<u8>)>) -> (RangeFetch, Arc<Mutex<(i64, u32)>>) {
    let files: HashMap<String, Vec<u8>> = files.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    let served = Arc::new(Mutex::new((0i64, 0u32)));
    let s = served.clone();
    let fetch: RangeFetch = Arc::new(move |url, first, last, _signal| {
        let file = files.get(&url).cloned();
        let s = s.clone();
        Box::pin(async move {
            let Some(file) = file.filter(|f| last < f.len() as i64) else {
                return Err(GamesError::error(format!("no {url} {first}-{last}")));
            };
            let mut s = s.lock().unwrap();
            s.0 += last - first + 1;
            s.1 += 1;
            Ok(file[first as usize..(last + 1) as usize].to_vec())
        })
    });
    (fetch, served)
}

fn packs(p0: usize, p1: usize) -> AssembleSource {
    AssembleSource::Packs(vec![StoreFile { url: "p0".into(), bytes: p0 as u64 }, StoreFile { url: "p1".into(), bytes: p1 as u64 }])
}

async fn reads_a_list_whose_places_cover_the_card_once(fat: u8) {
    let image = one(fat);
    let (list, _) = make_list(&image, &HashMap::new(), None);
    let parsed = parse_card_files(&list).unwrap();
    assert_eq!(parsed.card_bytes, image.len() as u64);
    assert_eq!(parsed.packs, 2);
    // The long file is two pieces, its first FILE_PIECE long.
    assert!(parsed.pieces.iter().any(|p| p.bytes == FILE_PIECE));
    let overlap = make_list(&image, &HashMap::new(), Some(Corrupt::Overlap)).0;
    assert!(parse_card_files(&overlap).unwrap_err().message.contains("damaged"));
    let gap = make_list(&image, &HashMap::new(), Some(Corrupt::Gap)).0;
    assert!(parse_card_files(&gap).unwrap_err().message.contains("damaged"));
    assert!(parse_card_files(b"not zlib").unwrap_err().message.contains("damaged"));
}

async fn makes_a_card_from_nothing_from_the_pack(fat: u8) {
    let dir = TempDir::new("card-files-");
    let image = two(fat);
    let (list, pack) = make_list(&image, &HashMap::new(), None);
    let parsed = parse_card_files(&list).unwrap();
    let (fetch, served) = memory_fetch(vec![("p0", Vec::new()), ("p1", pack.clone())]);
    let file = dir.path("card.raw");
    let from = packs(0, pack.len());
    let result = assemble_from_files(AssembleFromFiles { file: &file, list: &parsed, local: &[], from: Some(&from), fetch_range: &fetch, signal: None, on_progress: None }).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), image);
    assert_eq!(result.copied_bytes, 0);
    assert_eq!(served.lock().unwrap().0, list_download_bytes(&parsed) as i64);
}

async fn updates_from_the_older_release_where_its_files_moved_fetching_only_what_changed(fat: u8) {
    let dir = TempDir::new("card-files-");
    let old = one(fat);
    let image = two(fat);
    let first = make_list(&old, &HashMap::new(), None);
    let (list, pack) = make_list(&image, &known_of(&first.0), None);
    let parsed = parse_card_files(&list).unwrap();
    let old_file = dir.path("old.raw");
    std::fs::write(&old_file, &old).unwrap();
    let (fetch, served) = memory_fetch(vec![("p0", first.1.clone()), ("p1", pack.clone())]);
    let file = dir.path("card.raw");
    let from = packs(first.1.len(), pack.len());
    let local = vec![old_file];
    let result = assemble_from_files(AssembleFromFiles { file: &file, list: &parsed, local: &local, from: Some(&from), fetch_range: &fetch, signal: None, on_progress: None }).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), image);
    // The moved files (song, a.pac, the fragmented b.pac) came from the old card.
    assert!(result.copied_bytes >= FILE_PIECE + 300_000 + 79_000);
    // Fetched: the new and the changed file, and the card's own FAT and folders; nothing of the moved ones.
    let bytes = served.lock().unwrap().0;
    assert!(bytes < 150_000 + 2_000 + 64 * 1024);
    assert!(bytes > 0);
}

async fn counts_the_copy_from_the_older_release_in_the_checks_progress(fat: u8) {
    let dir = TempDir::new("card-files-");
    let old = one(fat);
    let first = make_list(&old, &HashMap::new(), None);
    let (list, pack) = make_list(&two(fat), &known_of(&first.0), None);
    let parsed = parse_card_files(&list).unwrap();
    let old_file = dir.path("old.raw");
    std::fs::write(&old_file, &old).unwrap();
    let (fetch, _) = memory_fetch(vec![("p0", first.1.clone()), ("p1", pack.clone())]);
    let checks: Mutex<Vec<PackProgress>> = Mutex::new(Vec::new());
    let on = |p: PackProgress| {
        if p.phase == ProgressPhase::Check {
            checks.lock().unwrap().push(p);
        }
    };
    let file = dir.path("card.raw");
    let from = packs(first.1.len(), pack.len());
    let local = vec![old_file];
    assemble_from_files(AssembleFromFiles { file: &file, list: &parsed, local: &local, from: Some(&from), fetch_range: &fetch, signal: None, on_progress: Some(&on) }).await.unwrap();
    let checks = checks.into_inner().unwrap();
    let total = checks[0].total;
    assert!(checks.iter().all(|p| p.total == total));
    assert!(checks.windows(2).all(|w| w[1].done >= w[0].done));
    // Reading the old card is the first card's worth; the copy from it moves the bar on before the end.
    assert_eq!(total, 2.0 * parsed.card_bytes as f64);
    assert!(checks.iter().any(|p| p.done > parsed.card_bytes as f64 && p.done < total));
    assert_eq!(checks.last().unwrap().done, total);
}

async fn goes_on_with_a_card_half_made_keeping_what_is_right(fat: u8) {
    let dir = TempDir::new("card-files-");
    let image = two(fat);
    let (list, pack) = make_list(&image, &HashMap::new(), None);
    let parsed = parse_card_files(&list).unwrap();
    let file = dir.path("card.raw");
    let mut half = image.clone();
    let mid = half.len() / 2;
    half[mid..].fill(0x55);
    std::fs::write(&file, &half).unwrap();
    let (fetch, served) = memory_fetch(vec![("p0", Vec::new()), ("p1", pack.clone())]);
    let from = packs(0, pack.len());
    let result = assemble_from_files(AssembleFromFiles { file: &file, list: &parsed, local: &[], from: Some(&from), fetch_range: &fetch, signal: None, on_progress: None }).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), image);
    assert!(result.kept_bytes > 0);
    assert!((served.lock().unwrap().0 as u64) < list_download_bytes(&parsed));
}

async fn fetches_from_a_plain_card_file_piece_by_piece_where_the_card_has_it(fat: u8) {
    let dir = TempDir::new("card-files-");
    let old = one(fat);
    let image = two(fat);
    let (list, _) = make_list(&image, &HashMap::new(), None);
    let parsed = parse_card_files(&list).unwrap();
    let old_file = dir.path("old.raw");
    std::fs::write(&old_file, &old).unwrap();
    let (fetch, served) = memory_fetch(vec![("plain", image.clone())]);
    let file = dir.path("card.raw");
    let from = AssembleSource::Plain("plain".into());
    let local = vec![old_file];
    assemble_from_files(AssembleFromFiles { file: &file, list: &parsed, local: &local, from: Some(&from), fetch_range: &fetch, signal: None, on_progress: None }).await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), image);
    assert!((served.lock().unwrap().0 as f64) < image.len() as f64 / 2.0);
}

async fn says_what_is_missing_when_nothing_may_be_fetched_and_checks_what_it_copies(fat: u8) {
    let dir = TempDir::new("card-files-");
    let old = one(fat);
    let image = two(fat);
    let (list, _) = make_list(&image, &HashMap::new(), None);
    let old_file = dir.path("old.raw");
    std::fs::write(&old_file, &old).unwrap();
    let nothing: RangeFetch = Arc::new(|_, _, _, _| Box::pin(async { Err(GamesError::error("nothing is fetched")) }));
    let file = dir.path("card.raw");
    let local = vec![old_file.clone()];
    let result = assemble_from_files(AssembleFromFiles { file: &file, list: &parse_card_files(&list).unwrap(), local: &local, from: None, fetch_range: &nothing, signal: None, on_progress: None }).await.unwrap();
    assert!(result.missing > 0);
    // The card's own pieces of the old release, by hash.
    let have = local_pieces(&old_file, None, None).await.unwrap();
    assert!(have.len() > 3);
}

async fn refuses_a_pack_that_is_not_what_the_list_says(fat: u8) {
    let dir = TempDir::new("card-files-");
    let image = two(fat);
    let (list, pack) = make_list(&image, &HashMap::new(), None);
    let mut bad = pack.clone();
    bad[10] ^= 0xff;
    let (fetch, _) = memory_fetch(vec![("p0", Vec::new()), ("p1", bad.clone())]);
    let file = dir.path("card.raw");
    let from = packs(0, bad.len());
    let err = assemble_from_files(AssembleFromFiles { file: &file, list: &parse_card_files(&list).unwrap(), local: &[], from: Some(&from), fetch_range: &fetch, signal: None, on_progress: None }).await.unwrap_err();
    assert!(err.message.contains("damaged") || err.message.contains("not what it should be"), "{err}");
}

macro_rules! each_fat {
    ($($name:ident),* $(,)?) => {
        mod card_files_on_fat16 {
            $(#[tokio::test] async fn $name() { super::$name(16).await })*
        }
        mod card_files_on_fat32 {
            $(#[tokio::test] async fn $name() { super::$name(32).await })*
        }
    };
}

each_fat!(
    reads_a_list_whose_places_cover_the_card_once,
    makes_a_card_from_nothing_from_the_pack,
    updates_from_the_older_release_where_its_files_moved_fetching_only_what_changed,
    counts_the_copy_from_the_older_release_in_the_checks_progress,
    goes_on_with_a_card_half_made_keeping_what_is_right,
    fetches_from_a_plain_card_file_piece_by_piece_where_the_card_has_it,
    says_what_is_missing_when_nothing_may_be_fetched_and_checks_what_it_copies,
    refuses_a_pack_that_is_not_what_the_list_says,
);
