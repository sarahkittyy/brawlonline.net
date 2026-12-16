//! Cases of src/stage_substages.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::netplay_menu::CardFile;
use ppo_dolphin_mods::stage_substages::*;

use crate::common::{make_card, TempDir};

#[derive(Default)]
struct Opts {
    flags: Option<u16>,
    kind: Option<u8>,
    range: Option<u8>,
}

/// A STEX param as Cobalt X's: flags +0x14, operation type +0x16, range +0x17, the substages' offsets from +0x2C.
fn stex(file: &str, subs: &[&str], opts: Opts) -> Vec<u8> {
    let strings = 0x2c + 4 * subs.len();
    let mut head = vec![0u8; strings];
    head[..4].copy_from_slice(b"STEX");
    head[4..8].copy_from_slice(&(strings as u32).to_be_bytes());
    let mut names = vec!["Tracklist", file, "st_module.rel"];
    names.extend_from_slice(subs);
    let mut offsets = Vec::new();
    let mut at = 0u32;
    for n in &names {
        offsets.push(at);
        at += n.len() as u32 + 1;
    }
    let body: Vec<u8> = names.iter().flat_map(|n| format!("{n}\0").into_bytes()).collect();
    head[8..12].copy_from_slice(&((strings + body.len()) as u32).to_be_bytes());
    head[0x14..0x16].copy_from_slice(&opts.flags.unwrap_or(0).to_be_bytes());
    head[0x16] = opts.kind.unwrap_or(1);
    head[0x17] = opts.range.unwrap_or(subs.len() as u8);
    head[0x1c..0x20].copy_from_slice(&offsets[1].to_be_bytes());
    head[0x20..0x24].copy_from_slice(&offsets[2].to_be_bytes());
    for i in 0..subs.len() {
        head[0x2c + 4 * i..0x30 + 4 * i].copy_from_slice(&offsets[3 + i].to_be_bytes());
    }
    head.extend(body);
    head
}

const SUBS: [&str; 6] = ["00_Gekko", "01_Ray", "02_Rex", "03_Mesa_Gekko", "04_Mesa_Ray", "05_Mesa_Rex"];

fn moses_r() -> Vec<u8> {
    stex("SHADOWMOSES_R_CS", &SUBS, Opts::default())
}

// describe("stexSubstages")

#[test]
fn reads_the_stage_file_and_its_random_substages() {
    assert_eq!(
        stex_substages(&moses_r()),
        Some(StexSubstages { file: "SHADOWMOSES_R_CS".into(), random: true, range: 6, substages: SUBS.iter().map(|s| (*s).to_owned()).collect() })
    );
    let random = |o: Opts| stex_substages(&stex("X", &["a"], o)).map(|s| s.random);
    assert_eq!(random(Opts { kind: Some(0), range: Some(0), ..Opts::default() }), Some(false));
    assert_eq!(random(Opts { kind: Some(0xff), ..Opts::default() }), Some(false));
    assert_eq!(random(Opts { flags: Some(0x20), ..Opts::default() }), Some(false));
    assert_eq!(random(Opts { flags: Some(0x08), ..Opts::default() }), Some(false));
    assert_eq!(stex_substages(&[0u8; 0x40]), None);
}

// describe("substageFix")

struct Cards {
    root: TempDir,
    n: std::cell::Cell<usize>,
}

impl Cards {
    fn new() -> Cards {
        Cards { root: TempDir::new("stage-subs-"), n: std::cell::Cell::new(0) }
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

// Cobalt X 1.35: Shadow_Moses_R.param picks one of six, the card has five.
fn cobalt() -> Vec<(String, Vec<u8>)> {
    let mut out = vec![("/Cobalt/pf/stage/stageinfo/Shadow_Moses_R.param".to_owned(), moses_r())];
    for s in &SUBS[..5] {
        out.push((format!("/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_{}.pac", s.to_uppercase()), format!("stage {s}").into_bytes()));
    }
    out
}

fn fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    crate::common::rt().block_on(substage_fix(image, folder, log))
}

#[test]
fn puts_the_nearest_variant_under_a_missing_random_variant_s_name() {
    let cards = Cards::new();
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = logs.clone();
    let f = fix(&cards.card(&cobalt()), "Cobalt", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))));
    assert_eq!(f.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(), ["/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac"]);
    assert_eq!(f[0].data, b"stage 04_Mesa_Ray");
    assert!(logs.lock().unwrap().join("\n").contains("Shadow_Moses_R.param can pick STGSHADOWMOSES_R_CS_05_Mesa_Rex.pac"));
}

#[test]
fn takes_the_next_one_when_the_first_is_missing() {
    let cards = Cards::new();
    let files: Vec<_> = cobalt().into_iter().filter(|(p, _)| p != "/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_00_GEKKO.pac").collect();
    let f = fix(&cards.card(&files), "Cobalt", None);
    assert_eq!(
        f.iter().map(|f| (f.sd_path.as_str(), String::from_utf8(f.data.clone()).unwrap())).collect::<Vec<_>>(),
        [
            ("/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_00_GEKKO.pac", "stage 01_Ray".to_owned()),
            ("/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac", "stage 04_Mesa_Ray".to_owned()),
        ]
    );
}

#[test]
fn leaves_complete_absent_non_random_and_disc_stages_alone() {
    let cards = Cards::new();
    let mut whole = cobalt();
    whole.push(("/Cobalt/pf/stage/melee/STGSHADOWMOSES_R_CS_05_MESA_REX.pac".into(), b"stage".to_vec()));
    assert_eq!(fix(&cards.card(&whole), "Cobalt", None), vec![]);
    // Raturdays: a stage taken off the card, its param kept.
    let gone = cards.card(&[("/rex_/pf/stage/stageinfo/Wuhu_Island.param".into(), stex("WUHUISLAND", &["01_DAY", "02_NIGHT"], Opts::default()))]);
    assert_eq!(fix(&gone, "rex_", None), vec![]);
    let fixed = cards.card(&[
        ("/rex_/pf/stage/stageinfo/Sub.param".into(), stex("SUB", &["1-1", "1-2"], Opts { kind: Some(0), range: Some(0), ..Opts::default() })),
        ("/rex_/pf/stage/melee/STGSUB_1-1.pac".into(), b"stage".to_vec()),
    ]);
    assert_eq!(fix(&fixed, "rex_", None), vec![]);
    let disc = cards.card(&[
        ("/rex_/pf/stage/stageinfo/Metal.param".into(), stex("METALGEAR", &["00", "01", "02"], Opts::default())),
        ("/rex_/pf/stage/melee/STGMETALGEAR_00.pac".into(), b"stage".to_vec()),
    ]);
    assert_eq!(fix(&disc, "rex_", None), vec![]);
    assert_eq!(fix(&cards.root.join(&["missing.raw"]), "Cobalt", None), vec![]);
}
