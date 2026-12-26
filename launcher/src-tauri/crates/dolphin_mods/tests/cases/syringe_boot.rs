//! Cases of src/syringe_boot.rs.

use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::syringe_boot::*;

use crate::common::{make_card, TempDir};

const HEADER: &[u8] = b"\x00\xd0\xc0\xde\x00\xd0\xc0\xde";
const END: &[u8] = b"\xf0\x00\x00\x00\x00\x00\x00\x00";
/// BrawlEx's slot table's place, with its heap.
const BRAWLEX: &[u8] = b"\x80\xb8\x45\x00\x81\x7b\xa5\xa0";

fn gct(parts: &[&[u8]]) -> Vec<u8> {
    [HEADER, &parts.concat(), END].concat()
}

fn fix(files: &[(&str, Vec<u8>)], folder: &str) -> (Vec<String>, Vec<Vec<u8>>, String) {
    let dir = TempDir::new("syringe-boot-");
    let image = dir.join(&["card.raw"]);
    make_card(&image, files);
    let logs: Arc<Mutex<Vec<String>>> = Arc::default();
    let l = logs.clone();
    let log: Arc<dyn Fn(&str) + Send + Sync> = Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()));
    let made = crate::common::rt().block_on(syringe_fix(&image, folder, Some(log)));
    let text = logs.lock().unwrap().join("\n");
    (made.iter().map(|f| f.sd_path.clone()).collect(), made.into_iter().map(|f| f.data).collect(), text)
}

// Brawl Minus 5.1.5: one codeset, BrawlEx and no Syringe.
#[test]
fn a_card_without_syringe_gets_its_codes_and_core() {
    let codes = gct(&[BRAWLEX]);
    let (paths, data, log) = fix(&[("/Minusery/RSBE01.GCT", codes.clone()), ("/Minusery/pf/menu2/a.pac", vec![1])], "Minusery");
    assert_eq!(paths, ["/Minusery/RSBE01.GCT", "/Minusery/pf/module/sy_core.rel"]);
    assert_eq!(data[0], [HEADER, BRAWLEX, BOOT_CODES, END].concat());
    assert_eq!(data[1], SY_CORE);
    assert_eq!(log, "Minusery's codes load no plugins: the copy has Syringe's codes in /Minusery/RSBE01.GCT");
    // Once on the card, they are not added again.
    assert_eq!(with_syringe(&data[0]), None);
}

#[test]
fn every_other_card_is_left_alone() {
    let with = gct(&[BRAWLEX, b"Syringe\0"]);
    let without = gct(&[BRAWLEX]);
    let cards: [&[(&str, Vec<u8>)]; 4] = [
        // Cobalt, REX: Syringe is there
        &[("/Mod/NETPLAY.GCT", with.clone()), ("/Mod/RSBE01.GCT", with.clone())],
        // one of the two has it
        &[("/Mod/NETPLAY.GCT", without.clone()), ("/Mod/RSBE01.GCT", with)],
        // no BrawlEx where P+Ex has it: Syringe's heap would be in another's place
        &[("/Mod/RSBE01.GCT", gct(&[b"\x04\x00\x00\x00\x00\x00\x00\x00"]))],
        &[("/Mod/pf/menu2/a.pac", vec![1])],
    ];
    for card in cards {
        assert_eq!(fix(card, "Mod"), (vec![], vec![], String::new()));
    }
}

#[test]
fn a_code_where_syringe_hooks_or_no_room_leaves_it_out() {
    // C2 and 04 at 0x800180A0
    for first in [0xc2u8, 0x04] {
        assert_eq!(with_syringe(&gct(&[BRAWLEX, &[first, 0x01, 0x80, 0xa0, 0, 0, 0, 1], &[0; 8]])), None);
    }
    assert!(with_syringe(&gct(&[BRAWLEX, &[0xc2, 0x01, 0x80, 0xa4, 0, 0, 0, 1], &[0; 8]])).is_some());
    let room = 0x8058_0000usize - 0x8056_6528 - BOOT_CODES.len() - 24;
    assert!(with_syringe(&gct(&[BRAWLEX, &vec![0; room]])).is_some());
    assert_eq!(with_syringe(&gct(&[BRAWLEX, &vec![0; room + 8]])), None);
}

// The codeset is in the build's key (server/config/games.json `codes`): other codes are another key there.
#[test]
fn the_boot_codes_are_the_ones_mm_s_table_has() {
    assert_eq!(BOOT_CODES.len(), 464);
    assert_eq!(BOOT_CODES[..4], [0xc2, 0x01, 0x6c, 0x30]);
}
