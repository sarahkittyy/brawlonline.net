//! Cases of src/build_hash.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::build_hash::*;
use ppo_dolphin_mods::hash::sha256_hex;
use ppo_dolphin_mods::types::ModBuildParts;

use crate::common::TempDir;

fn sha(data: &str) -> String {
    sha256_hex(data.as_bytes())
}

/// Stands in for DolphinTool's SHA-1 of the disc's contents.
fn disc_digest() -> DiscDigest {
    Arc::new(|p: String, _| Box::pin(async move { Ok(format!("sha1-of-{}", ppo_common::node_path::basename(&p))) }))
}

fn paths(disc: &str, launcher: Option<&str>, sd: Option<&str>) -> BuildPaths {
    BuildPaths { disc_path: disc.to_owned(), launcher_path: launcher.map(str::to_owned), sd_path: sd.map(str::to_owned) }
}

fn recorder() -> (Progress, Arc<Mutex<Vec<(f64, f64)>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    (Arc::new(move |done, total| s.lock().unwrap().push((done, total))), seen)
}

#[tokio::test]
async fn is_the_sha_256_of_the_discs_content_hash_the_launchers_sha_256_and_whether_there_is_an_sd_card() {
    let dir = TempDir::new("mods-hash-");
    let disc = dir.join(&["brawl.iso"]);
    let dol = dir.join(&["minus.dol"]);
    std::fs::write(&disc, "disc bytes").unwrap();
    std::fs::write(&dol, "launcher bytes").unwrap();
    let parts = compute_build_parts(&paths(&disc, Some(&dol), None), &disc_digest(), None).await.unwrap();
    assert_eq!(
        parts,
        ModBuildParts { disc: "sha1-of-brawl.iso".to_owned(), launcher: Some(sha("launcher bytes")), sd: false, sd_card: None, codes: None }
    );
    assert_eq!(combine_build_hash(&parts), sha(&format!("{BUILD_HASH_PREFIX}disc:sha1-of-brawl.iso\nlauncher:{}\nsd:-\n", sha("launcher bytes"))));
}

#[tokio::test]
async fn differs_when_the_disc_or_launcher_differs_or_a_card_is_added_but_not_with_the_cards_contents() {
    let dir = TempDir::new("mods-hash-");
    let disc = dir.join(&["brawl.iso"]);
    let dol = dir.join(&["rex.elf"]);
    let sd = dir.join(&["sd.raw"]);
    std::fs::write(&disc, "disc bytes").unwrap();
    std::fs::write(&dol, "launcher one").unwrap();
    std::fs::write(&sd, "card one").unwrap();
    let hash = |sd_path: Option<String>| {
        let (disc, dol) = (disc.clone(), dol.clone());
        async move { combine_build_hash(&compute_build_parts(&paths(&disc, Some(&dol), sd_path.as_deref()), &disc_digest(), None).await.unwrap()) }
    };
    let a = hash(Some(sd.clone())).await;
    // A card the mod wrote to (played offline) is the same build: rooms play the host's card.
    std::fs::write(&sd, "card two").unwrap();
    assert_eq!(hash(Some(sd.clone())).await, a);
    let no_card = hash(None).await;
    std::fs::write(&dol, "launcher two").unwrap();
    let other_launcher = hash(Some(sd.clone())).await;
    let set: std::collections::HashSet<String> = [a, no_card, other_launcher].into_iter().collect();
    assert_eq!(set.len(), 3);
}

#[tokio::test]
async fn reports_the_bytes_of_the_disc_and_the_launcher_and_ends_at_the_total_never_reading_the_card() {
    let dir = TempDir::new("mods-hash-");
    let disc = dir.join(&["brawl.iso"]);
    let dol = dir.join(&["rex.elf"]);
    std::fs::write(&disc, "x".repeat(1000)).unwrap();
    std::fs::write(&dol, "y".repeat(500)).unwrap();
    let (progress, seen) = recorder();
    compute_build_parts(&paths(&disc, Some(&dol), Some(&dir.join(&["not-read.raw"]))), &disc_digest(), Some(progress)).await.unwrap();
    let seen = seen.lock().unwrap().clone();
    assert!(seen.iter().all(|(_, total)| *total == 1500.0));
    assert_eq!(seen[0], (0.0, 1500.0));
    assert!(seen.contains(&(1000.0, 1500.0)));
    assert_eq!(*seen.last().unwrap(), (1500.0, 1500.0));
}

#[tokio::test]
async fn reports_a_compressed_discs_bytes_read_as_a_share_of_its_file() {
    let dir = TempDir::new("mods-hash-");
    let disc = dir.join(&["brawl.rvz"]);
    std::fs::write(&disc, "x".repeat(600)).unwrap();
    let (progress, seen) = recorder();
    // DolphinTool reads the whole disc (1000 bytes here) from the smaller file.
    let reading: DiscDigest = Arc::new(|_p, on_progress: Option<Progress>| {
        Box::pin(async move {
            if let Some(p) = on_progress {
                p(500.0, 1000.0);
                p(1000.0, 1000.0);
            }
            Ok("game-data".to_owned())
        })
    });
    compute_build_parts(&paths(&disc, None, None), &reading, Some(progress)).await.unwrap();
    assert_eq!(*seen.lock().unwrap(), vec![(0.0, 600.0), (300.0, 600.0), (600.0, 600.0), (600.0, 600.0), (600.0, 600.0)]);
}

fn utimes(p: &str, secs: u64) {
    let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
    let f = std::fs::File::options().write(true).open(p).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(t).set_modified(t)).unwrap();
}

#[tokio::test]
async fn has_a_key_that_changes_with_the_discs_size_or_modification_time_and_with_a_card_added() {
    let dir = TempDir::new("mods-hash-");
    let disc = dir.join(&["brawl.iso"]);
    let sd = dir.join(&["sd.raw"]);
    std::fs::write(&disc, "disc bytes").unwrap();
    std::fs::write(&sd, "card").unwrap();
    utimes(&disc, 1_700_000_000);
    let before = build_hash_key(&paths(&disc, None, None)).await.unwrap();
    assert_eq!(before, "v5|10:1700000000000|-|-");
    let with_card = build_hash_key(&paths(&disc, None, Some(&sd))).await.unwrap();
    assert_eq!(with_card, "v5|10:1700000000000|-|card");
    std::fs::write(&sd, "the card, written to").unwrap();
    assert_eq!(build_hash_key(&paths(&disc, None, Some(&sd))).await.unwrap(), with_card);
    utimes(&disc, 1_700_000_100);
    assert_ne!(build_hash_key(&paths(&disc, None, None)).await.unwrap(), before);
}
