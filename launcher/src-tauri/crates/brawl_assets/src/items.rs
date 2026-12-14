//! The ITEM SWITCH icons: P+'s `menu2/mu_menumain.pac` holds one 64x64 C8 texture per cell of its ITEM SWITCH screen,
//! `MenMainItem.<cell + 1>` (MenMainItem.00 is a 4x4 blank), in the screen's order, which is also the item switch's
//! bit order (src/common/items.ts, docs/game-code.md §14). Only P+'s copy: the disc's 49 icons are vanilla Brawl's
//! list (no Turbo, no P+ settings) and would put the wrong icon on half the cells.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};

use ppo_common::items::ITEM_SWITCH;

use crate::formats::brres::decode_tex0;
use crate::formats::container::find_textures;
use crate::js::Result;
use crate::png::encode_png;
use crate::sources::GameFileSource;

pub const ITEM_ICON_ARCHIVE: &str = "menu2/mu_menumain.pac";

pub fn item_icon_texture(bit: u32) -> String {
    format!("MenMainItem.{:02}", bit + 1)
}

/// An icon written to the cache: its file (relative, with forward slashes) and what it shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconEntry {
    pub file: String,
    pub name: String,
}

/// Icons by their number (an item's bit, a stage's id), in the order a JavaScript object keeps such keys: rising.
pub type Icons = BTreeMap<u32, IconEntry>;

/// What `extractItemIcons` returns: the manifest entries (keyed by bit) and what was missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemIcons {
    pub items: Icons,
    pub missing: Vec<String>,
}

/// The callback that writes a file of the cache: its path (relative, with forward slashes) and its bytes.
pub type WriteFile<'a> = dyn FnMut(&str, &[u8]) -> Result<()> + 'a;

/// Writes items/<bit>.png for every ITEM SWITCH cell from the SD card's archive. Returns the manifest entries (keyed
/// by bit) and what was missing.
pub fn extract_item_icons(sd: Option<&mut dyn GameFileSource>, write_file: &mut WriteFile) -> Result<ItemIcons> {
    let mut items = Icons::new();
    let buf = match sd {
        Some(sd) => sd.read(ITEM_ICON_ARCHIVE)?,
        None => None,
    };
    let Some(buf) = buf else {
        return Ok(ItemIcons { items, missing: vec!["items".to_string()] });
    };
    let found = find_textures(&buf)?;
    // (Of two textures of one name the later is the one a Map keeps.)
    let textures: HashMap<&str, _> = found.iter().map(|t| (t.tex.name.as_str(), t)).collect();
    let mut missing: Vec<String> = Vec::new();
    for e in ITEM_SWITCH.iter() {
        let Some(t) = textures.get(item_icon_texture(e.bit).as_str()) else {
            missing.push(format!("item:{}", e.bit));
            continue;
        };
        let img = decode_tex0(&t.tex, t.palette.as_ref())?;
        let file = format!("items/{}.png", e.bit);
        write_file(&file, &encode_png(img.width, img.height, &img.rgba)?)?;
        items.insert(e.bit, IconEntry { file, name: e.name.to_string() });
    }
    Ok(ItemIcons { items, missing })
}
