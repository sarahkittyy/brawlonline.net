//! Break the Targets on a card that has no stage list per fighter for it.
//!
//! P+'s stage files (`StageFiles.asm`) read a stage's list from `stageslot/<kind>.asl`, but for Break the Targets
//! (kind 0x38) from `stageslot/tBreak/<Fighter>.asl`, one per fighter, and never look at whether the read worked.
//! vBrawl runs that code and its card has only `stageslot/38.asl`, so the last stage's param stays where the list
//! should be and is read as one: a loop runs 2^32 times (a few seconds on Dolphin, a crash on EmissaryRecomp, bug
//! report #672), and then the last stage is loaded again, without targets (bug reports #937 and #938, Classic's bonus stage).
//! Our copy of a card whose codes read those lists has `38.asl` under each missing name (Cobalt X has them for P+'s
//! fighters and not for its own newcomers; REX's codes do not read them). It leads to the mod's own Break the Targets param,
//! which takes the stage of the level played (Lv1 to Lv5).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

/// Brawl's fighters as its fighter table names them (P+'s card names its lists so). A card need not have a file of
/// each: the rest are on the disc.
const BRAWL_FIGHTERS: [&str; 46] = [
    "Captain", "Dedede", "Diddy", "Donkey", "Falco", "Fox", "GKoopa", "GameWatch", "Ganon", "Ike", "Kirby", "Koopa", "Link",
    "Lucario", "Lucas", "Luigi", "Mario", "Marth", "MetaKnight", "Ness", "Peach", "Pikachu", "Pikmin", "Pit", "PokeFushigisou",
    "PokeLizardon", "PokeTrainer", "PokeZenigame", "Popo", "Purin", "Robot", "SZerosuit", "Samus", "Sheik", "Snake", "Sonic",
    "ToonLink", "Wario", "WarioMan", "Wolf", "Yoshi", "ZakoBall", "ZakoBoy", "ZakoChild", "ZakoGirl", "Zelda",
];

/// In a GCT: `lis r7, 0x80B2; ori r7, r7, 0xEC03`, the "tBreak" of the lists' path, which only StageFiles.asm reads.
const READS_LISTS: [u8; 8] = [0x3c, 0xe0, 0x80, 0xb2, 0x60, 0xe7, 0xec, 0x03];

const LIST_DIR: &str = "stage/stageslot/tBreak";

/// Whether `sd_path` is one of [`target_stage_fix`]'s files on `folder`'s card.
pub fn is_target_stage_file(sd_path: &str, folder: &str) -> bool {
    sd_path.strip_prefix(&format!("/{folder}/pf/{LIST_DIR}/")).is_some_and(|name| !name.is_empty())
}

/// The Break the Targets lists our copy of a mod's card needs. Nothing for a card whose codes do not read them,
/// without a list for the stage (`38.asl`), or with a list for every fighter; a card it cannot read gets nothing.
pub async fn target_stage_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || target_stage_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn target_stage_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s Break the Targets on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

/// An ASL with at least one entry: `ASLS`, then the count.
fn is_stage_list(asl: &[u8]) -> bool {
    asl.len() > 8 && asl.starts_with(b"ASLS") && asl[4..6] != [0, 0]
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let pf = format!("/{folder}/pf");
    let list = format!("{pf}/stage/stageslot/38.asl");
    if !fat.exists(&list)? {
        return Ok(Vec::new());
    }
    let data = fat.read_file(&list)?;
    if !is_stage_list(&data) {
        return Ok(Vec::new());
    }
    let mut reads_lists = false;
    for e in fat.readdir(&format!("/{folder}"))? {
        if !e.is_directory && e.name.to_ascii_lowercase().ends_with(".gct") {
            reads_lists |= fat.read_file(&format!("/{folder}/{}", e.name))?.windows(8).any(|w| w == READS_LISTS);
        }
    }
    if !reads_lists {
        return Ok(Vec::new());
    }
    // By lower case: the card's file names are found in any case.
    let mut fighters: BTreeMap<String, String> = BRAWL_FIGHTERS.iter().map(|n| (n.to_ascii_lowercase(), (*n).to_owned())).collect();
    // And the mod's own: fighter/<name>/Fit<Name>.pac.
    let root = format!("{pf}/fighter");
    if fat.exists(&root)? {
        for dir in fat.readdir(&root)?.into_iter().filter(|e| e.is_directory) {
            let moveset = format!("fit{}.pac", dir.name.to_ascii_lowercase());
            if let Some(file) = fat.readdir(&format!("{root}/{}", dir.name))?.into_iter().find(|e| !e.is_directory && e.name.to_ascii_lowercase() == moveset) {
                let name = &file.name[3..file.name.len() - 4];
                fighters.entry(name.to_ascii_lowercase()).or_insert_with(|| name.to_owned());
            }
        }
    }
    let lists = format!("{pf}/{LIST_DIR}");
    let have: HashSet<String> =
        if fat.exists(&lists)? { fat.readdir(&lists)?.into_iter().map(|e| e.name.to_ascii_lowercase()).collect() } else { HashSet::new() };
    let out: Vec<CardFile> = fighters
        .into_iter()
        .filter(|(lower, _)| !have.contains(&format!("{lower}.asl")))
        .map(|(_, name)| CardFile { sd_path: format!("{lists}/{name}.asl"), data: data.clone() })
        .collect();
    if let (Some(log), false) = (log, out.is_empty()) {
        log(&format!("{folder}'s card has no Break the Targets list for {} fighters: the copy has 38.asl under their names", out.len()));
    }
    Ok(out)
}
