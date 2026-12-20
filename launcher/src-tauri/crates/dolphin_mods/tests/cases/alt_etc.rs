//! Cases of src/alt_etc.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::alt_etc::*;
use ppo_dolphin_mods::netplay_menu::CardFile;

use crate::common::{make_card, TempDir};

fn card(dir: &TempDir, name: &str, files: &[(&str, &[u8])]) -> String {
    let image = dir.join(&[&format!("{name}.raw")]);
    let files: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, d)| (*p, d.to_vec())).collect();
    make_card(&image, &files);
    image
}

fn fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    crate::common::rt().block_on(alt_etc_fix(image, folder, log))
}

#[test]
fn reads_a_costume_s_etc_file_name() {
    assert_eq!(costume_etc_name("FitZeroEtc04.pac"), Some("Zero"));
    assert_eq!(costume_etc_name("fitpyraetc00.PAC"), Some("pyra"));
    assert_eq!(costume_etc_name("FitZeroEtc.pac"), None);
    assert_eq!(costume_etc_name("FitZeroEtcAltZ.pac"), None);
    assert_eq!(costume_etc_name("FitZero04.pac"), None);
    assert_eq!(costume_etc_name("FitEtc04.pac"), None);
    assert_eq!(costume_etc_name("FitZéroEtc04.pac"), None);
}

// Cobalt X 1.35.2's Zero: an Etc file per costume, FitZeroAltZ.pac, no FitZeroEtcAltZ.pac, no AltR.
#[test]
fn puts_the_first_etc_under_a_missing_alt_etc_name() {
    let dir = TempDir::new("alt-etc-");
    let image = card(
        &dir,
        "cobalt",
        &[
            ("/Cobalt/pf/fighter/zero/FitZero.pac", b"moveset"),
            ("/Cobalt/pf/fighter/zero/FitZeroEtc04.pac", b"etc 04"),
            ("/Cobalt/pf/fighter/zero/FitZeroEtc00.pac", b"etc 00"),
            ("/Cobalt/pf/fighter/zero/FitZeroAltZ.pac", b"alt z"),
        ],
    );
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = logs.clone();
    let f = fix(&image, "Cobalt", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))));
    assert_eq!(f.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(), ["/Cobalt/pf/fighter/zero/FitZeroEtcAltZ.pac"]);
    assert_eq!(f[0].data, b"etc 00");
    assert_eq!(
        logs.lock().unwrap().join("\n"),
        "Cobalt's zero has an AltZ costume and no FitZeroEtcAltZ.pac: the copy has FitZeroEtc00.pac under its name"
    );
}

#[test]
fn leaves_whole_sets_one_etc_fighters_and_fighters_without_alts_alone() {
    let dir = TempDir::new("alt-etc-");
    let image = card(
        &dir,
        "whole",
        &[
            // Link: both alts with their Etc files (any case).
            ("/Cobalt/pf/fighter/link/FitLinkEtc00.pac", b"etc"),
            ("/Cobalt/pf/fighter/link/FitLinkAltZ.pac", b"alt"),
            ("/Cobalt/pf/fighter/link/fitlinkaltr.pac", b"alt"),
            ("/Cobalt/pf/fighter/link/FitLinkEtcAltZ.pac", b"etc"),
            ("/Cobalt/pf/fighter/link/FITLINKETCALTR.PAC", b"etc"),
            // Mario: one Etc file for every costume.
            ("/Cobalt/pf/fighter/mario/FitMarioEtc.pac", b"etc"),
            ("/Cobalt/pf/fighter/mario/FitMarioAltZ.pac", b"alt"),
            // Lucas: an Etc per costume, no alt costume.
            ("/Cobalt/pf/fighter/lucas/FitLucasEtc00.pac", b"etc"),
        ],
    );
    assert_eq!(fix(&image, "Cobalt", None), vec![]);
    assert_eq!(fix(&image, "rex_", None), vec![]);
    assert_eq!(fix(&dir.join(&["none.raw"]), "Cobalt", None), vec![]);
}
