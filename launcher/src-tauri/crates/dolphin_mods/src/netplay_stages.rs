//! A mod's random stage switch online is its own casual list.
//!
//! When the game boots for netplay, P+'s design loads `pf/stage/switch/SwitchFF.rss` as the random stage switch
//! (`RSS_EXDATA`: per page 6 bytes, byte 1 positions 31.., then a u32 of positions 0..30) and never writes it back.
//! Our copy of a mod's card gets the file with the mod's casual list on (`game_casual_stages`), each stage at its
//! place on the mod's pages (`game_stage_pages`); the rest of the file is the card's. A mod whose stage select is
//! one of its own presets (OWN_SELECT) gets that preset as the file with the casual list on. A game with stages
//! that are not played online (`game_hidden_stages`) gets them off the pages of this file and of the card's other
//! presets.
//!
//! Stage ids are `u32` (ppo-common's `game_stages`).

use std::collections::HashSet;
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;
use ppo_common::game_stages::{game_casual_stages, game_hidden_stages, game_stage_pages};

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

const SWITCH_DIR: &str = "pf/stage/switch";
const SWITCH: &str = "pf/stage/switch/SwitchFF.rss";
/// The preset whose stage select a game's netplay boot shows, by mm's id (or the release whose tables it takes: its
/// `tables`); P+'s design files only.
fn own_select(game: &str) -> Option<&'static str> {
    match ppo_common::games_catalog::tables_of(game) {
        "cobalt-1.35" => Some("pf/stage/switch/Switch00.rss"),
        _ => None,
    }
}
const PAGES: usize = 5;
const PAGE_BYTES: usize = 6;
const MAIN_BITS: usize = 31;
const SLOTS: usize = 39;
const PAGE_TABLE: usize = 0x3c;
const PAGE_TABLE_STRIDE: usize = 0x28;
const SLOT_TABLE: usize = 0x104;

/// The stage ids of a P+ v3.2 design switch file's own pages; `None` for a file without them.
pub fn switch_file_pages(rss: &[u8]) -> Option<Vec<Vec<u32>>> {
    if rss.len() < SLOT_TABLE + 2 * 0x100 {
        return None;
    }
    let mut pages = Vec::new();
    for p in 0..PAGES {
        let at = PAGE_TABLE + PAGE_TABLE_STRIDE * p;
        let count = (rss[at] as usize).min(SLOTS);
        if count == 0 {
            break;
        }
        pages.push(rss[at + 1..at + 1 + count].iter().map(|&slot| u32::from(rss[SLOT_TABLE + 2 * slot as usize])).collect());
    }
    Some(pages)
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn is_on(rss: &[u8], page: usize, pos: usize) -> bool {
    if pos < MAIN_BITS {
        (u32_at(rss, page * PAGE_BYTES + 2) >> pos) & 1 == 1
    } else {
        (rss[page * PAGE_BYTES + 1] >> (pos - MAIN_BITS)) & 1 == 1
    }
}

fn set_bits(out: &mut [u8], p: usize, main: u32, ext: u32) {
    out[p * PAGE_BYTES + 1] = ext as u8;
    out[p * PAGE_BYTES + 2..p * PAGE_BYTES + 6].copy_from_slice(&main.to_be_bytes());
}

/// A P+ v3.2 design switch file with `hide`'s stages off its own pages; `None` when no page has one (or the
/// file has no pages).
pub fn without_stages(rss: &[u8], hide: &[u32]) -> Option<Vec<u8>> {
    let pages = switch_file_pages(rss)?;
    if !pages.iter().any(|page| page.iter().any(|id| hide.contains(id))) {
        return None;
    }
    let mut out = rss.to_vec();
    for (p, page) in pages.iter().enumerate() {
        let at = PAGE_TABLE + PAGE_TABLE_STRIDE * p;
        let kept: Vec<usize> = page.iter().enumerate().filter(|(_, id)| !hide.contains(id)).map(|(pos, _)| pos).collect();
        out[at..at + PAGE_TABLE_STRIDE].fill(0);
        out[at] = kept.len() as u8;
        for (k, pos) in kept.iter().enumerate() {
            out[at + 1 + k] = rss[at + 1 + pos];
        }
        let (mut main, mut ext) = (0u32, 0u32);
        for (to, &pos) in kept.iter().enumerate() {
            if !is_on(rss, p, pos) {
                continue;
            }
            if to < MAIN_BITS {
                main |= 1 << to;
            } else {
                ext |= 1 << (to - MAIN_BITS);
            }
        }
        set_bits(&mut out, p, main, ext);
    }
    Some(out)
}

/// The switch file with exactly `stages` on (each at its place on `pages`), or `None` when it already has
/// them or is too short to be one.
pub fn random_switch(rss: &[u8], pages: &[Vec<u32>], stages: &[u32]) -> Option<Vec<u8>> {
    if rss.len() < PAGES * PAGE_BYTES || pages.len() > PAGES {
        return None;
    }
    let on: HashSet<u32> = stages.iter().copied().collect();
    let mut out = rss.to_vec();
    for p in 0..PAGES {
        let (mut main, mut ext) = (0u32, 0u32);
        if let Some(page) = pages.get(p) {
            for (pos, id) in page.iter().take(SLOTS).enumerate() {
                if !on.contains(id) {
                    continue;
                }
                if pos < MAIN_BITS {
                    main |= 1 << pos;
                } else {
                    ext |= 1 << (pos - MAIN_BITS);
                }
            }
        }
        set_bits(&mut out, p, main, ext);
    }
    (out != rss).then_some(out)
}

fn sorted_ids(pages: &[Vec<u32>]) -> Vec<u32> {
    let mut ids: Vec<u32> = pages.iter().flatten().copied().collect();
    ids.sort_unstable();
    ids
}

fn join_ids(ids: &[u32]) -> String {
    ids.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
}

/// `/^Switch.*\.rss$/i`.
fn is_preset_name(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() >= 10
        && b[..6].eq_ignore_ascii_case(b"switch")
        && b[b.len() - 4..].eq_ignore_ascii_case(b".rss")
        && !name[6..name.len() - 4].contains(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// The netplay random switch our copy of a mod's card needs (`game`: mm's id). Nothing for Project+, a game
/// whose pages or lists the launcher doesn't know, a card without the file (or the preset), a card whose page
/// table is not the launcher's, or a card whose switch is that already. With hidden stages, also the card's
/// other presets without them.
pub async fn netplay_stage_switch_fix(
    image: &str,
    folder: &str,
    game: &str,
    log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
) -> Vec<CardFile> {
    let (image, folder, game) = (image.to_owned(), folder.to_owned(), game.to_owned());
    blocking(move || netplay_stage_switch_fix_sync(&image, &folder, &game, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn netplay_stage_switch_fix_sync(image: &str, folder: &str, game: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let (Some(pages), Some(stages)) = (game_stage_pages(game), game_casual_stages(game)) else {
        return Vec::new();
    };
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, game, &pages, &stages, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s stage switch on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(
    image: &str,
    folder: &str,
    game: &str,
    pages: &[Vec<u32>],
    stages: &[u32],
    slot: &mut Option<FatImage>,
    log: Option<&dyn Fn(&str)>,
) -> Result<Vec<CardFile>, Error> {
    let say = |m: String| {
        if let Some(log) = log {
            log(&m);
        }
    };
    let fat = slot.insert(FatImage::open(image)?);
    let sd_path = format!("/{folder}/{SWITCH}");
    if !fat.exists(&sd_path)? {
        return Ok(Vec::new());
    }
    let rss = fat.read_file(&sd_path)?;
    let preset_path = own_select(game).map(|p| format!("/{folder}/{p}"));
    if let Some(p) = &preset_path {
        if !fat.exists(p)? {
            say(format!("{folder} has no {p}: its netplay stage switch is kept"));
            return Ok(Vec::new());
        }
    }
    let hide = game_hidden_stages(game);
    let card = match &preset_path {
        Some(p) => fat.read_file(p)?,
        None => rss.clone(),
    };
    // The launcher's pages are the card's without its hidden stages.
    let base = if hide.is_empty() { None } else { without_stages(&card, hide) }.unwrap_or(card);
    let own = switch_file_pages(&base);
    let fits = |o: &[Vec<u32>]| if preset_path.is_some() { sorted_ids(o) == sorted_ids(pages) } else { o == pages };
    let bad_own = own.as_deref().is_some_and(|o| !fits(o));
    let bad_preset = preset_path.is_some() && (own.is_none() || base.len() != rss.len());
    if bad_own || bad_preset || (!hide.is_empty() && own.is_none()) {
        say(format!("{folder}'s stage select is not {game}'s as the launcher knows it: its netplay stage switch is kept"));
        return Ok(Vec::new());
    }
    let missing: Vec<u32> = stages.iter().copied().filter(|id| !pages.iter().any(|page| page.contains(id))).collect();
    if !missing.is_empty() {
        say(format!("{game}'s stages {} are not on its stage select: its netplay stage switch is kept", join_ids(&missing)));
        return Ok(Vec::new());
    }
    let place: &[Vec<u32>] = match (&preset_path, &own) {
        (Some(_), Some(o)) => o,
        _ => pages,
    };
    let fixed = random_switch(&base, place, stages).unwrap_or_else(|| base.clone());
    let mut out = Vec::new();
    if fixed != rss {
        let from = preset_path.as_ref().map(|p| format!("{p}'s stage select, ")).unwrap_or_default();
        let off = if hide.is_empty() { String::new() } else { format!(", without {}", join_ids(hide)) };
        say(format!("{folder}'s netplay stage switch: {from}{game}'s casual list on ({} stages{off}, {sd_path})", stages.len()));
        out.push(CardFile { sd_path: sd_path.clone(), data: fixed });
    }
    // The card's other presets: their own switches, without the hidden stages.
    if !hide.is_empty() {
        for e in fat.readdir(&format!("/{folder}/{SWITCH_DIR}"))? {
            let preset_file = format!("/{folder}/{SWITCH_DIR}/{}", e.name);
            if e.is_directory || !is_preset_name(&e.name) || preset_file.to_lowercase() == sd_path.to_lowercase() {
                continue;
            }
            if let Some(data) = without_stages(&fat.read_file(&preset_file)?, hide) {
                say(format!("{folder}'s stage switch preset {}: without {}", e.name, join_ids(hide)));
                out.push(CardFile { sd_path: preset_file, data });
            }
        }
    }
    Ok(out)
}
