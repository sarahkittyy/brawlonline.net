//! common/items.ts.
//!
//! P+'s ITEM SWITCH (`MatchRules.itemSwitch`, the menu record's 8 bytes at +0x818): what each bit is.
//!
//! Read off P+ v3.2 itself (2026-10-11, docs/game-code.md §14 "Item switch layout"): the ITEM SWITCH
//! screen is a grid of 53 cells after ALL, in reading order; cell `i` is bit `i` of the 8 bytes read
//! as one big-endian number (byte `7 - i / 8`, mask `1 << i % 8`). Bit patterns written into the
//! page's working copy and the screen's ON / OFF labels gave each cell's bit; hovering each cell
//! gave its name. Its icon is `MenMainItem.<i + 1>` in P+'s `menu2/mu_menumain.pac`.
//!
//! Cells 49-52 are not items but P+ settings kept in the same field ("Setting" on the screen):
//! Stage Items and EX Items are on in P+'s default (`00 06 00 00 00 00 00 00`).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Item,
    Setting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ItemSwitchEntry {
    /// The bit (and the cell's position on the ITEM SWITCH screen).
    pub bit: u32,
    pub name: &'static str,
    /// P+'s category line ("Throwing", "Battering"...).
    pub category: &'static str,
    pub kind: ItemKind,
}

const ROWS: [(&str, &str); 53] = [
    ("Smash Ball", "Final Smash"),
    ("Assist Trophy", "Helping"),
    ("Poké Ball", "Helping"),
    ("Container", "Carrying"),
    ("Blast Box", "Exploding"),
    ("Sandbag", "Prize Giving"),
    ("Food", "Recovery"),
    ("Maxim Tomato", "Recovery"),
    ("Heart Container", "Recovery"),
    ("Dragoon Parts", "Combining"),
    ("Super Mushroom", "Transforming"),
    ("Poison Mushroom", "Transforming"),
    ("Warp Star", "Transforming"),
    ("Starman", "Transforming"),
    ("Metal Box", "Transforming"),
    ("Bunny Hood", "Transforming"),
    ("Turbo", "Transforming"),
    ("Timer", "Transforming"),
    ("Lightning", "Transforming"),
    ("Beam Sword", "Battering"),
    ("Home-Run Bat", "Battering"),
    ("Fan", "Battering"),
    ("Lip's Stick", "Battering"),
    ("Star Rod", "Battering"),
    ("Hammer", "Battering"),
    ("Golden Hammer", "Battering"),
    ("Ray Gun", "Shooting"),
    ("Super Scope", "Shooting"),
    ("Fire Flower", "Shooting"),
    ("Cracker Launcher", "Shooting"),
    ("Bob-omb", "Throwing"),
    ("Motion-Sensor Bomb", "Throwing"),
    ("Gooey Bomb", "Throwing"),
    ("Smart Bomb", "Throwing"),
    ("Deku Nut", "Throwing"),
    ("Freezie", "Throwing"),
    ("Smoke Ball", "Throwing"),
    ("Pitfall", "Throwing"),
    ("Hothead", "Throwing"),
    ("Mr. Saturn", "Throwing"),
    ("Green Shell", "Throwing"),
    ("Banana Peel", "Throwing"),
    ("Bumper", "Throwing"),
    ("Spring", "Throwing"),
    ("Unira", "Throwing"),
    ("Soccer Ball", "Throwing"),
    ("Team Healer", "Throwing"),
    ("Franklin Badge", "Gear"),
    ("Screw Attack", "Gear"),
    ("Stage Items", "Setting"),
    ("EX Items", "Setting"),
    ("Mayhem Mode", "Setting"),
    ("Passive-Aggression", "Setting"),
];

/// How many cells are items; the settings follow them.
const ITEMS: usize = 49;

/// Every cell of P+'s ITEM SWITCH, in the screen's order (= bit order).
pub const ITEM_SWITCH: [ItemSwitchEntry; 53] = {
    let mut out = [ItemSwitchEntry { bit: 0, name: "", category: "", kind: ItemKind::Item }; 53];
    let mut bit = 0;
    while bit < 53 {
        // (`category === "Setting"`: the last four rows; a test checks it)
        let kind = if bit < ITEMS { ItemKind::Item } else { ItemKind::Setting };
        out[bit] = ItemSwitchEntry { bit: bit as u32, name: ROWS[bit].0, category: ROWS[bit].1, kind };
        bit += 1;
    }
    out
};

static CELLS: [ItemSwitchEntry; 53] = ITEM_SWITCH;

/// `ITEM_SWITCH_ITEMS`.
pub fn item_switch_items() -> &'static [ItemSwitchEntry] {
    &CELLS[..ITEMS]
}

/// `ITEM_SWITCH_SETTINGS`.
pub fn item_switch_settings() -> &'static [ItemSwitchEntry] {
    &CELLS[ITEMS..]
}

/// P+'s ITEM SWITCH frequency line: Brawl's four, then P+'s VERY HIGH, INTENSE and BOMB RAIN (sudden death's bombs).
pub const ITEM_FREQUENCIES: [&str; 7] = ["None", "Low", "Medium", "High", "Very High", "Intense", "Bomb Rain"];

/// `itemSwitch[i] ?? 0` for the byte that holds `bit` (none for a bit outside the 8 bytes).
fn byte_of(bit: u32) -> Option<usize> {
    7usize.checked_sub((bit >> 3) as usize)
}

pub fn item_on(item_switch: &[i32], bit: u32) -> bool {
    let byte = byte_of(bit).and_then(|byte| item_switch.get(byte)).copied().unwrap_or(0);
    byte & (1 << (bit & 7)) != 0
}

/// A copy of the 8 bytes with `bit` set to `on`. Bits are 0 to 63 (the TypeScript, given a higher one, changes
/// nothing either).
pub fn with_item(item_switch: &[i32], bit: u32, on: bool) -> [i32; 8] {
    let mut out = [0; 8];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = item_switch.get(i).copied().unwrap_or(0);
    }
    if let Some(byte) = byte_of(bit) {
        let mask = 1 << (bit & 7);
        out[byte] = if on { out[byte] | mask } else { out[byte] & !mask };
    }
    out
}

/// Every item (not the settings) on or off; the settings stay as they are.
pub fn with_all_items(item_switch: &[i32], on: bool) -> [i32; 8] {
    let mut out = with_item(item_switch, 64, on);
    for e in item_switch_items() {
        out = with_item(&out, e.bit, on);
    }
    out
}

/// The items (not the settings) that are on.
pub fn items_on(item_switch: &[i32]) -> Vec<ItemSwitchEntry> {
    item_switch_items().iter().filter(|e| item_on(item_switch, e.bit)).copied().collect()
}

/// What [`items_summary`] gives ("none", "all" or the count, as the TypeScript's value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemsSummary {
    None,
    All,
    Count(usize),
}

impl Serialize for ItemsSummary {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ItemsSummary::None => serializer.serialize_str("none"),
            ItemsSummary::All => serializer.serialize_str("all"),
            ItemsSummary::Count(count) => serializer.serialize_u64(*count as u64),
        }
    }
}

/// Items in a match: none when the frequency is None or every item is off (P+ treats both as items
/// off: "Item Frequency None if all items turned off", RSBE01.txt), "all", or a count.
pub fn items_summary(frequency: f64, item_switch: &[i32]) -> ItemsSummary {
    let on = items_on(item_switch).len();
    if frequency == 0.0 || on == 0 {
        ItemsSummary::None
    } else if on == ITEMS {
        ItemsSummary::All
    } else {
        ItemsSummary::Count(on)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rulesets::PPLUS_ITEM_SWITCH;
    use serde_json::{json, Value};

    #[test]
    fn has_p_pluss_53_cells_49_items_then_4_settings() {
        assert_eq!(ITEM_SWITCH.len(), 53);
        assert_eq!(item_switch_items().len(), 49);
        assert_eq!(
            item_switch_settings().iter().map(|e| (e.bit, e.name)).collect::<Vec<_>>(),
            [(49, "Stage Items"), (50, "EX Items"), (51, "Mayhem Mode"), (52, "Passive-Aggression")]
        );
        assert!(ITEM_SWITCH.iter().enumerate().all(|(i, e)| e.bit as usize == i));
        assert_eq!(ITEM_SWITCH[0].name, "Smash Ball");
        assert_eq!(ITEM_SWITCH[36].name, "Smoke Ball");
        // The kind is the category's, as the TypeScript computes it.
        assert!(ITEM_SWITCH.iter().all(|e| (e.category == "Setting") == (e.kind == ItemKind::Setting)));
    }

    #[test]
    fn reads_bit_i_from_byte_7_i_8_as_the_game_p_pluss_default_is_stage_items_and_ex_items() {
        let on: Vec<&str> = ITEM_SWITCH.iter().filter(|e| item_on(&PPLUS_ITEM_SWITCH, e.bit)).map(|e| e.name).collect();
        assert_eq!(on, ["Stage Items", "EX Items"]);
        // Smoke Ball toggled on the ITEM SWITCH screen set byte 3 mask 0x10.
        assert_eq!(with_item(&[0, 0, 0, 0, 0, 0, 0, 0], 36, true), [0, 0, 0, 0x10, 0, 0, 0, 0]);
        assert_eq!(with_item(&[0, 0, 0, 0, 0, 0, 0, 1], 0, false), [0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(item_on(&[0, 0, 0, 0, 0, 0, 0, 0x80], 7));
    }

    #[test]
    fn turns_every_item_on_or_off_and_leaves_the_settings() {
        let all = with_all_items(&PPLUS_ITEM_SWITCH, true);
        assert_eq!(items_on(&all).len(), 49);
        assert!(item_on(&all, 49) && item_on(&all, 50) && !item_on(&all, 51));
        assert_eq!(all, [0x00, 0x07, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
        assert_eq!(with_all_items(&all, false), PPLUS_ITEM_SWITCH);
    }

    #[test]
    fn summarizes_as_p_plus_plays_it() {
        assert_eq!(items_summary(0.0, &with_all_items(&PPLUS_ITEM_SWITCH, true)), ItemsSummary::None);
        assert_eq!(items_summary(2.0, &PPLUS_ITEM_SWITCH), ItemsSummary::None);
        assert_eq!(items_summary(2.0, &with_all_items(&PPLUS_ITEM_SWITCH, true)), ItemsSummary::All);
        assert_eq!(items_summary(1.0, &with_item(&PPLUS_ITEM_SWITCH, 0, true)), ItemsSummary::Count(1));
    }

    /// tests/golden/items.json: the table, and switches of every length and value through every function.
    #[test]
    fn golden_items() {
        let golden: Value = serde_json::from_str(include_str!("../tests/golden/items.json")).unwrap();
        let constants = &golden["constants"][0];
        assert_eq!(serde_json::to_string(&ITEM_SWITCH[..]).unwrap(), constants["ITEM_SWITCH"].to_string());
        crate::assert_json_eq!(json!(item_switch_items()), constants["ITEM_SWITCH_ITEMS"]);
        crate::assert_json_eq!(json!(item_switch_settings()), constants["ITEM_SWITCH_SETTINGS"]);
        crate::assert_json_eq!(json!(ITEM_FREQUENCIES), constants["ITEM_FREQUENCIES"]);
        let switches = golden["switches"].as_array().unwrap();
        for case in switches {
            let item_switch: Vec<i32> = case["itemSwitch"].as_array().unwrap().iter().map(|b| b.as_i64().unwrap() as i32).collect();
            let on: Vec<u32> = (0..64).filter(|bit| item_on(&item_switch, *bit)).collect();
            crate::assert_json_eq!(json!(on), case["on"], "{case}");
            crate::assert_json_eq!(json!(items_on(&item_switch)), case["itemsOn"], "{case}");
            crate::assert_json_eq!(json!(with_all_items(&item_switch, true)), case["allOn"], "{case}");
            crate::assert_json_eq!(json!(with_all_items(&item_switch, false)), case["allOff"], "{case}");
            for with in case["withItem"].as_array().unwrap() {
                let bit = with["bit"].as_u64().unwrap() as u32;
                crate::assert_json_eq!(json!(with_item(&item_switch, bit, true)), with["on"], "{case} {bit}");
                crate::assert_json_eq!(json!(with_item(&item_switch, bit, false)), with["off"], "{case} {bit}");
            }
            for summary in case["itemsSummary"].as_array().unwrap() {
                let frequency = summary["frequency"].as_f64().unwrap();
                crate::assert_json_eq!(json!(items_summary(frequency, &item_switch)), summary["out"], "{case} {frequency}");
            }
        }
        assert!(switches.len() >= 120, "{}", switches.len());
    }
}
