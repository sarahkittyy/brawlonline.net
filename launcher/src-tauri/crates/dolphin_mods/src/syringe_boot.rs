//! Syringe for a mod whose codes have none (Brawl Minus 5.1.5; docs/design/brawl-minus.md).
//!
//! Our online plugin is a Syringe plugin: P+'s codeset and its mods' make a heap for it and load `sy_core.rel`, which
//! loads every file of the mod's `pf/plugins`. Brawl Minus is built on P+'s codes (its File Patch Code, stage files and
//! BrawlEx) without that one. Our copy of such a card has `sy_core.rel` as a file of its own and the codeset with
//! Syringe's three boot codes at its end (tools/gamecode/syringe/boot.S). They sit where P+Ex's do, below BrawlEx's heap,
//! so a card without BrawlEx where P+Ex has it gets nothing.
//!
//! The codeset is part of the build's key, so mm's table lists the key with these codes beside the release's own.

use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::plus_family::code_folders;
use crate::save_import::blocking;

/// boot.S as Gecko C2 codes, and Syringe's core as built from game-code/lib/Syriinge (both by tools/gamecode/syringe/build.py).
pub const BOOT_CODES: &[u8] = include_bytes!("syringe/boot_codes.bin");
pub const SY_CORE: &[u8] = include_bytes!("syringe/sy_core.rel");

const CORE_PATH: &str = "module/sy_core.rel";
/// The codesets a launcher boots whole (NETBOOST.GCT and BOOST.GCT are loaded by a code in these).
const BOOTED: [&str; 2] = ["NETPLAY.GCT", "RSBE01.GCT"];
const GCT_HEADER: [u8; 8] = [0x00, 0xd0, 0xc0, 0xde, 0x00, 0xd0, 0xc0, 0xde];
const GCT_END: [u8; 8] = [0xf0, 0, 0, 0, 0, 0, 0, 0];
/// The name Syringe's codes give their heap.
const SYRINGE: &[u8] = b"Syringe\0";
/// BrawlEx's heap where P+Ex's codes put it (the data of its slot table's code: 0x80B84500, 0x817BA5A0).
const BRAWLEX_HEAP: [u8; 8] = [0x80, 0xb8, 0x45, 0x00, 0x81, 0x7b, 0xa5, 0xa0];
/// Where the code handler puts the codeset, and the end of the room for it.
const CODES_ROOM: usize = 0x8058_0000 - 0x8056_6528;

/// The addresses [`BOOT_CODES`] hook.
fn hooks() -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= BOOT_CODES.len() {
        let word = |i: usize| u32::from_be_bytes([BOOT_CODES[i], BOOT_CODES[i + 1], BOOT_CODES[i + 2], BOOT_CODES[i + 3]]);
        out.push(word(at) & 0x01ff_ffff);
        at += 8 + 8 * word(at + 4) as usize;
    }
    out
}

/// `gct` with Syringe's boot codes at its end; `None` when it has Syringe, is no codeset of BrawlEx's as P+Ex has it,
/// already has a code where they hook, or has no room for them.
pub fn with_syringe(gct: &[u8]) -> Option<Vec<u8>> {
    let has = |what: &[u8]| gct.windows(what.len()).any(|w| w == what);
    if !gct.starts_with(&GCT_HEADER) || !gct.ends_with(&GCT_END) || has(SYRINGE) || !has(&BRAWLEX_HEAP) {
        return None;
    }
    if gct.len() + BOOT_CODES.len() > CODES_ROOM {
        return None;
    }
    // (any code of a line's place: a write (04) or a hook (C2, 06) of the address)
    let hooked = hooks();
    let clash = gct.chunks_exact(8).any(|line| {
        let word = u32::from_be_bytes([line[0], line[1], line[2], line[3]]);
        matches!(word >> 25, 0x02 | 0x03 | 0x61) && hooked.contains(&(word & 0x01ff_ffff))
    });
    if clash {
        return None;
    }
    let mut out = gct[..gct.len() - GCT_END.len()].to_vec();
    out.extend_from_slice(BOOT_CODES);
    out.extend_from_slice(&GCT_END);
    Some(out)
}

/// The files our copy of a mod's card needs for the online plugin to load: its codesets with Syringe's codes and
/// `sy_core.rel`. Nothing for a card with Syringe (every other mod's); a card it cannot read gets nothing.
pub async fn syringe_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || syringe_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn syringe_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let result = FatImage::open(image).and_then(|mut fat| {
        let files = fix_in(&mut fat, folder);
        let _ = fat.close();
        files
    });
    match result {
        Ok(files) => {
            if let (Some(log), Some(codes)) = (log, files.first()) {
                log(&format!("{folder}'s codes load no plugins: the copy has Syringe's codes in {}", codes.sd_path));
            }
            files
        }
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s plugin loader on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(fat: &mut FatImage, folder: &str) -> Result<Vec<CardFile>, Error> {
    let mut out = Vec::new();
    for codes in code_folders(folder) {
        for name in BOOTED {
            let sd_path = format!("/{codes}/{name}");
            if !fat.exists(&sd_path)? {
                continue;
            }
            // One codeset with Syringe and one without is no card this knows.
            let Some(data) = with_syringe(&fat.read_file(&sd_path)?) else {
                return Ok(Vec::new());
            };
            out.push(CardFile { sd_path, data });
        }
        if !out.is_empty() {
            break;
        }
    }
    if !out.is_empty() {
        out.push(CardFile { sd_path: format!("/{folder}/pf/{CORE_PATH}"), data: SY_CORE.to_vec() });
    }
    Ok(out)
}
