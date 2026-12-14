//! A mod's Code Menu is a file the game loads to 0x804E0000: `pf/menu3/data.cmnu` when it boots
//! offline, `pf/menu3/dnet.cmnu` when it boots for netplay (P+'s Netplay Launcher and `NETPLAY.GCT`),
//! as every online game and the plugin's own offline play do. Code Menu Builder add-ons find their
//! lines through addresses fixed when the menu was built: the add-on's index
//! (`Source/CM_Addons/<addon>/idx.dat`) and the menu's own table of add-on line addresses at its end.
//! Cobalt X builds both from data.cmnu while its dnet.cmnu has its lines elsewhere; our copy of such a
//! card keeps dnet.cmnu's lines and gets each add-on index and data.cmnu's add-on table pointing at
//! dnet.cmnu's same lines (the k-th line of a text in data.cmnu is the k-th line of that text in
//! dnet.cmnu).
//!
//! The port of `mods/netplay_menu.ts`. Offsets are `i64` (the original's numbers: a menu's first
//! address below 0x804E0000 gives a negative walk end).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::plus_family::code_folders;
use crate::save_import::blocking;

const CODE_MENU: i64 = 0x804e0000;
const PAGE_HEADER: i64 = 0x14;

/// The entries of a menu file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodeMenuEntries {
    /// Where each entry starts (pages' lines, comments, prints), with its text, in walk order (which
    /// is ascending).
    pub at: Vec<(i64, String)>,
    /// Where the walk of the pages ended.
    pub end: i64,
}

impl CodeMenuEntries {
    pub fn has(&self, offset: i64) -> bool {
        self.at.binary_search_by_key(&offset, |(o, _)| *o).is_ok()
    }

    pub fn get(&self, offset: i64) -> Option<&str> {
        self.at.binary_search_by_key(&offset, |(o, _)| *o).ok().map(|i| self.at[i].1.as_str())
    }
}

fn u16_at(b: &[u8], i: i64) -> i64 {
    let i = i as usize;
    i64::from(u16::from_be_bytes([b[i], b[i + 1]]))
}

fn u32_at(b: &[u8], i: i64) -> i64 {
    let i = i as usize;
    i64::from(u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]))
}

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// The entries of a menu file, walked as the plugin walks them (online_menu.cpp codeMenuNext).
pub fn code_menu_entries(menu: &[u8]) -> CodeMenuEntries {
    let mut at = Vec::new();
    let len = menu.len() as i64;
    if len < 0x40 {
        return CodeMenuEntries { at, end: 0 };
    }
    let mut q = u32_at(menu, 4) - CODE_MENU;
    while q >= 0x40 && q + 0x20 <= len {
        let mut line = q;
        if u16_at(menu, q) == 0 {
            line = q + PAGE_HEADER;
            if line + 8 > len {
                break;
            }
        }
        let size = u16_at(menu, line);
        let kind = menu[line as usize + 2];
        if size < 8 || size & 3 != 0 || kind > 8 || line + size > len {
            break;
        }
        let text = (i64::from(menu[line as usize + 5]) << 8) | i64::from(menu[line as usize + 6]);
        let from = line + text;
        let stop = if from < len { menu[from as usize..].iter().position(|&c| c == 0).map(|p| from + p as i64) } else { None };
        let last = match stop {
            Some(s) if s <= line + size => s,
            _ => line + size,
        };
        at.push((line, if text < size { latin1(&menu[from as usize..last as usize]) } else { String::new() }));
        q = line + size;
    }
    CodeMenuEntries { at, end: q }
}

/// Each entry of `from` as the entry of `to` with the same text and the same rank among those (or none).
pub fn line_map(from: &CodeMenuEntries, to: &CodeMenuEntries) -> BTreeMap<i64, i64> {
    let mut by_text: HashMap<&str, Vec<i64>> = HashMap::new();
    for (offset, text) in &to.at {
        by_text.entry(text.as_str()).or_default().push(*offset);
    }
    let mut count: HashMap<&str, usize> = HashMap::new();
    for (_, text) in &from.at {
        *count.entry(text.as_str()).or_default() += 1;
    }
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut out = BTreeMap::new();
    for (offset, text) in &from.at {
        let k = seen.entry(text.as_str()).or_default();
        let rank = *k;
        *k += 1;
        if let Some(list) = by_text.get(text.as_str()) {
            if let Some(&there) = list.get(rank) {
                if list.len() == count[text.as_str()] {
                    out.insert(*offset, there);
                }
            }
        }
    }
    out
}

/// An add-on index (a header word 0xFFFFFFFF, then line addresses) built for data.cmnu, with dnet.cmnu's
/// same lines in it; `None` when it is not data.cmnu's, when every line is where it is in dnet.cmnu
/// already, or when a line has no match there.
pub fn remap_index(index: &[u8], data: &CodeMenuEntries, map: &BTreeMap<i64, i64>) -> Option<Vec<u8>> {
    let mut out = index.to_vec();
    let mut moved = false;
    let mut pointers = 0;
    let mut i = 0usize;
    while i + 4 <= index.len() {
        let word = u32_at(index, i as i64);
        if word != 0xffff_ffff {
            let at = word - CODE_MENU;
            if !data.has(at) {
                return None;
            }
            let there = *map.get(&at)?;
            pointers += 1;
            if there != at {
                moved = true;
                out[i..i + 4].copy_from_slice(&((CODE_MENU + there) as u32).to_be_bytes());
            }
        }
        i += 4;
    }
    (pointers > 0 && moved).then_some(out)
}

/// data.cmnu's add-on table: where it starts and its line offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonTable {
    pub at: i64,
    pub lines: Vec<i64>,
}

/// data.cmnu's add-on table: the run of line addresses after its pages, as [offset, line offsets];
/// `None` when there is none. `Err` is the RangeError Node's `readUInt32BE` throws where the original
/// starts reading before the file (a walk end below zero: a menu with no lines whose first address is
/// below 0x804E0000).
pub fn addon_table(menu: &[u8], entries: &CodeMenuEntries) -> Result<Option<AddonTable>, String> {
    let len = menu.len() as i64;
    // `entries.end & ~3`: JavaScript's 32-bit integer.
    let mut start = i64::from((entries.end as i32) & !3);
    while start + 4 <= len {
        let mut lines = Vec::new();
        let mut i = start;
        while i + 4 <= len {
            if i < 0 {
                return Err(format!("The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {i}", len - 4));
            }
            let at = u32_at(menu, i) - CODE_MENU;
            if !entries.has(at) {
                break;
            }
            lines.push(at);
            i += 4;
        }
        if lines.len() >= 2 {
            return Ok(Some(AddonTable { at: start, lines }));
        }
        start += 4;
    }
    Ok(None)
}

/// A file our copy of a card has in place of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardFile {
    pub sd_path: String,
    pub data: Vec<u8>,
}

/// The files our copy of a mod's card needs in place of its own so that its add-ons find their lines in
/// dnet.cmnu. Nothing for a card whose add-on indexes fit dnet.cmnu, that has none, or that cannot be read.
pub async fn netplay_menu_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || netplay_menu_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn netplay_menu_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s Code Menu on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let data_path = format!("/{folder}/pf/menu3/data.cmnu");
    let dnet_path = format!("/{folder}/pf/menu3/dnet.cmnu");
    let mut addons = String::new();
    for codes in code_folders(folder) {
        let p = format!("/{codes}/Source/CM_Addons");
        if fat.exists(&p)? {
            addons = p;
            break;
        }
    }
    if !fat.exists(&data_path)? || !fat.exists(&dnet_path)? || addons.is_empty() {
        return Ok(Vec::new());
    }
    let data = fat.read_file(&data_path)?;
    let dnet = fat.read_file(&dnet_path)?;
    if data == dnet {
        return Ok(Vec::new());
    }
    let data_entries = code_menu_entries(&data);
    let dnet_entries = code_menu_entries(&dnet);
    let map = line_map(&data_entries, &dnet_entries);
    let mut out = Vec::new();
    for addon in fat.readdir(&addons)? {
        if !addon.is_directory || addon.name.starts_with('.') {
            continue;
        }
        let index_path = format!("{addons}/{}/idx.dat", addon.name);
        if !fat.exists(&index_path)? {
            continue;
        }
        if let Some(fixed) = remap_index(&fat.read_file(&index_path)?, &data_entries, &map) {
            out.push(CardFile { sd_path: index_path, data: fixed });
        }
    }
    if out.is_empty() {
        return Ok(out);
    }
    // The codesets' add-on slots, as data.cmnu has them, holding dnet.cmnu's lines.
    let table = addon_table(&data, &data_entries).map_err(|m| Error::new(m))?;
    if let Some(table) = table {
        if table.at >= dnet_entries.end && table.lines.iter().all(|l| map.contains_key(l)) {
            let size = (dnet.len() as i64).max(table.at + 4 * table.lines.len() as i64) as usize;
            let mut menu = vec![0u8; size];
            menu[..dnet.len()].copy_from_slice(&dnet);
            for (i, l) in table.lines.iter().enumerate() {
                let at = (table.at + 4 * i as i64) as usize;
                menu[at..at + 4].copy_from_slice(&((CODE_MENU + map[l]) as u32).to_be_bytes());
            }
            if menu != dnet {
                out.push(CardFile { sd_path: dnet_path, data: menu });
            }
        }
    }
    if let Some(log) = log {
        let paths: Vec<&str> = out.iter().map(|f| f.sd_path.as_str()).collect();
        log(&format!(
            "{folder}'s add-ons are built for data.cmnu: the online card points them at dnet.cmnu's lines ({})",
            paths.join(", ")
        ));
    }
    Ok(out)
}
