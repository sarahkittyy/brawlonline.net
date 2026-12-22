//! Cases of src/target_stages.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::netplay_menu::CardFile;
use ppo_dolphin_mods::target_stages::*;

use crate::common::{make_card, TempDir};

const LIST: &[u8] = b"ASLS\x00\x01\x00\x0c\x00\x00\x00\x00Break_the_Targets\x00";

/// A codeset with StageFiles.asm's `lis r7, 0x80B2; ori r7, r7, 0xEC03` in it.
const CODES: &[u8] = b"\x00\xd0\xc0\xde\x00\xd0\xc0\xde\x3c\xe0\x80\xb2\x60\xe7\xec\x03\xf0\x00\x00\x00";

fn card(dir: &TempDir, files: &[(&str, &[u8])]) -> String {
    let image = dir.join(&["card.raw"]);
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (*p, d.to_vec())).collect();
    make_card(&image, &files);
    image
}

fn fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    crate::common::rt().block_on(target_stage_fix(image, folder, log))
}

// vBrawl V4: 38.asl, no tBreak folder, and no FitLink.pac (the disc has it).
#[test]
fn gives_every_fighter_the_card_s_break_the_targets_list() {
    let dir = TempDir::new("target-stages-");
    let image = card(
        &dir,
        &[
            ("/vBrawl/BOOST.GCT", CODES),
            ("/vBrawl/pf/stage/stageslot/38.asl", LIST),
            ("/vBrawl/pf/fighter/toonlink/FitToonLink.pac", b"moveset"),
            ("/vBrawl/pf/fighter/newcomer/FitNewComer.pac", b"moveset"),
            ("/vBrawl/pf/fighter/newcomer/FitNewComer00.pac", b"costume"),
        ],
    );
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = logs.clone();
    let files = fix(&image, "vBrawl", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))));
    assert_eq!(files.len(), 47);
    assert!(files.iter().all(|f| f.data == LIST && is_target_stage_file(&f.sd_path, "vBrawl")));
    for name in ["Link", "ToonLink", "PokeTrainer", "NewComer"] {
        let path = format!("/vBrawl/pf/stage/stageslot/tBreak/{name}.asl");
        assert_eq!(files.iter().filter(|f| f.sd_path == path).count(), 1, "{name}");
    }
    assert_eq!(
        logs.lock().unwrap().join("\n"),
        "vBrawl's card has no Break the Targets list for 47 fighters: the copy has 38.asl under their names"
    );
}

#[test]
fn keeps_the_lists_a_card_has() {
    let dir = TempDir::new("target-stages-");
    let image = card(
        &dir,
        &[
            ("/Project+/BOOST.GCT", CODES),
            ("/Project+/pf/stage/stageslot/38.asl", LIST),
            ("/Project+/pf/stage/stageslot/tBreak/MARIO.ASL", b"own"),
        ],
    );
    let files = fix(&image, "Project+", None);
    assert_eq!(files.len(), 45);
    assert!(!files.iter().any(|f| f.sd_path.to_ascii_lowercase().ends_with("/mario.asl")));
}

#[test]
fn leaves_cards_that_need_no_lists_alone() {
    let dir = TempDir::new("target-stages-");
    let image = card(
        &dir,
        &[
            // REX: 38.asl, and codes that never read a list per fighter.
            ("/rex_/BOOST.GCT", b"\x00\xd0\xc0\xde\x00\xd0\xc0\xde\xf0\x00\x00\x00"),
            ("/rex_/pf/stage/stageslot/38.asl", LIST),
            ("/None/BOOST.GCT", CODES),
            ("/None/pf/stage/stageslot/01.asl", LIST),
            ("/Empty/BOOST.GCT", CODES),
            ("/Empty/pf/stage/stageslot/38.asl", b"ASLS\x00\x00\x00\x08\x00"),
        ],
    );
    assert_eq!(fix(&image, "rex_", None), vec![]);
    assert_eq!(fix(&image, "None", None), vec![]);
    assert_eq!(fix(&image, "Empty", None), vec![]);
    assert_eq!(fix(&image, "vBrawl", None), vec![]);
    assert_eq!(fix(&dir.join(&["none.raw"]), "vBrawl", None), vec![]);
}

#[test]
fn tells_its_files_from_the_card_s_others() {
    assert!(is_target_stage_file("/vBrawl/pf/stage/stageslot/tBreak/Mario.asl", "vBrawl"));
    assert!(!is_target_stage_file("/vBrawl/pf/stage/stageslot/38.asl", "vBrawl"));
    assert!(!is_target_stage_file("/vBrawl/pf/stage/stageslot/tBreak/Mario.asl", "Cobalt"));
}
