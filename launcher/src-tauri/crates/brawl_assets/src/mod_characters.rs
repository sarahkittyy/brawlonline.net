//! The character portraits and names of a BrawlEx mod (Cobalt, REX, R+, Combo Mode), from its own card: `gmCharacterKind`
//! -> cosmetic through `BrawlEx/CSSSlotConfig` and `BrawlEx/CosmeticConfig` (as core's `GameBuild::MakeCharacterNames`),
//! then `info/portrite/InfFace<cosmetic id * 50 + costume + 1>.brres`. By AlephZeroChill (PR #92), whose
//! mod_characters.ts this is in Rust. (The mods' StockFaceTex is not read: it has only Project+'s characters.)
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};

use crate::formats::brres::decode_tex0;
use crate::formats::container::find_textures;
use crate::items::WriteFile;
use crate::js::Result;
use crate::png::encode_png;
use crate::sources::{GameFileSource, SdSource};

/// Brawl's and P+'s characters' cosmetic ids by kind (catalog.rs STOCK_CHARACTERS).
#[rustfmt::skip]
const BRAWL: [(u8, u8); 45] = [
    (0x00, 0), (0x01, 1), (0x02, 2), (0x03, 3), (0x04, 23), (0x05, 4), (0x06, 5), (0x07, 6), (0x08, 7), (0x09, 8),
    (0x0a, 9), (0x0b, 10), (0x0c, 11), (0x0d, 12), (0x0e, 13), (0x0f, 14), (0x10, 15), (0x11, 15), (0x13, 16),
    (0x14, 17), (0x15, 18), (0x16, 19), (0x17, 37), (0x18, 21), (0x19, 22), (0x1a, 24), (0x1b, 25), (0x1c, 26),
    (0x1d, 27), (0x1e, 28), (0x20, 29), (0x22, 30), (0x23, 31), (0x24, 32), (0x25, 33), (0x26, 34), (0x27, 36),
    (0x28, 40), (0x29, 43), (0x2a, 45), (0x2b, 46), (0x2c, 44), (0x32, 39), (0x33, 27), (0x35, 42),
];

/// From here a CSS slot is its own kind and its own cosmetic unless its edit flags say otherwise.
const FIRST_EX_SLOT: u8 = 0x3f;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModCharacter {
    pub file: String,
    /// The character select's name; none for a character the card has no cosmetic of its own for.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModCharacters {
    pub characters: BTreeMap<u32, ModCharacter>,
    pub missing: Vec<String>,
}

/// "Cosmetic4F.dat" with "cosmetic" -> 0x4F.
fn config_id(name: &str, prefix: &str) -> Option<u8> {
    let hex = name.to_ascii_lowercase();
    let hex = hex.strip_prefix(prefix)?.strip_suffix(".dat")?;
    (hex.len() == 2).then(|| u8::from_str_radix(hex, 16).ok()).flatten()
}

fn configs(sd: &mut SdSource, folder: &str, prefix: &str, magic: &[u8]) -> Result<BTreeMap<u8, Vec<u8>>> {
    let mut out = BTreeMap::new();
    for name in sd.list(folder)? {
        let Some(id) = config_id(&name, prefix) else { continue };
        if let Some(buf) = sd.read(&format!("{folder}/{name}"))? {
            if buf.starts_with(magic) && buf.len() >= 0x22 {
                out.insert(id, buf.to_vec());
            }
        }
    }
    Ok(out)
}

/// Writes `<dir>/<kind>.png` for every character on the card; none for a card without BrawlEx (vBrawl).
pub fn extract_mod_characters(sd: &mut SdSource, write_file: &mut WriteFile, dir: &str) -> Result<ModCharacters> {
    let mut out = ModCharacters::default();
    let cosmetics: BTreeMap<u8, (u8, Option<String>)> = configs(sd, "BrawlEx/CosmeticConfig", "cosmetic", b"COSC")?
        .into_iter()
        .map(|(id, b)| {
            let raw = &b[0x20..b.len().min(0x40)];
            let name: String = raw.iter().take_while(|c| **c != 0).filter(|c| (0x20..0x7f).contains(*c)).map(|c| *c as char).collect();
            let name = name.trim().to_string();
            (id, (b[0x10], (!name.is_empty()).then_some(name)))
        })
        .collect();
    if cosmetics.is_empty() {
        return Ok(out);
    }

    let mut chars: BTreeMap<u8, (u8, Option<String>)> = BRAWL.iter().map(|(k, c)| (*k, (*c, None))).collect();
    let mut costumes: HashMap<u8, u8> = HashMap::new();
    let mut slot_of: BTreeMap<u8, u8> = BTreeMap::new();
    for (slot, b) in configs(sd, "BrawlEx/CSSSlotConfig", "cssslot", b"CSSC")? {
        let flags = b[0x0f];
        let own_kind = flags & 1 != 0;
        let kind = if own_kind || slot < FIRST_EX_SLOT { b[0x10] } else { slot };
        if own_kind || slot >= FIRST_EX_SLOT {
            slot_of.entry(kind).or_insert(if flags & 2 != 0 { b[0x13] } else { slot });
        }
        // The first of its costumes: (colour, costume) pairs, 0x0C ends them.
        if b[0x20] != 0x0c && b[0x20] != 0xff {
            costumes.entry(kind).or_insert(b[0x21]);
        }
    }
    for (kind, slot) in slot_of {
        if let Some(c) = cosmetics.get(&slot) {
            chars.insert(kind, c.clone());
        }
    }
    for (kind, c) in cosmetics.range(FIRST_EX_SLOT..) {
        chars.entry(*kind).or_insert_with(|| c.clone());
    }

    let portraits: HashMap<String, String> = sd.list("info/portrite")?.into_iter().map(|n| (n.to_lowercase(), n)).collect();
    for (kind, (cosmetic, name)) in chars {
        let first = costumes.get(&kind).copied().unwrap_or(0) as u32;
        let mut picture = None;
        for costume in [first, 0] {
            let want = format!("infface{:04}.brres", cosmetic as u32 * 50 + costume + 1);
            let Some(real) = portraits.get(&want) else { continue };
            let Some(buf) = sd.read(&format!("info/portrite/{real}"))? else { continue };
            // (A damaged picture is a missing one.)
            picture = find_textures(&buf)
                .ok()
                .and_then(|found| found.into_iter().find(|t| t.tex.width >= 16 && t.tex.height >= 16))
                .and_then(|t| decode_tex0(&t.tex, t.palette.as_ref()).ok());
            if picture.is_some() {
                break;
            }
        }
        let Some(img) = picture else {
            out.missing.push(format!("char:{kind}"));
            continue;
        };
        let file = format!("{dir}/{kind}.png");
        write_file(&file, &encode_png(img.width, img.height, &img.rgba)?)?;
        out.characters.insert(kind as u32, ModCharacter { file, name });
    }
    Ok(out)
}
