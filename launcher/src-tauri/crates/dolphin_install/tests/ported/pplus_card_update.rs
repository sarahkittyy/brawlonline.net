//! pplus_card_update.test.ts

use crate::pplus_builds::card;
use crate::support::{exists, read, read_on_card, Logs, TempDir};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::pattern;
use ppo_dolphin_install::pplus_card_update::*;
use ppo_dolphin_install::sd_card::sha256;

const OLD_CODES: &[u8] = b"codeset 3.2.0";
const NEW_CODES: &[u8] = b"codeset 3.2.1, longer";
const ADDED: &[u8] = b"do not use this build on wii";

fn old_fighter() -> Vec<u8> {
    pattern(3000, 1)
}

fn new_fighter() -> Vec<u8> {
    pattern(2900, 2)
}

fn players_own() -> Vec<u8> {
    pattern(5000, 3)
}

fn update() -> PPlusCardUpdate {
    let write = |path: &str, data: &[u8]| CardWrite { path: path.to_owned(), sha256: sha256(data) };
    PPlusCardUpdate {
        from: "v1".to_owned(),
        to: "v2".to_owned(),
        probe: CardProbe { path: "/Project+/NETPLAY.GCT".to_owned(), from: sha256(OLD_CODES), to: sha256(NEW_CODES) },
        write: vec![
            write("/Project+/NETPLAY.GCT", NEW_CODES),
            write("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", &new_fighter()),
            write("/DO NOT USE THIS BUILD ON WII.txt", ADDED),
        ],
        remove: vec!["/Project+/pf/plugins/Physics.rel".to_owned(), "/apps/project+/boot.dol".to_owned()],
    }
}

/// The `beforeEach`: the folder, the old card and the new release's card.
fn cards() -> (TempDir, String, String) {
    let dir = TempDir::new("pplus-card-");
    let old_card = dir.join(&["sd.raw"]);
    let new_card = dir.join(&["sd-v2.raw"]);
    card(
        &old_card,
        &[
            ("/Project+/NETPLAY.GCT", OLD_CODES),
            ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", &old_fighter()),
            ("/Project+/pf/plugins/Physics.rel", b"physics"),
            ("/apps/project+/boot.dol", b"boot"),
            ("/Project+/pf/fighter/mario/FitMario00.pac", &players_own()), // a player's own costume
            ("/Project+/rp/rp_261019_1200_00.bin", b"a replay"),
        ],
    );
    card(
        &new_card,
        &[
            ("/Project+/NETPLAY.GCT", NEW_CODES),
            ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", &new_fighter()),
            ("/DO NOT USE THIS BUILD ON WII.txt", ADDED),
            ("/Project+/pf/fighter/mario/FitMario00.pac", &pattern(5000, 4)),
        ],
    );
    (dir, old_card, new_card)
}

// describe("updateProjectPlusCard")

#[tokio::test]
async fn writes_only_the_releases_changed_files_and_keeps_the_rest_of_the_card() {
    let (_dir, old_card, new_card) = cards();
    let update = update();
    assert_eq!(card_release(&old_card, &update).await, CardRelease::From);
    assert_eq!(CardRelease::From.as_str(), "from");
    let mut progress: Vec<f64> = Vec::new();
    let logs = Logs::default();
    let log = logs.sink();
    let mut on_progress = |current: u64, total: u64| {
        progress.push(current as f64 / total as f64);
        Ok(())
    };
    let result = update_project_plus_card(UpdateProjectPlusCard {
        on_progress: Some(&mut on_progress),
        log: Some(&log),
        ..UpdateProjectPlusCard::new(&old_card, &new_card, &update)
    })
    .await
    .unwrap();
    assert_eq!(result, CardUpdateResult::Updated);
    assert_eq!(result.as_str(), "updated");
    assert_eq!(card_release(&old_card, &update).await, CardRelease::To);
    assert_eq!(read_on_card(&old_card, "/Project+/NETPLAY.GCT").as_deref(), Some(NEW_CODES));
    assert_eq!(read_on_card(&old_card, "/Project+/pf/fighter/knuckles/FitKnuckles09.pac"), Some(new_fighter()));
    assert_eq!(read_on_card(&old_card, "/DO NOT USE THIS BUILD ON WII.txt").as_deref(), Some(ADDED));
    assert_eq!(read_on_card(&old_card, "/Project+/pf/plugins/Physics.rel"), None);
    assert_eq!(read_on_card(&old_card, "/apps/project+/boot.dol"), None);
    // Not in the update: the player's file and the game's replay stay.
    assert_eq!(read_on_card(&old_card, "/Project+/pf/fighter/mario/FitMario00.pac"), Some(players_own()));
    assert_eq!(read_on_card(&old_card, "/Project+/rp/rp_261019_1200_00.bin").as_deref(), Some(&b"a replay"[..]));
    assert_eq!(progress[progress.len() - 1], 1.0);
    assert!(logs.lines().join("\n").contains("3 files written, 2 removed"), "{:?}", logs.lines());
    assert!(!exists(&format!("{old_card}.update.partial")));
    let mut vol = Fat32Volume::open(&old_card).unwrap();
    assert_eq!(vol.check(), Vec::<String>::new());
    vol.close().unwrap();
}

#[tokio::test]
async fn leaves_a_card_that_is_already_on_the_release_alone() {
    let (_dir, old_card, new_card) = cards();
    let update = update();
    update_project_plus_card(UpdateProjectPlusCard::new(&old_card, &new_card, &update)).await.unwrap();
    let before = read(&old_card);
    assert_eq!(
        update_project_plus_card(UpdateProjectPlusCard::new(&old_card, &new_card, &update)).await.unwrap(),
        CardUpdateResult::Current
    );
    assert!(read(&old_card) == before);
}

#[tokio::test]
async fn leaves_a_card_on_neither_release_alone() {
    let (dir, _old_card, new_card) = cards();
    let update = update();
    let other = dir.join(&["other.raw"]);
    card(&other, &[("/Project+/NETPLAY.GCT", b"a player's own codeset")]);
    let before = read(&other);
    let logs = Logs::default();
    let log = logs.sink();
    let result = update_project_plus_card(UpdateProjectPlusCard { log: Some(&log), ..UpdateProjectPlusCard::new(&other, &new_card, &update) })
        .await
        .unwrap();
    assert_eq!(result, CardUpdateResult::Other);
    assert_eq!(result.as_str(), "other");
    assert!(read(&other) == before);
    assert!(logs.lines().join("\n").contains("left as it is"), "{:?}", logs.lines());
}

#[tokio::test]
async fn does_not_touch_the_card_when_the_new_releases_files_are_not_the_expected_ones() {
    let (dir, old_card, _new_card) = cards();
    let update = update();
    let wrong = dir.join(&["wrong.raw"]);
    card(
        &wrong,
        &[
            ("/Project+/NETPLAY.GCT", NEW_CODES),
            ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", &pattern(2900, 9)),
            ("/DO NOT USE THIS BUILD ON WII.txt", ADDED),
        ],
    );
    let before = read(&old_card);
    let err = update_project_plus_card(UpdateProjectPlusCard::new(&old_card, &wrong, &update)).await.unwrap_err();
    assert!(err.message.contains("FitKnuckles09.pac is not the expected file"), "{}", err.message);
    assert!(read(&old_card) == before);
    assert!(!exists(&format!("{old_card}.update.partial")));
}

// describe("PPLUS_CARD_UPDATES")

#[test]
fn has_the_update_to_the_pinned_release_whose_probe_is_one_of_the_files_it_writes() {
    let update = card_update_to(crate::PPLUS_RELEASE_VERSION).expect("the update to the pinned release");
    assert_eq!(update.write.iter().find(|w| w.path == update.probe.path).map(|w| w.sha256.as_str()), Some(update.probe.to.as_str()));
    assert_ne!(update.probe.from, update.probe.to);
}

#[test]
fn lists_every_path_once_in_absolute_form() {
    for update in pplus_card_updates() {
        let paths: Vec<&str> = update.write.iter().map(|w| w.path.as_str()).chain(update.remove.iter().map(String::as_str)).collect();
        let unique: std::collections::BTreeSet<&str> = paths.iter().copied().collect();
        assert_eq!(unique.len(), paths.len());
        for p in paths {
            assert!(p.starts_with('/'));
        }
    }
}
