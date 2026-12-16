//! Cases of src/netplay_menu.rs.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use ppo_dolphin_mods::netplay_menu::*;

use crate::common::{make_card, TempDir};

const BASE: u32 = 0x804e0000;

struct Menu {
    file: Vec<u8>,
    at: BTreeMap<&'static str, i64>,
    table_at: i64,
}

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_be_bytes());
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// A Code Menu file: the header (its +4 the main page), one page, the lines of the given texts and
/// sizes, then the add-on table: the addresses of the named lines, at `table_at` (or right after the lines).
fn menu(lines: &[(&'static str, usize)], table: &[&str], table_at: Option<usize>) -> Menu {
    let mut parts = vec![0u8; 0x40];
    put32(&mut parts, 0, BASE + 0x40);
    put32(&mut parts, 4, BASE + 0x40);
    parts.extend(vec![0u8; 0x14]);
    let mut at = BTreeMap::new();
    let mut offset = 0x40 + 0x14;
    for (text, size) in lines {
        let mut line = vec![0u8; *size];
        line[0..2].copy_from_slice(&(*size as u16).to_be_bytes());
        line[5..7].copy_from_slice(&0x20u16.to_be_bytes());
        let t = format!("{text}:  %s");
        let n = t.len().min(size - 0x20);
        line[0x20..0x20 + n].copy_from_slice(&t.as_bytes()[..n]);
        parts.extend(line);
        at.insert(*text, offset as i64);
        offset += size;
    }
    let start = table_at.unwrap_or(offset + 0xc);
    let mut out = vec![0u8; start + 4 * table.len() + 0xc];
    out[..parts.len()].copy_from_slice(&parts);
    for (i, t) in table.iter().enumerate() {
        put32(&mut out, start + 4 * i, BASE + at[t] as u32);
    }
    Menu { file: out, at, table_at: start as i64 }
}

fn index(pointers: &[i64]) -> Vec<u8> {
    let mut out = vec![0u8; 4 + pointers.len() * 4];
    put32(&mut out, 0, 0xffffffff);
    for (i, p) in pointers.iter().enumerate() {
        put32(&mut out, 4 + i * 4, BASE + *p as u32);
    }
    out
}

const ADDONS: [&str; 2] = ["Volume Ratio", "Raycast Display"];

fn data() -> Menu {
    menu(
        &[("Raycast Display", 0x40), ("Volume Ratio", 0x40), ("Parries", 0x40), ("Hitfalling", 0x40), ("Tilt Cancels", 0x40)],
        &ADDONS,
        Some(0x200),
    )
}

fn dnet() -> Menu {
    menu(
        &[("Volume Ratio", 0x40), ("Raycast Display", 0x40), ("Parries", 0x3c), ("Hitfalling", 0x3c), ("Tilt Cancels", 0x3c)],
        &ADDONS,
        None,
    )
}

fn hub(data: &Menu) -> Vec<u8> {
    index(&[data.at["Parries"], data.at["Hitfalling"]])
}

// describe("the Code Menu's lines")

#[test]
fn walks_a_menu_s_lines_and_finds_its_add_on_table() {
    let data = data();
    let entries = code_menu_entries(&data.file);
    let mut want: Vec<i64> = data.at.values().copied().collect();
    want.sort();
    assert_eq!(entries.at.iter().map(|(o, _)| *o).collect::<Vec<_>>(), want);
    assert_eq!(entries.get(data.at["Hitfalling"]), Some("Hitfalling:  %s"));
    assert_eq!(
        addon_table(&data.file, &entries).unwrap(),
        Some(AddonTable { at: 0x200, lines: vec![data.at["Volume Ratio"], data.at["Raycast Display"]] })
    );
}

#[test]
fn points_an_index_built_for_data_cmnu_at_dnet_cmnu_s_same_lines() {
    let (data, dnet) = (data(), dnet());
    let d = code_menu_entries(&data.file);
    let map = line_map(&d, &code_menu_entries(&dnet.file));
    let fixed = remap_index(&hub(&data), &d, &map).unwrap();
    assert_eq!(u32_at(&fixed, 0), 0xffffffff);
    assert_eq!(u32_at(&fixed, 4), BASE + dnet.at["Parries"] as u32);
    assert_eq!(u32_at(&fixed, 8), BASE + dnet.at["Hitfalling"] as u32);
    // The same layout (vBrawl, PM Reload): nothing to change.
    assert_eq!(remap_index(&hub(&data), &d, &line_map(&d, &code_menu_entries(&data.file))), None);
    // An index that is not data.cmnu's: left alone.
    assert_eq!(remap_index(&index(&[data.at["Parries"] + 4]), &d, &map), None);
}

/// `m` with the line `text`'s value (+8) and default (+0x10) set.
fn with_value(m: &Menu, text: &str, value: u32) -> Vec<u8> {
    let mut out = m.file.clone();
    put32(&mut out, m.at[text] as usize + 8, value);
    put32(&mut out, m.at[text] as usize + 0x10, value);
    out
}

// vBrawl's and Combo Mode's: the netplay menu's Code Menu Activation OFF (2), the offline one's Default (0).
fn offline_menu() -> Menu {
    menu(&[("Autoskip Results Screen", 0x3c), ("Code Menu Activation", 0x58), ("Debug Mode", 0x2c)], &[], None)
}

fn netplay_off() -> Vec<u8> {
    let offline = offline_menu();
    let mut out = with_value(&offline, "Code Menu Activation", 2);
    put32(&mut out, offline.at["Autoskip Results Screen"] as usize + 8, 1);
    put32(&mut out, offline.at["Autoskip Results Screen"] as usize + 0x10, 1);
    out
}

// describe("the netplay Code Menu's activation")

#[test]
fn takes_the_offline_menu_s_activation_value_and_default_and_nothing_else_705() {
    let (offline, off) = (offline_menu(), netplay_off());
    let fixed = activation_as_offline(&off, &offline.file).unwrap().unwrap();
    let line = offline.at["Code Menu Activation"] as usize;
    assert_eq!(u32_at(&fixed, line + 8), 0);
    assert_eq!(u32_at(&fixed, line + 0x10), 0);
    // Autoskip Results Screen keys the session by its default: still the netplay menu's.
    assert_eq!(u32_at(&fixed, offline.at["Autoskip Results Screen"] as usize + 0x10), 1);
    let differ: Vec<usize> = (0..fixed.len()).filter(|&i| fixed[i] != off[i]).collect();
    assert_eq!(differ, [line + 11, line + 0x13]);
}

#[test]
fn leaves_a_menu_alone_that_has_it_already_or_has_no_such_line() {
    let (offline, off, data, dnet) = (offline_menu(), netplay_off(), data(), dnet());
    assert_eq!(activation_as_offline(&offline.file, &offline.file).unwrap(), None);
    assert!(activation_as_offline(&with_value(&offline, "Code Menu Activation", 1), &off).unwrap().is_some());
    assert_eq!(activation_as_offline(&data.file, &dnet.file).unwrap(), None);
    assert_eq!(activation_as_offline(&off, &data.file).unwrap(), None);
}

// describe("netplayMenuFix")

fn card(root: &TempDir, n: usize, files: &[(&str, Vec<u8>)]) -> String {
    let image = root.join(&[&format!("card-{n}.raw")]);
    make_card(&image, files);
    image
}

#[test]
fn points_a_card_s_add_ons_built_for_data_cmnu_at_dnet_cmnu_s_lines() {
    let (data, dnet) = (data(), dnet());
    let root = TempDir::new("netplay-menu-");
    let image = card(
        &root,
        0,
        &[
            ("/Cobalt/pf/menu3/data.cmnu", data.file.clone()),
            ("/Cobalt/pf/menu3/dnet.cmnu", dnet.file.clone()),
            ("/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat", hub(&data)),
            ("/Cobalt/Source/CM_Addons/VOLBLNCE/Source.asm", b"no index".to_vec()),
        ],
    );
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    let l = logs.clone();
    let fix = crate::common::rt().block_on(netplay_menu_fix(&image, "Cobalt", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned())))));
    assert_eq!(
        fix.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(),
        ["/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat", "/Cobalt/pf/menu3/dnet.cmnu"]
    );
    let (idx, menu_file) = (&fix[0].data, &fix[1].data);
    assert_eq!(u32_at(idx, 8), BASE + dnet.at["Hitfalling"] as u32);
    // dnet.cmnu's lines as they were; data.cmnu's add-on slots hold dnet.cmnu's lines.
    let lines_end = code_menu_entries(&dnet.file).end as usize;
    assert_eq!(menu_file[..lines_end], dnet.file[..lines_end]);
    assert_eq!(u32_at(menu_file, data.table_at as usize), BASE + dnet.at["Volume Ratio"] as u32);
    assert_eq!(u32_at(menu_file, data.table_at as usize + 4), BASE + dnet.at["Raycast Display"] as u32);
    assert!(logs.lock().unwrap().join("\n").contains("built for data.cmnu"));
}

#[test]
fn leaves_a_card_alone_whose_netplay_menu_fits_its_add_ons_or_that_has_none() {
    let (data, dnet) = (data(), dnet());
    let root = TempDir::new("netplay-menu-");
    // vBrawl's: the same lines, another default (its Autoskip Results Screen ON).
    let mut same_layout = data.file.clone();
    same_layout[data.at["Parries"] as usize + 0x13] = 1;
    let same = card(
        &root,
        0,
        &[
            ("/vBrawl/pf/menu3/data.cmnu", data.file.clone()),
            ("/vBrawl/pf/menu3/dnet.cmnu", same_layout),
            ("/vBrawl/Source/CM_Addons/MECH_HUB/idx.dat", hub(&data)),
        ],
    );
    assert_eq!(netplay_menu_fix_sync(&same, "vBrawl", None), vec![]);
    let no_index = card(&root, 1, &[("/Project+/pf/menu3/data.cmnu", data.file.clone()), ("/Project+/pf/menu3/dnet.cmnu", dnet.file.clone())]);
    assert_eq!(netplay_menu_fix_sync(&no_index, "Project+", None), vec![]);
    assert_eq!(netplay_menu_fix_sync(&no_index, "Cobalt", None), vec![]);
    assert_eq!(netplay_menu_fix_sync(&root.join(&["missing.raw"]), "Cobalt", None), vec![]);
}

#[test]
fn gives_a_netplay_menu_with_its_activation_off_the_offline_menu_s_online_and_played_alone_705() {
    let (offline, off) = (offline_menu(), netplay_off());
    let root = TempDir::new("netplay-menu-");
    let image = card(
        &root,
        0,
        &[
            ("/ComboMode+/rsbe/pf/menu3/data.cmnu", offline.file.clone()),
            ("/ComboMode+/rsbe/pf/menu3/dnet.cmnu", off.clone()),
            ("/ComboMode+/Source/CM_Addons/RAYDEBUG/Source.asm", b"no index".to_vec()),
        ],
    );
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));
    for alone in [false, true] {
        let l = logs.clone();
        let fix = crate::common::rt().block_on(netplay_menu_fix_with(&image, "ComboMode+/rsbe", Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))), alone));
        assert_eq!(fix.iter().map(|f| f.sd_path.as_str()).collect::<Vec<_>>(), ["/ComboMode+/rsbe/pf/menu3/dnet.cmnu"]);
        assert_eq!(fix[0].data, activation_as_offline(&off, &offline.file).unwrap().unwrap());
    }
    assert!(logs.lock().unwrap().join("\n").contains("activation off"));
}

#[test]
fn played_alone_leaves_a_card_s_add_ons_as_they_are() {
    let (data, dnet) = (data(), dnet());
    let root = TempDir::new("netplay-menu-");
    let image = card(
        &root,
        0,
        &[
            ("/Cobalt/pf/menu3/data.cmnu", data.file.clone()),
            ("/Cobalt/pf/menu3/dnet.cmnu", dnet.file.clone()),
            ("/Cobalt/Source/CM_Addons/MECH_HUB/idx.dat", hub(&data)),
        ],
    );
    assert_eq!(netplay_menu_fix_sync_with(&image, "Cobalt", None, true), vec![]);
}
