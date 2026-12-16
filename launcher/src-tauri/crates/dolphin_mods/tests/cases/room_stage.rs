//! Cases of src/room_stage.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::netplay_menu::CardFile;
use ppo_dolphin_mods::room_stage::*;

use crate::common::{make_card, TempDir};

/// An ASL file: "ASLS", the count, the names' offset (0x20 here), then {buttons, name offset} per entry.
fn asl(entries: &[(u16, &str)]) -> Vec<u8> {
    let mut head = vec![0u8; 0x20];
    head[..4].copy_from_slice(b"ASLS");
    head[4..6].copy_from_slice(&(entries.len() as u16).to_be_bytes());
    head[6..8].copy_from_slice(&0x20u16.to_be_bytes());
    let mut names = Vec::new();
    let mut at = 0u16;
    for (i, (buttons, name)) in entries.iter().enumerate() {
        head[8 + 4 * i..10 + 4 * i].copy_from_slice(&buttons.to_be_bytes());
        head[10 + 4 * i..12 + 4 * i].copy_from_slice(&at.to_be_bytes());
        names.extend_from_slice(name.as_bytes());
        names.push(0);
        at += name.len() as u16 + 1;
    }
    head.extend(names);
    head
}

/// A STEX param: its strings (tracklist, stage file, module) at 0x2C, the stage file's offset at +0x1C, the module's at +0x20.
fn stex(tracklist: &str, file: &str, module: &str) -> Vec<u8> {
    let mut head = vec![0u8; 0x2c];
    head[..4].copy_from_slice(b"STEX");
    head[4..8].copy_from_slice(&0x2cu32.to_be_bytes());
    let strings = format!("{tracklist}\0{file}\0{module}\0").into_bytes();
    head[8..12].copy_from_slice(&(0x2c + strings.len() as u32).to_be_bytes());
    head[0x1c..0x20].copy_from_slice(&(tracklist.len() as u32 + 1).to_be_bytes());
    head[0x20..0x24].copy_from_slice(&((tracklist.len() + 1 + file.len() + 1) as u32).to_be_bytes());
    head.extend(strings);
    head
}

fn room_asl() -> Vec<u8> {
    asl(&[(0, "Training"), (0x40, "Training_L"), (0x10, "Training_Z")])
}
fn training() -> Vec<u8> {
    stex("Training_Room", "TRAININGROOM", "st_mansion.rel")
}
fn training_z() -> Vec<u8> {
    stex("Training_Room", "TRAININGROOM_Z_BF", "st_battle_noshadowrotate.rel")
}
fn hammer() -> Vec<u8> {
    stex("Hammer_Express", "HAMMEREXPRESS", "st_hammerexpress.rel")
}
// R+'s own Online Training (2026-12-10): Brawl's stage file name and module, its own STGONLINETRAINING.pac on the card.
fn online_training() -> Vec<u8> {
    stex("Menu", "ONLINETRAINING", "st_otrain.rel")
}

// describe("the room's stage files")

#[test]
fn reads_an_asl_s_names_and_a_param_s_stage_file() {
    assert_eq!(asl_names(&room_asl()), ["Training", "Training_L", "Training_Z"]);
    assert_eq!(asl_names(b"nope"), Vec::<String>::new());
    assert_eq!(stex_stage_file(&training()).as_deref(), Some("TRAININGROOM"));
    assert_eq!(stex_stage_file(&hammer()).as_deref(), Some("HAMMEREXPRESS"));
    assert_eq!(stex_stage_file(&[0u8; 0x40]), None);
}

// describe("roomStageFix")

struct Cards {
    root: TempDir,
    n: std::cell::Cell<usize>,
}

impl Cards {
    fn new() -> Cards {
        Cards { root: TempDir::new("room-stage-"), n: std::cell::Cell::new(0) }
    }

    fn card(&self, files: &[(String, Vec<u8>)]) -> String {
        let n = self.n.get();
        self.n.set(n + 1);
        let image = self.root.join(&[&format!("card-{n}.raw")]);
        let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (p.as_str(), d.clone())).collect();
        make_card(&image, &refs);
        image
    }
}

/// `{ ...a, ...b }`: b's keys replace a's in place, new ones at the end.
fn with(a: &[(String, Vec<u8>)], b: &[(&str, Vec<u8>)]) -> Vec<(String, Vec<u8>)> {
    let mut out = a.to_vec();
    for (k, v) in b {
        match out.iter_mut().find(|(p, _)| p == k) {
            Some(e) => e.1 = v.clone(),
            None => out.push(((*k).to_owned(), v.clone())),
        }
    }
    out
}

// Raturdays' card: the room's ASL and params, no Training Room stage file, Hammer Express's files.
fn raturdays() -> Vec<(String, Vec<u8>)> {
    with(
        &[],
        &[
            ("/rex_/pf/stage/stageslot/37.asl", room_asl()),
            ("/rex_/pf/stage/stageinfo/Training.param", training()),
            ("/rex_/pf/stage/stageinfo/Training_L.param", training()),
            ("/rex_/pf/stage/stageinfo/Training_Z.param", training_z()),
            ("/rex_/pf/stage/stageinfo/Hammer_Express.param", hammer()),
            ("/rex_/pf/stage/melee/STGHAMMEREXPRESS.PAC", b"stage".to_vec()),
        ],
    )
}

type Logs = Arc<Mutex<Vec<String>>>;

fn logger() -> (Logs, Option<Arc<dyn Fn(&str) + Send + Sync>>) {
    let logs: Logs = Arc::default();
    let l = logs.clone();
    (logs, Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))))
}

fn fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    crate::common::rt().block_on(room_stage_fix(image, folder, log))
}

#[test]
fn plays_the_room_on_hammer_express_on_a_card_without_the_training_room_s_files() {
    let cards = Cards::new();
    let (logs, log) = logger();
    let f = fix(&cards.card(&raturdays()), "rex_", log);
    assert_eq!(
        f.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(),
        [
            "/rex_/pf/stage/stageinfo/Training.param",
            "/rex_/pf/stage/stageinfo/Training_L.param",
            "/rex_/pf/stage/stageinfo/Training_Z.param",
        ]
    );
    assert!(f.iter().all(|f| f.data == hammer()));
    assert!(logs.lock().unwrap().join("\n").contains("plays the room on Hammer_Express"));
}

#[test]
fn plays_the_room_on_the_card_s_own_online_training_when_it_ships_one() {
    let cards = Cards::new();
    let (logs, log) = logger();
    let rplus = cards.card(&with(
        &raturdays(),
        &[
            ("/rex_/pf/stage/stageinfo/Online_Training.param", online_training()),
            ("/rex_/pf/stage/melee/STGONLINETRAINING.pac", b"stage".to_vec()),
        ],
    ));
    let f = fix(&rplus, "rex_", log);
    assert_eq!(f.len(), 3);
    assert!(f.iter().all(|f| f.data == online_training()));
    assert!(logs.lock().unwrap().join("\n").contains("plays the room on Online_Training"));
    // Its param without the stage file: Hammer Express, as before.
    let no_file = cards.card(&with(&raturdays(), &[("/rex_/pf/stage/stageinfo/Online_Training.param", online_training())]));
    assert!(fix(&no_file, "rex_", None).iter().all(|f| f.data == hammer()));
}

#[test]
fn leaves_a_card_alone_whose_room_has_its_files_has_no_room_asl_or_has_no_hammer_express() {
    let cards = Cards::new();
    // REX 0.5: the Training Room's file.
    let rex = cards.card(&with(&raturdays(), &[("/rex_/pf/stage/melee/STGTRAININGROOM.pac", b"stage".to_vec())]));
    assert_eq!(fix(&rex, "rex_", None), vec![]);
    // Cobalt: only the Training Room's substages' files.
    let cobalt = cards.card(&with(&raturdays(), &[("/rex_/pf/stage/melee/STGTRAININGROOM_01_P+.pac", b"stage".to_vec())]));
    assert_eq!(fix(&cobalt, "rex_", None), vec![]);
    // vBrawl: no room ASL (the disc's Online Training).
    let vbrawl = cards.card(&with(&[], &[("/vBrawl/pf/stage/melee/STGHAMMEREXPRESS.PAC", b"stage".to_vec())]));
    assert_eq!(fix(&vbrawl, "vBrawl", None), vec![]);
    let no_hammer = cards.card(&with(&raturdays(), &[("/rex_/pf/stage/stageinfo/Hammer_Express.param", training())]));
    assert_eq!(fix(&no_hammer, "rex_", None), vec![]);
    assert_eq!(fix(&cards.root.join(&["missing.raw"]), "rex_", None), vec![]);
}
