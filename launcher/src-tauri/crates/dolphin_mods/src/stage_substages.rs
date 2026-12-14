//! A random stage variant whose file the card does not have.
//!
//! P+'s stage files build a stage's file name from its STEX param: `STG<file>_<substage>.pac`. A param whose
//! operation type (+0x16) is random picks the substage with `randi(range)` (+0x17) from the suffixes listed at
//! +0x2C. When one of those files is not on the card the game crashes in the match's loading (Cobalt X 1.35's
//! Shadow Moses, bug report #559). Our copy of such a card has the nearest variant before the missing one (else
//! after it) under the missing one's name, for a stage that has some of its variants on the card.
//!
//! The port of `mods/stage_substages.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;
use serde::Serialize;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

// Brawl's stage files with substages on the disc (`STG<stem>_<n>.pac`): a card may hold some of them and leave the
// rest to the disc.
const DISC_STEMS: [&str; 8] = ["METALGEAR", "EMBLEM", "VILLAGE", "MARIOPAST", "TENGAN", "STARFOX", "EDIT", "TARGETLV"];

const KEEP_SUBSTAGE: u16 = 0x20;
const DUAL_PAC: u16 = 0x08;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StexSubstages {
    pub file: String,
    pub random: bool,
    pub range: u8,
    pub substages: Vec<String>,
}

fn stex_string(param: &[u8], at: u64) -> Option<String> {
    if at >= param.len() as u64 {
        return None;
    }
    let at = at as usize;
    let end = param[at..].iter().position(|&c| c == 0).map_or(param.len(), |p| at + p);
    Some(param[at..end].iter().map(|&c| c as char).collect())
}

fn u32_at(b: &[u8], i: usize) -> u64 {
    u64::from(u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]))
}

/// A STEX param's stage file and its random substages (`random` false: it picks none), or `None` when it is not one.
pub fn stex_substages(param: &[u8]) -> Option<StexSubstages> {
    if param.len() < 0x2c || &param[0..4] != b"STEX" {
        return None;
    }
    let strings = u32_at(param, 4);
    let file = stex_string(param, strings + u32_at(param, 0x1c)).filter(|f| !f.is_empty())?;
    if strings < 0x2c || strings > param.len() as u64 {
        return None;
    }
    let flags = u16::from_be_bytes([param[0x14], param[0x15]]);
    let kind = param[0x16];
    let range = param[0x17];
    let mut substages = Vec::new();
    let mut at = 0x2c;
    while at + 4 <= strings as usize {
        substages.push(stex_string(param, strings + u32_at(param, at)).unwrap_or_default());
        at += 4;
    }
    let random = flags & (KEEP_SUBSTAGE | DUAL_PAC) == 0 && kind != 0 && kind != 0xff && range > 0;
    Some(StexSubstages { file, random, range, substages })
}

/// The files our copy of a mod's card needs so that every random stage variant it can pick loads. Nothing on any
/// other card; a card it cannot read gets nothing.
pub async fn substage_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || substage_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn substage_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s stage variants on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let root = format!("/{folder}/pf/stage");
    if !fat.exists(&format!("{root}/stageinfo"))? || !fat.exists(&format!("{root}/melee"))? {
        return Ok(Vec::new());
    }
    let mut melee: HashMap<String, String> = HashMap::new();
    for e in fat.readdir(&format!("{root}/melee"))? {
        if !e.is_directory {
            melee.insert(e.name.to_uppercase(), e.name);
        }
    }
    let mut params: Vec<String> = fat
        .readdir(&format!("{root}/stageinfo"))?
        .into_iter()
        .filter(|e| !e.is_directory && e.name.to_lowercase().ends_with(".param"))
        .map(|e| e.name)
        .collect();
    params.sort_by(|a, b| ppo_common::js::compare(a, b));
    let mut out = Vec::new();
    let mut added: HashSet<String> = HashSet::new();
    for name in &params {
        let Some(stex) = stex_substages(&fat.read_file(&format!("{root}/stageinfo/{name}"))?) else { continue };
        if !stex.random || usize::from(stex.range) > stex.substages.len() || DISC_STEMS.contains(&stex.file.to_uppercase().as_str()) {
            continue;
        }
        let files: Vec<String> = stex.substages[..usize::from(stex.range)].iter().map(|s| format!("STG{}_{s}.pac", stex.file)).collect();
        let have: Vec<Option<String>> = files.iter().map(|f| melee.get(&f.to_uppercase()).cloned()).collect();
        if have.iter().all(Option::is_none) || have.iter().all(Option::is_some) {
            continue;
        }
        for i in 0..files.len() {
            let upper = files[i].to_uppercase();
            if have[i].is_some() || added.contains(&upper) {
                continue;
            }
            let at = |k: isize| if k >= 0 { have.get(k as usize).and_then(|h| h.as_deref()) } else { None };
            let mut from: Option<&str> = None;
            let mut d = 1isize;
            while from.is_none() && (d as usize) < files.len() {
                from = at(i as isize - d).or_else(|| at(i as isize + d));
                d += 1;
            }
            let stand_in = from.expect("a variant on the card").to_owned();
            // `.toUpperCase().replace(/\.PAC$/, ".pac")`
            let sd_name = match upper.strip_suffix(".PAC") {
                Some(stem) => format!("{stem}.pac"),
                None => upper.clone(),
            };
            let sd_path = format!("{root}/melee/{sd_name}");
            let data = fat.read_file(&format!("{root}/melee/{stand_in}"))?;
            out.push(CardFile { sd_path, data });
            added.insert(upper);
            if let Some(log) = log {
                log(&format!(
                    "{folder}'s {name} can pick {}, which the card does not have: the copy has {stand_in} under its name",
                    files[i]
                ));
            }
        }
    }
    Ok(out)
}
