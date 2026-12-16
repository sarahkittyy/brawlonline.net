//! Cases of src/netplay_stages.rs.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use ppo_common::game_stages::{game_casual_stages, game_stage_pages};
use ppo_dolphin_mods::netplay_stages::*;

use crate::common::{make_card, TempDir};

// P+'s SwitchFF.rss's switch: page 1 positions 1, 7..20 (its 15 legal stages), its hazard switch after it.
const PPLUS_SWITCH: &str = "0000001fff82000000000000000000000000000000000000000000000000000000019200";

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

/// A P+ v3.2 design switch file (0x320 bytes) with P+'s bits and these pages in its own tables.
fn v32_file(pages: &[Vec<u32>]) -> Vec<u8> {
    let mut rss = vec![0u8; 0x320];
    let sw = unhex(PPLUS_SWITCH);
    rss[..sw.len()].copy_from_slice(&sw);
    let mut slot = 0usize;
    for (p, page) in pages.iter().enumerate() {
        rss[0x3c + 0x28 * p] = page.len() as u8;
        for (k, id) in page.iter().enumerate() {
            rss[0x3c + 0x28 * p + 1 + k] = slot as u8;
            rss[0x104 + 2 * slot] = *id as u8;
            rss[0x104 + 2 * slot + 1] = slot as u8;
            slot += 1;
        }
    }
    rss
}

/// The stage ids a switch has on.
fn on_stages(rss: &[u8], pages: &[Vec<u32>]) -> Vec<u32> {
    let mut out = Vec::new();
    for (p, page) in pages.iter().enumerate() {
        let ext = u32::from(rss[6 * p + 1]);
        let main = u32::from_be_bytes(rss[6 * p + 2..6 * p + 6].try_into().unwrap());
        for (pos, id) in page.iter().enumerate() {
            let on = if pos < 31 { main & (1 << pos) } else { ext & (1 << (pos - 31)) };
            if on != 0 {
                out.push(*id);
            }
        }
    }
    out.sort();
    out
}

fn sorted(list: &[u32]) -> Vec<u32> {
    let mut l = list.to_vec();
    l.sort();
    l
}

fn pages_of(game: &str) -> Vec<Vec<u32>> {
    game_stage_pages(game).unwrap()
}

// describe("randomSwitch")

#[test]
fn turns_on_exactly_the_listed_stages_at_their_places_past_position_30_too() {
    let pages = vec![(1..=37).collect::<Vec<u32>>(), vec![100, 101]];
    let mut rss = vec![0u8; 0x40];
    rss[0] = 3; // the page's toggle byte stays
    rss[0x1e + 5] = 0x55; // and the hazard switch
    rss[8..12].copy_from_slice(&0xffffffffu32.to_be_bytes()); // page 2's old bits go
    let out = random_switch(&rss, &pages, &[1, 31, 32, 37, 101, 200]).unwrap();
    assert_eq!(out[0], 3);
    assert_eq!(out[0x1e + 5], 0x55);
    assert_eq!(hex(&out[..12]), "0321400000010000".to_owned() + "00000002");
    assert_eq!(on_stages(&out, &pages), [1, 31, 32, 37, 101]);
}

#[test]
fn is_null_when_the_switch_already_has_the_list() {
    let pages = vec![vec![1, 2, 3]];
    let once = random_switch(&[0u8; 0x40], &pages, &[2]).unwrap();
    assert_eq!(random_switch(&once, &pages, &[2]), None);
}

// describe("switchFilePages")

#[test]
fn reads_a_p_v3_2_design_file_s_own_pages() {
    let pages = pages_of("cobalt-1.35");
    assert_eq!(switch_file_pages(&v32_file(&pages)), Some(pages));
}

#[test]
fn has_none_in_the_older_design_s_0x40_byte_file() {
    assert_eq!(switch_file_pages(&[0u8; 0x40]), None);
}

// describe("withoutStages")

#[test]
fn takes_a_stage_off_its_page_the_stages_after_it_one_place_on_with_their_switch_bits() {
    let pages = vec![vec![1, 2, 3, 4], vec![5, 6]];
    let rss = random_switch(&v32_file(&pages), &pages, &[2, 4, 6]).unwrap();
    let out = without_stages(&rss, &[3]).unwrap();
    let left = vec![vec![1, 2, 4], vec![5, 6]];
    assert_eq!(switch_file_pages(&out), Some(left.clone()));
    assert_eq!(on_stages(&out, &left), [2, 4, 6]);
    // The page's other slot bytes are cleared; the slot table and the hazard switch stay.
    assert_eq!(out[0x3c + 4], 0);
    assert_eq!(out[0x104..], rss[0x104..]);
    assert_eq!(out[0x1e..0x3c], rss[0x1e..0x3c]);
}

#[test]
fn is_null_for_a_file_without_the_stage_or_without_pages() {
    assert_eq!(without_stages(&v32_file(&[vec![1, 2]]), &[3]), None);
    assert_eq!(without_stages(&[0u8; 0x40], &[3]), None);
}

// describe("gameStagePages")

#[test]
fn knows_every_listed_mod_s_pages_and_lists() {
    for game in ["cobalt-1.34", "cobalt-1.35", "rex-0.5", "rex-raturdays-1.2.0", "vbrawl-v4"] {
        let ids: Vec<u32> = pages_of(game).into_iter().flatten().collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
        let list = game_casual_stages(game).unwrap();
        assert!(list.len() > 5);
        assert_eq!(list.iter().filter(|id| !ids.contains(id)).count(), 0);
    }
    assert_eq!(game_stage_pages("pplus"), None);
    assert_eq!(game_casual_stages("pplus"), None);
}

// describe("netplayStageSwitchFix")

struct Cards {
    root: TempDir,
    n: std::cell::Cell<usize>,
}

impl Cards {
    fn new() -> Cards {
        Cards { root: TempDir::new("netplay-stages-"), n: std::cell::Cell::new(0) }
    }

    fn card(&self, files: &[(&str, Vec<u8>)]) -> String {
        let n = self.n.get();
        self.n.set(n + 1);
        let image = self.root.join(&[&format!("card-{n}.raw")]);
        make_card(&image, files);
        image
    }
}

const SWITCH: &str = "/Cobalt/pf/stage/switch/SwitchFF.rss";
const PRESET: &str = "/Cobalt/pf/stage/switch/Switch00.rss";

type Logs = Arc<Mutex<Vec<String>>>;

fn logger() -> (Logs, Option<Arc<dyn Fn(&str) + Send + Sync>>) {
    let logs: Logs = Arc::default();
    let l = logs.clone();
    (logs, Some(Arc::new(move |m: &str| l.lock().unwrap().push(m.to_owned()))))
}

fn fix(image: &str, folder: &str, game: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<ppo_dolphin_mods::netplay_menu::CardFile> {
    crate::common::rt().block_on(netplay_stage_switch_fix(image, folder, game, log))
}

fn paths(f: &[ppo_dolphin_mods::netplay_menu::CardFile]) -> Vec<&str> {
    f.iter().map(|f| f.sd_path.as_str()).collect()
}

#[test]
fn gives_cobalt_1_35_s_netplay_boot_its_own_stage_select_switch00_rss_with_its_casual_list_on() {
    let cards = Cards::new();
    let pplus_pages = pages_of("cobalt-1.34");
    let pages = pages_of("cobalt-1.35");
    let mut preset = v32_file(&pages);
    preset[0x1e + 3] = 0x40; // the preset's own hazard switch comes along
    let (logs, log) = logger();
    let f = fix(&cards.card(&[(SWITCH, v32_file(&pplus_pages)), (PRESET, preset.clone())]), "Cobalt", "cobalt-1.35", log);
    assert_eq!(paths(&f), [SWITCH]);
    assert_eq!(switch_file_pages(&f[0].data), Some(pages.clone()));
    assert_eq!(on_stages(&f[0].data, &pages), sorted(&game_casual_stages("cobalt-1.35").unwrap()));
    // Past the switch, the preset's bytes: hazard switch, page and slot tables.
    assert_eq!(f[0].data[0x1e..], preset[0x1e..]);
    assert!(logs.lock().unwrap().join("\n").contains("Switch00.rss's stage select"));
    // Done: a card that has it already needs nothing.
    assert_eq!(fix(&cards.card(&[(SWITCH, f[0].data.clone()), (PRESET, preset)]), "Cobalt", "cobalt-1.35", None), vec![]);
}

#[test]
fn places_the_casual_list_by_the_preset_s_own_pages_when_a_release_orders_them_otherwise() {
    let cards = Cards::new();
    let pplus_pages = pages_of("cobalt-1.34");
    // Cobalt 1.35's Switch00 has Training Room (0x37) on page 1 where 1.35.1's has 0x40, and 0x40 last on page 2.
    let mut pages = pages_of("cobalt-1.35");
    let a = pages[0].iter().position(|&x| x == 0x40).unwrap();
    let b = pages[1].iter().position(|&x| x == 0x37).unwrap();
    pages[0][a] = 0x37;
    pages[1][b] = 0x40;
    let preset = v32_file(&pages);
    let f = fix(&cards.card(&[(SWITCH, v32_file(&pplus_pages)), (PRESET, preset)]), "Cobalt", "cobalt-1.35", None);
    assert_eq!(switch_file_pages(&f[0].data), Some(pages.clone()));
    assert_eq!(on_stages(&f[0].data, &pages), sorted(&game_casual_stages("cobalt-1.35").unwrap()));
}

#[test]
fn keeps_cobalt_1_35_s_switch_when_its_card_has_no_switch00_rss_or_another_one() {
    let cards = Cards::new();
    let pplus_pages = pages_of("cobalt-1.34");
    let (logs, log) = logger();
    let ff = v32_file(&pplus_pages);
    assert_eq!(fix(&cards.card(&[(SWITCH, ff.clone())]), "Cobalt", "cobalt-1.35", log.clone()), vec![]);
    assert_eq!(fix(&cards.card(&[(SWITCH, ff), (PRESET, v32_file(&pplus_pages))]), "Cobalt", "cobalt-1.35", log), vec![]);
    let all = logs.lock().unwrap().join("\n");
    assert!(all.contains("has no"));
    assert!(all.contains("is kept"));
}

#[test]
fn turns_cobalt_1_34_s_switch_p_s_file_into_its_casual_list() {
    let cards = Cards::new();
    let pages = pages_of("cobalt-1.34");
    let own = v32_file(&pages);
    let (logs, log) = logger();
    let f = fix(&cards.card(&[(SWITCH, own.clone())]), "Cobalt", "cobalt-1.34", log);
    assert_eq!(paths(&f), [SWITCH]);
    assert_eq!(on_stages(&f[0].data, &pages), sorted(&game_casual_stages("cobalt-1.34").unwrap()));
    // Only the switch's bytes change: the hazard switch and the tables stay the card's.
    assert_eq!(f[0].data[0x1e..], own[0x1e..]);
    assert!(logs.lock().unwrap().join("\n").contains("casual list"));
}

#[test]
fn writes_rex_s_older_0x40_byte_file_by_the_launcher_s_pages() {
    let cards = Cards::new();
    let rss = unhex(&("00ff7ff7feff".to_owned() + &"00".repeat(0x3a)));
    let f = fix(&cards.card(&[("/rex_/pf/stage/switch/SwitchFF.rss", rss)]), "rex_", "rex-0.5", None);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].data.len(), 0x40);
    assert_eq!(on_stages(&f[0].data, &pages_of("rex-0.5")), sorted(&game_casual_stages("rex-0.5").unwrap()));
}

#[test]
fn keeps_the_switch_of_a_card_whose_stage_select_is_not_the_launcher_s() {
    let cards = Cards::new();
    let pages = pages_of("cobalt-1.34");
    let mut first = pages[0].clone();
    first.reverse();
    let moved = vec![first, pages[1].clone(), pages[2].clone()];
    let (logs, log) = logger();
    let f = fix(&cards.card(&[(SWITCH, v32_file(&moved))]), "Cobalt", "cobalt-1.34", log);
    assert_eq!(f, vec![]);
    assert!(logs.lock().unwrap().join("\n").contains("is kept"));
}

#[test]
fn takes_combo_mode_s_the_pit_off_the_stage_select_of_its_netplay_switch_and_of_its_other_presets() {
    let cards = Cards::new();
    let pages = pages_of("combo-1.2.1");
    // The card's pages: The Pit (0x45) after Metal Cavern (0x44) on page 1.
    let at = pages[0].iter().position(|&x| x == 0x44).unwrap() + 1;
    let mut first = pages[0][..at].to_vec();
    first.push(0x45);
    first.extend_from_slice(&pages[0][at..]);
    let card_pages = vec![first, pages[1].clone(), pages[2].clone()];
    assert_eq!(card_pages[0].len(), 14);
    let dir = "/ComboMode+/rsbe/pf/stage/switch";
    let flat: Vec<u32> = card_pages.iter().flatten().copied().collect();
    let all = random_switch(&v32_file(&card_pages), &card_pages, &flat).unwrap();
    let (logs, log) = logger();
    let ff_path = format!("{dir}/SwitchFF.rss");
    let s02_path = format!("{dir}/Switch02.rss");
    let f = fix(&cards.card(&[(&ff_path, v32_file(&card_pages)), (&s02_path, all)]), "ComboMode+/rsbe", "combo-1.2.1", log);
    assert_eq!(paths(&f), [ff_path.as_str(), s02_path.as_str()]);
    assert_eq!(switch_file_pages(&f[0].data), Some(pages.clone()));
    assert_eq!(on_stages(&f[0].data, &pages), sorted(&game_casual_stages("combo-1.2.1").unwrap()));
    // A preset keeps its own switch: every stage but The Pit.
    assert_eq!(switch_file_pages(&f[1].data), Some(pages.clone()));
    let page_ids: Vec<u32> = pages.iter().flatten().copied().collect();
    assert_eq!(on_stages(&f[1].data, &pages), sorted(&page_ids));
    assert!(logs.lock().unwrap().join("\n").contains("without 69"));
    // A card of another release (its first page in another order) keeps its switch.
    let mut rev = card_pages[0].clone();
    rev.reverse();
    let moved = vec![rev, pages[1].clone(), pages[2].clone()];
    assert_eq!(fix(&cards.card(&[(&ff_path, v32_file(&moved))]), "ComboMode+/rsbe", "combo-1.2.1", None), vec![]);
}

#[test]
fn leaves_project_an_unknown_game_and_a_card_without_the_file_alone() {
    let cards = Cards::new();
    let image = cards.card(&[(SWITCH, v32_file(&pages_of("cobalt-1.35")))]);
    assert_eq!(fix(&image, "Cobalt", "pplus", None), vec![]);
    assert_eq!(fix(&image, "Cobalt", "pex-1.8", None), vec![]);
    assert_eq!(fix(&cards.card(&[]), "Cobalt", "cobalt-1.35", None), vec![]);
}
