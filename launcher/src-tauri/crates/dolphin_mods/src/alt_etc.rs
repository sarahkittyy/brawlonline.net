//! An alt costume whose Etc file the card does not have.
//!
//! P+Ex's "Hidden Alt Costume Sets" (Cobalt X) plays a slot held Z or R on the character select in costume 62
//! (AltZ) or 61 (AltR) when the fighter's folder has `Fit<Name>AltZ.pac` / `AltR.pac`. A fighter that loads an Etc
//! file per costume (`Fit<Name>Etc04.pac` for costume 4) then asks for `Fit<Name>EtcAltZ.pac` / `EtcAltR.pac`, and
//! when that file is not on the card the match's loading waits for it for good: both players' games freeze before
//! GO (Cobalt X 1.35.2's Zero, bug report #887). Our copy of such a card has the fighter's first Etc file under the
//! missing name, so the alt costume plays with the first costume's Etc. Nothing for a fighter with one Etc file for
//! every costume (`Fit<Name>Etc.pac`), or without the alt costume.

use std::collections::HashSet;
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

/// `Fit<Name>EtcNN.pac` (any case): the name as the card spells it, or `None`.
pub fn costume_etc_name(file: &str) -> Option<&str> {
    let lower = file.to_ascii_lowercase();
    if !file.is_ascii() || !lower.starts_with("fit") || !lower.ends_with(".pac") || lower.len() < "fit".len() + "etc00.pac".len() + 1 {
        return None;
    }
    let stem = &file[3..file.len() - 4];
    let (name, tail) = stem.split_at(stem.len() - 5);
    let tail_ok = tail[..3].eq_ignore_ascii_case("etc") && tail[3..].bytes().all(|b| b.is_ascii_digit());
    tail_ok.then_some(name)
}

/// The files our copy of a mod's card needs so that every alt costume it plays loads. Nothing on a card that needs
/// none; a card it cannot read gets nothing.
pub async fn alt_etc_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || alt_etc_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn alt_etc_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s alt costumes on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let pf = format!("/{folder}/pf");
    let fighters = if fat.exists(&pf)? {
        fat.readdir(&pf)?.into_iter().find(|e| e.is_directory && e.name.eq_ignore_ascii_case("fighter"))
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
        let names: Vec<String> = fat.readdir(&format!("{root}/{dir}"))?.into_iter().filter(|e| !e.is_directory).map(|e| e.name).collect();
        let have: HashSet<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
        let mut etcs: Vec<&String> = names.iter().filter(|n| costume_etc_name(n).is_some()).collect();
        etcs.sort_by_key(|n| n.to_ascii_lowercase());
        let Some(first) = etcs.first() else { continue };
        let name = costume_etc_name(first).expect("an Etc file");
        for alt in ["Z", "R"] {
            let lower = name.to_ascii_lowercase();
            let alt_file = format!("fit{lower}alt{}.pac", alt.to_ascii_lowercase());
            let etc_file = format!("fit{lower}etcalt{}.pac", alt.to_ascii_lowercase());
            if !have.contains(&alt_file) || have.contains(&etc_file) {
                continue;
            }
            let missing = format!("Fit{name}EtcAlt{alt}.pac");
            let data = fat.read_file(&format!("{root}/{dir}/{first}"))?;
            out.push(CardFile { sd_path: format!("{root}/{dir}/{missing}"), data });
            if let Some(log) = log {
                log(&format!("{folder}'s {dir} has an Alt{alt} costume and no {missing}: the copy has {first} under its name"));
            }
        }
    }
    Ok(out)
}
