//! Cases of src/costume_files.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::costume_files::*;
use ppo_dolphin_mods::netplay_menu::CardFile;

use crate::common::{make_card, TempDir};

const EX: &str = "/Cobalt/pf/BrawlEx";

/// A CSSSlot file: +0x0C `flags`, +0x10 the kind, the costumes from +0x20, 0x0C at their end.
fn slot(flags: u8, kind: u8, costumes: &[(u8, u8)]) -> Vec<u8> {
    let mut d = vec![0u8; 0x20];
    d[..4].copy_from_slice(b"CSSC");
    d[0x0f] = flags;
    d[0x10] = kind;
    d.extend(costumes.iter().flat_map(|c| [c.0, c.1]));
    d.extend([0x0c, 0, 0, 0]);
    d
}

fn fighter(pac: &str) -> Vec<u8> {
    let mut d = vec![0u8; 0x100];
    d[0x30..0x30 + pac.len()].copy_from_slice(pac.as_bytes());
    d
}

fn roster(ids: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 0x10];
    d.extend(ids);
    d
}

fn card(dir: &TempDir, files: Vec<(String, Vec<u8>)>) -> String {
    let image = dir.join(&["card.raw"]);
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (p.as_str(), d.clone())).collect();
    make_card(&image, &files);
    image
}

fn fix(image: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    crate::common::rt().block_on(costume_file_fix(image, "Cobalt", log))
}

fn paths(files: &[CardFile]) -> Vec<(&str, &[u8])> {
    files.iter().map(|f| (f.sd_path.as_str(), f.data.as_slice())).collect()
}

#[test]
fn reads_a_slot_s_costumes_and_kind() {
    let d = slot(0, 0x24, &[(1, 0), (9, 40)]);
    assert_eq!(costume_list(&d), [(1, 0), (9, 40)]);
    assert_eq!(costume_list(&[0; 4]), []);
    // Brawl's ids have the kind in the file; an added id is its own kind, unless the file says it names one.
    assert_eq!(slot_kind(0x20, &d), Some(0x24));
    assert_eq!(slot_kind(0x6b, &d), Some(0x6b));
    assert_eq!(slot_kind(0x6b, &slot(3, 0x24, &[])), Some(0x24));
    assert_eq!(slot_kind(0x20, &[0; 4]), None);
}

#[test]
fn takes_the_nearest_costume_of_the_same_colour() {
    let list = [(9, 5), (3, 6), (9, 34), (1, 35), (8, 39), (9, 40), (10, 41)];
    assert_eq!(stand_in(&list, 5, |n| n != 40), Some(2));
    assert_eq!(stand_in(&list, 5, |n| n != 40 && n != 34), Some(0));
    assert_eq!(stand_in(&list, 5, |n| n == 39 || n == 41), Some(4));
    assert_eq!(stand_in(&list, 5, |_| false), None);
}

// Cobalt X 1.35.2's white Lucario (CSS id 0x20, kind 0x24), and an added character (an id from 0x3F on).
#[test]
fn puts_another_costume_under_a_missing_one_s_name() {
    let dir = TempDir::new("costume-files-");
    let image = card(
        &dir,
        vec![
            (format!("{EX}/CSSRoster.dat"), roster(&[0x20, 0x6b, 0x20])),
            // 5 is on Brawl's disc.
            (format!("{EX}/CSSSlotConfig/CSSSlot20.dat"), slot(0, 0x24, &[(9, 5), (9, 34), (8, 39), (9, 40)])),
            (format!("{EX}/CSSSlotConfig/CSSSlot6B.dat"), slot(0, 0x04, &[(8, 0), (1, 3), (6, 23)])),
            (format!("{EX}/FighterConfig/Fighter6B.dat"), fighter("bayonetta/FitBayonetta.pac")),
            ("/Cobalt/pf/fighter/lucario/FitLucario34.pac".into(), b"white".to_vec()),
            ("/Cobalt/pf/fighter/lucario/fitlucario39.pac".into(), b"39".to_vec()),
            ("/Cobalt/pf/fighter/bayonetta/FitBayonetta00.pac".into(), b"00".to_vec()),
            ("/Cobalt/pf/fighter/bayonetta/FitBayonetta23.pac".into(), b"23".to_vec()),
        ],
    );
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = logs.clone();
    let f = fix(&image, Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))));
    assert_eq!(
        paths(&f),
        [
            ("/Cobalt/pf/fighter/lucario/FitLucario40.pac", b"white".as_slice()),
            ("/Cobalt/pf/fighter/bayonetta/FitBayonetta03.pac", b"00".as_slice()),
        ]
    );
    assert_eq!(logs.lock().unwrap()[0], "Cobalt's lucario lists costume 4 and has no FitLucario40.pac: the copy has FitLucario34.pac under its name");
}

// Cobalt X 1.35.2's Bayonetta: slot 0x6B is on the roster, slot 0x39 plays her too and is the one the match reads.
#[test]
fn goes_by_the_first_slot_of_the_character_as_far_as_the_picked_one_goes() {
    let dir = TempDir::new("costume-files-");
    let files = |first: &[(u8, u8)]| {
        vec![
            (format!("{EX}/CSSRoster.dat"), roster(&[0x6b])),
            (format!("{EX}/CSSSlotConfig/CSSSlot39.dat"), slot(3, 0x6b, first)),
            (format!("{EX}/CSSSlotConfig/CSSSlot6B.dat"), slot(0, 0x04, &[(8, 0), (9, 24)])),
            (format!("{EX}/FighterConfig/Fighter6B.dat"), fighter("bayonetta/FitBayonetta.pac")),
            ("/Cobalt/pf/fighter/bayonetta/FitBayonetta00.pac".into(), b"00".to_vec()),
            ("/Cobalt/pf/fighter/bayonetta/FitBayonetta23.pac".into(), b"23".to_vec()),
        ]
    };
    assert_eq!(fix(&card(&dir, files(&[(1, 0), (1, 23), (2, 24)])), None), vec![]);
    let other = TempDir::new("costume-files-");
    let f = fix(&card(&other, files(&[(1, 0), (1, 25), (2, 24)])), None);
    assert_eq!(paths(&f), [("/Cobalt/pf/fighter/bayonetta/FitBayonetta25.pac", b"00".as_slice())]);
}

#[test]
fn leaves_whole_lists_and_characters_nobody_can_pick_alone() {
    let dir = TempDir::new("costume-files-");
    let image = card(
        &dir,
        vec![
            (format!("{EX}/CSSRoster.dat"), roster(&[0x20, 0x12, 0x51])),
            (format!("{EX}/CSSSlotConfig/CSSSlot20.dat"), slot(0, 0x24, &[(9, 5), (9, 34)])),
            ("/Cobalt/pf/fighter/lucario/FitLucario34.pac".into(), b"34".to_vec()),
            // Game & Watch: one file for a range of numbers.
            (format!("{EX}/CSSSlotConfig/CSSSlot12.dat"), slot(0, 0x14, &[(0, 0), (1, 14)])),
            ("/Cobalt/pf/fighter/gamewatch/FitGameWatch00.pac".into(), b"gw".to_vec()),
            // A character with no costume on the card.
            (format!("{EX}/CSSSlotConfig/CSSSlot51.dat"), slot(0, 0, &[(0, 0)])),
            (format!("{EX}/FighterConfig/Fighter51.dat"), fighter("sol/FitSol.pac")),
            // Not on the roster.
            (format!("{EX}/CSSSlotConfig/CSSSlot47.dat"), slot(0, 0x47, &[(0, 0), (1, 10)])),
            (format!("{EX}/FighterConfig/Fighter47.dat"), fighter("royspecial/FitRoySpecial.pac")),
            ("/Cobalt/pf/fighter/royspecial/FitRoySpecial00.pac".into(), b"roy".to_vec()),
        ],
    );
    assert_eq!(fix(&image, None), vec![]);
    let bare = TempDir::new("costume-files-");
    assert_eq!(fix(&card(&bare, vec![("/Cobalt/pf/fighter/lucario/FitLucario34.pac".into(), b"34".to_vec())]), None), vec![]);
    assert_eq!(fix(&bare.join(&["none.raw"]), None), vec![]);
}
