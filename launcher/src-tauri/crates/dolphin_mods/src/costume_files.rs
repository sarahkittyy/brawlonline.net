//! A costume of the character select whose file the card does not have.
//!
//! A P+Ex build (Cobalt X) lists each character's costumes in `BrawlEx/CSSSlotConfig/CSSSlot<id>.dat`: pairs of a team
//! colour and a file number from +0x20, up to colour 0x0C. A match loads `Fit<Name><number>.pac`, the number in decimal,
//! and when neither the card nor Brawl's disc has that file its loading waits for good: every player's game freezes
//! before GO (Cobalt X 1.35.2's white Lucario, bug report #1113). Our copy of such a card has another costume of the
//! character under the missing name: the nearest in the list of the same team colour, else the nearest. Only for the
//! characters on the build's roster (`BrawlEx/CSSRoster.dat`), and only when some of their costumes are on the card.
//!
//! The match looks a costume up in the first slot that plays the character, not in the one picked: Cobalt's Bayonetta is
//! slot 0x6B on the roster, whose list names files the card has not, and loads by slot 0x39's, which it has. So that
//! list counts, as far as the picked slot's goes (the character select offers no more).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::js::Error;

use crate::netplay_menu::CardFile;
use crate::save_import::blocking;

const CONFIG_HEADER: usize = 0x20;
const ROSTER_HEADER: usize = 0x10;
const LIST_END: u8 = 0x0c;
/// Added characters: a CSS id from here on is the fighter's own id, unless its config names the kind (+0x0C not 0).
const FIRST_ADDED: u8 = 0x3f;
/// Brawl's own costume files stop at 11 (Wario's): for its fighters, a number up to this may be on the disc.
const LAST_ON_DISC: u8 = 11;

/// Brawl's and P+'s fighters by character kind: folder, file name. Not Game & Watch, who has one file for a range of
/// numbers, nor the forms no roster has.
const FIGHTERS: [(u8, &str, &str); 41] = [
    (0x00, "mario", "Mario"),
    (0x01, "donkey", "Donkey"),
    (0x02, "link", "Link"),
    (0x03, "samus", "Samus"),
    (0x04, "szerosuit", "SZerosuit"),
    (0x05, "yoshi", "Yoshi"),
    (0x06, "kirby", "Kirby"),
    (0x07, "fox", "Fox"),
    (0x08, "pikachu", "Pikachu"),
    (0x09, "luigi", "Luigi"),
    (0x0a, "captain", "Captain"),
    (0x0b, "ness", "Ness"),
    (0x0c, "koopa", "Koopa"),
    (0x0d, "peach", "Peach"),
    (0x0e, "zelda", "Zelda"),
    (0x0f, "sheik", "Sheik"),
    (0x10, "popo", "Popo"),
    (0x13, "marth", "Marth"),
    (0x15, "falco", "Falco"),
    (0x16, "ganon", "Ganon"),
    (0x17, "wario", "Wario"),
    (0x18, "metaknight", "MetaKnight"),
    (0x19, "pit", "Pit"),
    (0x1a, "pikmin", "Pikmin"),
    (0x1b, "lucas", "Lucas"),
    (0x1c, "diddy", "Diddy"),
    (0x1e, "pokelizardon", "PokeLizardon"),
    (0x20, "pokezenigame", "PokeZenigame"),
    (0x22, "pokefushigisou", "PokeFushigisou"),
    (0x23, "dedede", "Dedede"),
    (0x24, "lucario", "Lucario"),
    (0x25, "ike", "Ike"),
    (0x26, "robot", "Robot"),
    (0x27, "purin", "Purin"),
    (0x28, "toonlink", "ToonLink"),
    (0x29, "wolf", "Wolf"),
    (0x2a, "snake", "Snake"),
    (0x2b, "sonic", "Sonic"),
    (0x32, "roy", "Roy"),
    (0x33, "mewtwo", "Mewtwo"),
    (0x35, "knuckles", "Knuckles"),
];

/// A character select slot's costumes: (team colour, file number).
pub fn costume_list(config: &[u8]) -> Vec<(u8, u8)> {
    let pairs = config.get(CONFIG_HEADER..).unwrap_or_default().as_chunks::<2>().0.iter();
    pairs.map(|p| (p[0], p[1])).take_while(|p| p.0 != LIST_END).collect()
}

/// The character kind that CSS slot `id` plays, by its config.
pub fn slot_kind(id: u8, config: &[u8]) -> Option<u8> {
    let named = config.get(0x0c..0x10)?.iter().any(|&b| b != 0);
    if id < FIRST_ADDED || named { config.get(0x10).copied() } else { Some(id) }
}

/// The list's place whose costume stands in for `at`'s: the nearest one that `has` a file, of the same team colour
/// when there is one, the earlier of two as near.
pub fn stand_in(list: &[(u8, u8)], at: usize, has: impl Fn(u8) -> bool) -> Option<usize> {
    let nearest = |same: bool| {
        let fits = |i: &usize| has(list[*i].1) && (!same || list[*i].0 == list[at].0);
        (0..list.len()).filter(fits).min_by_key(|i| (i.abs_diff(at), *i))
    };
    nearest(true).or_else(|| nearest(false))
}

/// The files our copy of a mod's card needs so that every costume its character select offers loads. Nothing on a card
/// that needs none; a card it cannot read gets nothing.
pub async fn costume_file_fix(image: &str, folder: &str, log: Option<Arc<dyn Fn(&str) + Send + Sync>>) -> Vec<CardFile> {
    let (image, folder) = (image.to_owned(), folder.to_owned());
    blocking(move || costume_file_fix_sync(&image, &folder, log.as_deref().map(|l| l as &dyn Fn(&str)))).await
}

pub fn costume_file_fix_sync(image: &str, folder: &str, log: Option<&dyn Fn(&str)>) -> Vec<CardFile> {
    let mut fat: Option<FatImage> = None;
    let result = fix_in(image, folder, &mut fat, log);
    if let Some(mut f) = fat {
        let _ = f.close();
    }
    match result {
        Ok(files) => files,
        Err(err) => {
            if let Some(log) = log {
                log(&format!("Could not check {folder}'s costumes on {image}: {}", err.message));
            }
            Vec::new()
        }
    }
}

/// `fighter/<folder>/Fit<Name>.pac` of a fighter's config: the folder and the file name without `.pac`.
fn config_fighter(config: &[u8]) -> Option<(String, String)> {
    let name = config.get(0x30..0x5e)?.split(|&b| b == 0).next()?;
    let (dir, file) = std::str::from_utf8(name).ok()?.split_once('/')?;
    Some((dir.to_owned(), file.strip_suffix(".pac")?.to_owned()))
}

fn fix_in(image: &str, folder: &str, slot: &mut Option<FatImage>, log: Option<&dyn Fn(&str)>) -> Result<Vec<CardFile>, Error> {
    let fat = slot.insert(FatImage::open(image)?);
    let pf = format!("/{folder}/pf");
    let roster_file = format!("{pf}/BrawlEx/CSSRoster.dat");
    if !fat.exists(&roster_file)? {
        return Ok(Vec::new());
    }
    let roster = fat.read_file(&roster_file)?;
    let mut ids: Vec<u8> = roster.get(ROSTER_HEADER..).unwrap_or_default().to_vec();
    ids.sort_unstable();
    ids.dedup();
    let mut slots: Vec<(u8, u8, Vec<(u8, u8)>)> = Vec::new();
    for id in 0..=0xff_u8 {
        let config_file = format!("{pf}/BrawlEx/CSSSlotConfig/CSSSlot{id:02X}.dat");
        if fat.exists(&config_file)? {
            let config = fat.read_file(&config_file)?;
            slots.extend(slot_kind(id, &config).map(|kind| (id, kind, costume_list(&config))));
        }
    }
    let mut folders: HashMap<String, HashSet<String>> = HashMap::new();
    let mut done: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        let Some((_, kind, offered)) = slots.iter().find(|s| s.0 == id) else { continue };
        let Some((_, _, list)) = slots.iter().find(|s| s.1 == *kind) else { continue };
        let kind = *kind;
        let brawls = FIGHTERS.iter().find(|f| f.0 == kind);
        let (dir, name) = if let Some(f) = brawls {
            (f.1.to_owned(), format!("Fit{}", f.2))
        } else {
            let fighter_file = format!("{pf}/BrawlEx/FighterConfig/Fighter{kind:02X}.dat");
            if kind < FIRST_ADDED || !fat.exists(&fighter_file)? {
                continue;
            }
            let Some(fighter) = config_fighter(&fat.read_file(&fighter_file)?) else { continue };
            fighter
        };
        let root = format!("{pf}/fighter/{dir}");
        if !folders.contains_key(&root) {
            let names = if fat.exists(&root)? { fat.readdir(&root)? } else { Vec::new() };
            folders.insert(root.clone(), names.into_iter().filter(|e| !e.is_directory).map(|e| e.name.to_ascii_lowercase()).collect());
        }
        let have = &folders[&root];
        let file = |n: u8| format!("{name}{n:02}.pac");
        let on_card = |n: u8| have.contains(&file(n).to_ascii_lowercase());
        for (at, &(_, n)) in list.iter().enumerate().take(offered.len()) {
            if on_card(n) || (brawls.is_some() && n <= LAST_ON_DISC) {
                continue;
            }
            let Some(other) = stand_in(list, at, on_card) else { continue };
            let sd_path = format!("{root}/{}", file(n));
            if !done.insert(sd_path.to_ascii_lowercase()) {
                continue;
            }
            let from = file(list[other].1);
            out.push(CardFile { data: fat.read_file(&format!("{root}/{from}"))?, sd_path });
            if let Some(log) = log {
                log(&format!("{folder}'s {dir} lists costume {} and has no {}: the copy has {from} under its name", at + 1, file(n)));
            }
        }
    }
    Ok(out)
}
