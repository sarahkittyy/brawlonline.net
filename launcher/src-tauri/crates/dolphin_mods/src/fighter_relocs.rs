//! A fighter's move scripts with a relocation entry on a number.
//!
//! A fighter's moveset (`pf/fighter/<name>/Fit<Name>.pac`: an ARC whose first file, at 0x60, is type 1 index 0) has a
//! table of the words that hold an offset into it (header: size, table offset, entry count, sections, externals; data
//! offsets count from 0x20). When the file loads, the game adds the moveset's address in memory to each of them. Each
//! PSA event is a pair {event id, offset of its arguments}, and each argument a pair {type, value}: only a type 2
//! (pointer) value is an offset.
//!
//! Some mods' files list a number among them. REX 0.5's and Raturdays' Master Chief list the SDI multiplier (a scalar,
//! 0) and the flags (0x39033A00) of up-tilt hit 4's first hitbox (`06150F00` id 0), so in the game the SDI multiplier
//! is the moveset's address / 60000, about -30768 (P+'s ASDI then throws a victim holding a direction into the blast
//! zone), and the flags are 0x39033A00 + that address. Two machines that load the file at different addresses play
//! that hit differently: the "Chief up-tilt" desyncs (bug reports #550, #572, #621, #622, #664, #692). Bayonetta on
//! REX and Cobalt (DownAttackU's body collision `06050100`, 2) and Combo Mode's Dedede Special and Roy Ex have one each.
//!
//! Our copy of such a card has those entries off the table, and the file is otherwise as it came: the game reads the
//! values the mod's authors wrote, on every machine. Only arguments of collision events (`06xxxxxx`), none of which
//! takes a pointer: an event elsewhere whose offset argument is not typed 2 (Chief's `00090100`) still needs its entry.
//!
//! Offsets are `i64` (JavaScript numbers' range: no sum of two words overflows).

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

const ARC_MAGIC: u32 = 0x41524300; // "ARC\0"
const SUBFILE_HEADER: usize = 0x40;
const MOVESET_AT: usize = 0x60;
const DATA_BASE: usize = 0x20;
const MOVESET_TYPE: u16 = 1;
const COLLISION_GROUP: u32 = 0x06;
const POINTER: u32 = 2;
const MAX_ARG_TYPE: u32 = 6;
const MAX_ARGS: u32 = 32;

struct Moveset {
    size: i64,
    table: i64,
    count: i64,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn moveset(pac: &[u8]) -> Option<Moveset> {
    if pac.len() < MOVESET_AT + DATA_BASE || u32_at(pac, 0) != ARC_MAGIC {
        return None;
    }
    if u16_at(pac, SUBFILE_HEADER) != MOVESET_TYPE || u16_at(pac, SUBFILE_HEADER + 2) != 0 {
        return None;
    }
    let arc_size = i64::from(u32_at(pac, SUBFILE_HEADER + 4));
    if MOVESET_AT as i64 + arc_size > pac.len() as i64 {
        return None;
    }
    let size = i64::from(u32_at(pac, MOVESET_AT));
    let table = i64::from(u32_at(pac, MOVESET_AT + 4));
    let count = i64::from(u32_at(pac, MOVESET_AT + 8));
    let sections = i64::from(u32_at(pac, MOVESET_AT + 12)) + i64::from(u32_at(pac, MOVESET_AT + 16));
    if size > arc_size || DATA_BASE as i64 + table + count * 4 + sections * 8 > size {
        return None;
    }
    Some(Moveset { size, table, count })
}

/// Whether `pac`'s head (its first 0x48 bytes) is an ARC whose first file is a moveset.
pub fn is_moveset_head(head: &[u8]) -> bool {
    head.len() >= SUBFILE_HEADER + 4
        && u32_at(head, 0) == ARC_MAGIC
        && u16_at(head, SUBFILE_HEADER) == MOVESET_TYPE
        && u16_at(head, SUBFILE_HEADER + 2) == 0
}

/// The relocation entries (their indices in the table) of `pac`'s moveset that point at a collision event's argument
/// of a type other than pointer, ascending. Empty for a file that is not a moveset or has none.
pub fn stray_collision_relocs(pac: &[u8]) -> Vec<u32> {
    let Some(m) = moveset(pac) else {
        return Vec::new();
    };
    // Every word read lies before the table, which `moveset` found inside the file.
    let data = (MOVESET_AT + DATA_BASE) as i64;
    let u32_of = |offset: i64| i64::from(u32_at(pac, (data + offset) as usize));
    // (An insertion-ordered map: a repeated target keeps its first place and its last index. The result is sorted, so the
    // order the targets are visited in does not show.)
    let mut targets: HashMap<i64, u32> = HashMap::new();
    let mut order: Vec<i64> = Vec::new();
    for i in 0..m.count {
        let t = u32_of(m.table + 4 * i);
        if t % 4 != 0 || t + 4 > m.table {
            return Vec::new();
        }
        if targets.insert(t, i as u32).is_none() {
            order.push(t);
        }
    }
    let mut out = BTreeSet::new();
    for at in order {
        if at < 4 {
            continue;
        }
        let event = u32_of(at - 4) as u32;
        let args = u32_of(at);
        let n = (event >> 8) & 0xff;
        if event >> 24 != COLLISION_GROUP || event & 0xff != 0 || n < 1 || n > MAX_ARGS {
            continue;
        }
        if args % 4 != 0 || args + 8 * i64::from(n) > m.table {
            continue;
        }
        let types: Vec<u32> = (0..i64::from(n)).map(|j| u32_of(args + 8 * j) as u32).collect();
        if types.iter().any(|&t| t > MAX_ARG_TYPE) {
            continue;
        }
        for (j, &kind) in types.iter().enumerate() {
            if let Some(&entry) = targets.get(&(args + 8 * j as i64 + 4)) {
                if kind != POINTER {
                    out.insert(entry);
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Where the names of moveset `m`'s sections end in `pac`: its stated end, or past it when the last name runs over it.
/// Combo Mode's Roy Ex has an entry added to its table and the stated size left 4 short, so its last name,
/// `statusAnimCmd_Catch`, ends 4 bytes later. Looked for only up to the archive's next file (at a multiple of 0x20).
fn names_end(pac: &[u8], m: &Moveset) -> usize {
    let stated = MOVESET_AT + m.size as usize;
    let arc_end = MOVESET_AT + u32_at(pac, SUBFILE_HEADER + 4) as usize;
    let limit = arc_end.next_multiple_of(0x20).min(pac.len());
    // `moveset` found the sections inside the file.
    let sections_at = MOVESET_AT + DATA_BASE + (m.table + m.count * 4) as usize;
    let sections = (u32_at(pac, MOVESET_AT + 12) + u32_at(pac, MOVESET_AT + 16)) as usize;
    let names_at = sections_at + sections * 8;
    (0..sections)
        .filter_map(|i| {
            let name_at = names_at + u32_at(pac, sections_at + 8 * i + 4) as usize;
            let len = pac.get(name_at..limit)?.iter().position(|&b| b == 0)?;
            Some(name_at + len + 1)
        })
        .fold(stated, usize::max)
}

/// `pac` with relocation entries `entries` taken off its moveset's table: the entries after them and the sections and
/// names that follow move up (whole: [`names_end`]; the game links a fighter's shared scripts by these names, and Roy
/// Ex without his `statusAnimCmd_Catch` froze when he grabbed, bug report #1199), the bytes freed at the end are zero,
/// and every size is as it was. `Borrowed` (the
/// same bytes) for a file that is not a moveset or no entries.
pub fn without_relocs<'a>(pac: &'a [u8], entries: &[u32]) -> Cow<'a, [u8]> {
    let Some(m) = moveset(pac) else {
        return Cow::Borrowed(pac);
    };
    if entries.is_empty() {
        return Cow::Borrowed(pac);
    }
    let drop: HashSet<u32> = entries.iter().copied().collect();
    let table_at = (MOVESET_AT + DATA_BASE) as i64 + m.table;
    let end = names_end(pac, &m);
    let mut body: Vec<u8> = Vec::new();
    let mut kept: u32 = 0;
    for i in 0..m.count {
        if !drop.contains(&(i as u32)) {
            let at = (table_at + 4 * i) as usize;
            body.extend_from_slice(&pac[at..at + 4]);
            kept += 1;
        }
    }
    body.extend_from_slice(&pac[(table_at + 4 * m.count) as usize..end]);
    let mut out = pac.to_vec();
    out[table_at as usize..end].fill(0);
    out[table_at as usize..table_at as usize + body.len()].copy_from_slice(&body);
    out[MOVESET_AT + 8..MOVESET_AT + 12].copy_from_slice(&kept.to_be_bytes());
    Cow::Owned(out)
}

/// JavaScript's `.` (any character but a line terminator).
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `/^fit.*\.pac$/i` (no `u` flag: only ASCII letters fold).
fn is_moveset_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 7
        && b[..3].eq_ignore_ascii_case(b"fit")
        && b[b.len() - 4..].eq_ignore_ascii_case(b".pac")
        && !name[3..name.len() - 4].chars().any(is_line_terminator)
}

/// `/(\d\d\.pac$|motion)/i`: a costume (FitMario00.pac, FitMarioEtc05.pac) or an animation file, never the moveset.
fn is_not_moveset(name: &str) -> bool {
    let b = name.as_bytes();
    let numbered = b.len() >= 6
        && b[b.len() - 4..].eq_ignore_ascii_case(b".pac")
        && b[b.len() - 6].is_ascii_digit()
        && b[b.len() - 5].is_ascii_digit();
    numbered || name.to_ascii_lowercase().contains("motion")
}

/// Whether `sd_path` is in `folder`'s fighter folder (`/<folder>/pf/fighter/...`, any case): one of
/// [`fighter_reloc_fix`]'s files among a card's online files.
pub fn is_fighter_file(sd_path: &str, folder: &str) -> bool {
    let Some(rest) = sd_path.strip_prefix('/').and_then(|p| p.strip_prefix(folder)).and_then(|p| p.strip_prefix("/pf/")) else {
        return false;
    };
    match rest.split_once('/') {
        Some((dir, file)) => dir.eq_ignore_ascii_case("fighter") && !file.is_empty(),
        None => false,
    }
}

/// The fighter files our copy of a mod's card needs in place of its own: each moveset with a relocation entry on a
/// collision event's number, without it. Nothing on a card that has none; a card it cannot read gets nothing.
/// (`fighterRelocFix(image, folder, log)`.)
pub async fn fighter_reloc_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || fighter_reloc_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn fighter_reloc_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s fighter files on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    // The card's own spelling (REX: pf/Fighter), so that what is written goes over its file.
    let pf = format!("/{folder}/pf");
    let fighters = if fat.exists(&pf)? {
        fat.readdir(&pf)?.into_iter().find(|e| e.is_directory && e.name.to_lowercase() == "fighter")
    } else {
        None
    };
    let Some(fighters) = fighters else {
        return Ok(Vec::new());
    };
    let root = format!("{pf}/{}", fighters.name);
    let mut out = Vec::new();
    let mut dirs: Vec<String> = fat.readdir(&root)?.into_iter().filter(|e| e.is_directory).map(|e| e.name).collect();
    dirs.sort_by(|a, b| ppo_common::js::compare(a, b));
    for dir in dirs {
        let mut names: Vec<String> = fat
            .readdir(&format!("{root}/{dir}"))?
            .into_iter()
            .filter(|e| !e.is_directory && is_moveset_name(&e.name) && !is_not_moveset(&e.name))
            .map(|e| e.name)
            .collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        for name in names {
            let sd_path = format!("{root}/{dir}/{name}");
            if !is_moveset_head(&fat.read_file_head(&sd_path, (SUBFILE_HEADER + 4) as i64)?) {
                continue;
            }
            let pac = fat.read_file(&sd_path)?;
            let stray = stray_collision_relocs(&pac);
            if stray.is_empty() {
                continue;
            }
            out.push(CardFile { sd_path, data: without_relocs(&pac, &stray).into_owned() });
            let data = MOVESET_AT + DATA_BASE;
            let table = u32_at(&pac, MOVESET_AT + 4) as usize;
            let at: Vec<String> = stray.iter().map(|&i| format!("0x{:x}", u32_at(&pac, data + table + 4 * i as usize))).collect();
            if let Some(log) = log {
                log(&format!("{folder}'s {dir}/{name} relocated {} collision value(s) ({}): taken off", stray.len(), at.join(", ")));
            }
        }
    }
    Ok(out)
}
