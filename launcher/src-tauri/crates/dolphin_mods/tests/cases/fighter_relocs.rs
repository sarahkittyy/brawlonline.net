//! Cases of src/fighter_relocs.rs (7518f791f).

use std::borrow::Cow;
use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::fighter_relocs::*;

use crate::common::{make_card, TempDir};

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// A fighter file: an ARC whose first file (at 0x60) is a moveset. Its data (offsets from 0x20):
/// 0x00 a hitbox event (06000300) with its arguments at 0x10: bone/id, SDI (scalar 0), flags (0x39033A00);
/// 0x28 a goto (00090100) whose offset argument at 0x38 is typed 0; 0x40 a collision event with a pointer argument at
/// 0x48. The relocation table at 0x50 lists the events' argument offsets, the goto's and pointer argument's values, and
/// (`stray`) the SDI's and flags' values. One section ("data" at 0), then its name.
pub fn fighter(stray: bool) -> Vec<u8> {
    let mut data = vec![0u8; 0x50];
    let mut pair = |at: usize, a: u32, b: u32| {
        put32(&mut data, at, a);
        put32(&mut data, at + 4, b);
    };
    pair(0x00, 0x06000300, 0x10);
    pair(0x10, 0, 0x450000);
    pair(0x18, 1, 0);
    pair(0x20, 0, 0x39033a00);
    pair(0x28, 0x00090100, 0x38);
    pair(0x38, 0, 0x10);
    pair(0x40, 0x06010100, 0x48);
    pair(0x48, 2, 0x00);
    let relocs: &[u32] = if stray { &[0x04, 0x1c, 0x24, 0x2c, 0x3c, 0x44, 0x4c] } else { &[0x04, 0x2c, 0x3c, 0x44, 0x4c] };
    let mut table = vec![0u8; relocs.len() * 4];
    for (i, r) in relocs.iter().enumerate() {
        put32(&mut table, 4 * i, *r);
    }
    let sections = vec![0u8; 8]; // "data" at 0, its name at 0
    let names = b"data\0".to_vec();
    let body = [data.clone(), table, sections, names].concat();
    let mut head = vec![0u8; 0x20];
    let size = (0x20 + body.len()) as u32;
    put32(&mut head, 0, size);
    put32(&mut head, 4, data.len() as u32);
    put32(&mut head, 8, relocs.len() as u32);
    put32(&mut head, 12, 1);
    put32(&mut head, 16, 0);
    let mut arc = vec![0u8; 0x60];
    arc[0..4].copy_from_slice(b"ARC\0");
    arc[0x40..0x42].copy_from_slice(&1u16.to_be_bytes()); // type 1 (moveset), index 0
    arc[0x42..0x44].copy_from_slice(&0u16.to_be_bytes());
    put32(&mut arc, 0x44, size);
    [arc, head, body, vec![0u8; 0x20]].concat()
}

// describe("a moveset's relocation entries on collision values")

#[test]
fn finds_the_entries_on_a_hitbox_s_numbers_not_on_pointers_or_on_a_goto_s_offset() {
    assert_eq!(stray_collision_relocs(&fighter(true)), [1, 2]);
    assert_eq!(stray_collision_relocs(&fighter(false)), [] as [u32; 0]);
    assert_eq!(stray_collision_relocs(b"not an ARC"), [] as [u32; 0]);
    let mut costume = fighter(true);
    costume[0x40..0x42].copy_from_slice(&2u16.to_be_bytes());
    assert!(!is_moveset_head(&costume));
    assert_eq!(stray_collision_relocs(&costume), [] as [u32; 0]);
    assert!(is_moveset_head(&fighter(true)));
}

#[test]
fn takes_them_off_the_table_and_keeps_the_rest_of_the_file_and_its_size() {
    let before = fighter(true);
    let after = without_relocs(&before, &stray_collision_relocs(&before)).into_owned();
    assert_eq!(after.len(), before.len());
    assert_eq!(stray_collision_relocs(&after), [] as [u32; 0]);
    let clean = fighter(false);
    // The same moveset as one made without them, but for the moveset's size and the zero bytes freed at its end.
    assert_eq!(u32_at(&after, 0x68), 5);
    let kept = 0x80 + 0x50 + 5 * 4 + 8 + 5;
    assert_eq!(after[0x80..kept], clean[0x80..kept]);
    assert!(after[kept..0x60 + u32_at(&before, 0x60) as usize].iter().all(|&b| b == 0));
    assert_eq!(after[..0x60], before[..0x60]);
    // toBe(clean): the same buffer, not a copy.
    assert!(matches!(without_relocs(&clean, &[]), Cow::Borrowed(b) if std::ptr::eq(b, clean.as_slice())));
}

/// Combo Mode's Roy Ex: a table entry added by hand and the size left 4 short, so the last name ends past it (#1199).
#[test]
fn keeps_a_last_name_that_runs_past_the_stated_size() {
    let mut before = fighter(true);
    let size = u32_at(&before, 0x60);
    put32(&mut before, 0x44, size - 4);
    put32(&mut before, 0x60, size - 4);
    let after = without_relocs(&before, &[1]).into_owned();
    let name = 0x80 + 0x50 + 6 * 4 + 8;
    assert_eq!(&after[name..name + 5], b"data\0");
    assert!(after[name + 5..].iter().all(|&b| b == 0));
    assert_eq!(after.len(), before.len());
    assert_eq!(u32_at(&after, 0x60), size - 4);
}

/// A file right after the moveset stays where it is, whatever the names' offsets say.
#[test]
fn never_moves_the_archive_s_next_file() {
    let mut before = fighter(true);
    let next = (0x60 + u32_at(&before, 0x60) as usize).next_multiple_of(0x20);
    before.resize(next, 0);
    before.extend_from_slice(&[0xaa; 0x20]);
    before.push(0);
    put32(&mut before, 0x80 + 0x50 + 7 * 4 + 4, 8); // the section's name offset: past "data", in the padding or after it
    let after = without_relocs(&before, &[1, 2]).into_owned();
    assert_eq!(after[next..], before[next..]);
}

// describe("fighterRelocFix")

#[test]
fn writes_each_moveset_with_such_entries_without_them_and_nothing_else() {
    let root = TempDir::new("fighter-relocs-");
    let image = root.join(&["card-0.raw"]);
    make_card(
        &image,
        &[
            ("/rex_/pf/Fighter/chief/FitChief.pac", fighter(true)),
            ("/rex_/pf/Fighter/chief/FitChief00.pac", fighter(true)),
            ("/rex_/pf/Fighter/chief/FitChiefMotionEtc.pac", fighter(true)),
            ("/rex_/pf/Fighter/mario/FitMario.pac", fighter(false)),
            ("/rex_/pf/Fighter/mario/readme.txt", b"hi".to_vec()),
        ],
    );
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = logs.clone();
    let fix = crate::common::rt().block_on(fighter_reloc_fix(&image, "rex_", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned())))));
    assert_eq!(fix.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(), ["/rex_/pf/Fighter/chief/FitChief.pac"]);
    assert_eq!(fix[0].data, without_relocs(&fighter(true), &[1, 2]).into_owned());
    assert!(logs.lock().unwrap().join("\n").contains("chief/FitChief.pac relocated 2 collision value(s) (0x1c, 0x24): taken off"));
}

#[test]
fn gives_nothing_for_a_card_without_fighter_files() {
    let root = TempDir::new("fighter-relocs-");
    let image = root.join(&["card-0.raw"]);
    make_card(&image, &[("/rex_/info.txt", b"x".to_vec())]);
    assert_eq!(fighter_reloc_fix_sync(&image, "rex_", None), vec![]);
}

#[test]
fn tells_the_fighter_files_of_a_card_s_online_files_apart() {
    assert!(is_fighter_file("/rex_/pf/Fighter/chief/FitChief.pac", "rex_"));
    assert!(is_fighter_file("/Cobalt/pf/fighter/bayonetta/FitBayonetta.pac", "Cobalt"));
    assert!(!is_fighter_file("/rex_/pf/stage/switch/SwitchFF.rss", "rex_"));
    assert!(!is_fighter_file("/rex_/pf/plugins/PPOnline.rel", "rex_"));
    assert!(!is_fighter_file("/other/pf/Fighter/chief/FitChief.pac", "rex_"));
    assert!(!is_fighter_file("/rex_x/pf/Fighter/chief/FitChief.pac", "rex_"));
    assert!(!is_fighter_file("/rex_/pf/Fighter", "rex_"));
}
