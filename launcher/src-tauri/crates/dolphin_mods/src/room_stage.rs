//! The online waiting room's stage on a card without its Training Room.
//!
//! The waiting room is stage kind 0x37, which P+'s stage files load as the card has it: `pf/stage/stageslot/37.asl`
//! names a param file for each held button, and each `pf/stage/stageinfo/<name>.param` (STEX) names the stage's
//! file. A card that kept the ASL and params but dropped the stage files (REX Raturdays TE 1.2.0) gets each param
//! the room's ASL names replaced with a stand-in's: the card's own Online Training when it ships one, else Hammer
//! Express. Nothing for a card whose room has its files, has no ASL for it, or has neither stand-in.
//!
//! The port of `mods/room_stage.ts`.

use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

const ROOM_ASL: &str = "pf/stage/stageslot/37.asl";
const ROOM_STAGE: &str = "Training";
/// The stand-ins, first choice first: the card's own Online Training, then Hammer Express.
const STAND_INS: [&str; 2] = ["Online_Training", "Hammer_Express"];
// Brawl's own Online Training, on the disc (never on a card).
const DISC_ROOM_FILE: &str = "ONLINETRAINING";

fn latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// `buf.toString("latin1", at, end-of-string)`: up to the first zero byte from `at`, or the end.
fn c_string(b: &[u8], at: usize) -> String {
    let end = b[at..].iter().position(|&c| c == 0).map_or(b.len(), |p| at + p);
    latin1(&b[at..end])
}

fn u16_at(b: &[u8], i: usize) -> usize {
    usize::from(u16::from_be_bytes([b[i], b[i + 1]]))
}

fn u32_at(b: &[u8], i: usize) -> u64 {
    u64::from(u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]))
}

/// The param names an ASL (stage slot) file lists: "ASLS", u16 count, u16 names' offset, then {u16 buttons, u16 name}.
pub fn asl_names(asl: &[u8]) -> Vec<String> {
    if asl.len() < 8 || &asl[0..4] != b"ASLS" {
        return Vec::new();
    }
    let count = u16_at(asl, 4);
    let names = u16_at(asl, 6);
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < count && 8 + 4 * i + 4 <= asl.len() {
        let at = names + u16_at(asl, 8 + 4 * i + 2);
        i += 1;
        if at >= asl.len() {
            continue;
        }
        let name = c_string(asl, at);
        if !name.is_empty() && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The stage file's name a STEX param names (its +0x1C, from the strings at its +0x04), or `None`.
pub fn stex_stage_file(param: &[u8]) -> Option<String> {
    if param.len() < 0x2c || &param[0..4] != b"STEX" {
        return None;
    }
    let at = u32_at(param, 4) + u32_at(param, 0x1c);
    if at >= param.len() as u64 {
        return None;
    }
    Some(c_string(param, at as usize)).filter(|s| !s.is_empty())
}

/// Whether the card's stage files have `name`'s (`STG<name>.pac`, or one of its substages' `STG<name>_<sub>.pac`).
/// (`toUpperCase` and the index after the stem in UTF-16 units, as the original.)
fn has_stage_file(files: &[String], name: &str) -> bool {
    let stem: Vec<u16> = format!("STG{name}").to_uppercase().encode_utf16().collect();
    files.iter().any(|f| {
        let n: Vec<u16> = f.to_uppercase().encode_utf16().collect();
        n.starts_with(&stem) && matches!(n.get(stem.len()), Some(&c) if c == u16::from(b'.') || c == u16::from(b'_'))
    })
}

/// The files our copy of a mod's card needs so that its waiting room has a stage. Nothing on any other card; a
/// card it cannot read gets nothing.
pub async fn room_stage_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || room_stage_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn room_stage_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s waiting room stage on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let root = format!("/{folder}/pf/stage");
    let asl_path = format!("/{folder}/{ROOM_ASL}");
    if !fat.exists(&asl_path)? || !fat.exists(&format!("{root}/melee"))? {
        return Ok(Vec::new());
    }
    let params = asl_names(&fat.read_file(&asl_path)?);
    let room_param = format!("{root}/stageinfo/{ROOM_STAGE}.param");
    if params.is_empty() || !fat.exists(&room_param)? {
        return Ok(Vec::new());
    }
    let room_file = stex_stage_file(&fat.read_file(&room_param)?);
    let melee: Vec<String> = fat.readdir(&format!("{root}/melee"))?.into_iter().filter(|e| !e.is_directory).map(|e| e.name).collect();
    let Some(room_file) = room_file else { return Ok(Vec::new()) };
    if room_file.to_uppercase() == DISC_ROOM_FILE || has_stage_file(&melee, &room_file) {
        return Ok(Vec::new());
    }
    let mut stand_in: Option<(&str, Vec<u8>)> = None;
    for name in STAND_INS {
        let stand_in_path = format!("{root}/stageinfo/{name}.param");
        if !fat.exists(&stand_in_path)? {
            continue;
        }
        let data = fat.read_file(&stand_in_path)?;
        if stex_stage_file(&data).is_some_and(|f| has_stage_file(&melee, &f)) {
            stand_in = Some((name, data));
            break;
        }
    }
    let Some((stand_in_name, stand_in)) = stand_in else {
        if let Some(log) = log {
            log(&format!(
                "{folder}'s card has no files for the waiting room's stage ({room_file}) and no {}: left as it is",
                STAND_INS.join(" or ")
            ));
        }
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for name in &params {
        let p = format!("{root}/stageinfo/{name}.param");
        if fat.exists(&p)? {
            out.push(CardFile { sd_path: p, data: stand_in.clone() });
        }
    }
    if let Some(log) = log {
        let paths: Vec<&str> = out.iter().map(|f| f.sd_path.as_str()).collect();
        log(&format!(
            "{folder}'s card has no files for the waiting room's stage ({room_file}): the online card plays the room on {stand_in_name} ({})",
            paths.join(", ")
        ));
    }
    Ok(out)
}
