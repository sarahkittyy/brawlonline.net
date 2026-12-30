//! The stages of a Brawl build's card with their layouts (docs/design/stages.md §1), and what a skin is compared with.

use crate::fit::{Outline, Place, Read, MAX_STAGE, STADIUMS_TRAINER, TRAINER};
use crate::pac::{MISC, MODEL};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_music::card::{keys_of, parse_asl, read_folder, text_at};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Where Project+ has its files on its card.
pub const PPLUS_ROOT: &str = "/Project+/pf";

/// One layout of a stage: what one combination of buttons picks on the stage select.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Layout {
    /// The name its files have: "BATTLEFIELD_L_BF_MELEE".
    pub id: String,
    /// The stage id (`srStageKind`), as the page's stage tables have it.
    pub stage: u32,
    /// The buttons held for it ("L", "R", "Z"; "" for none); not one for a secret layout.
    pub keys: Vec<String>,
    /// As the page calls it: "BF Melee"; the stage's own is empty.
    pub name: String,
    /// Its files in `stage/melee`: one, or one for each time of day and the like.
    #[serde(skip)]
    pub files: Vec<String>,
    /// Their bytes on the card.
    #[serde(skip)]
    pub size: u64,
    /// The code it runs (`st_final.rel`).
    #[serde(skip)]
    pub module: String,
    /// Which code that is ([`code_key`]).
    #[serde(skip)]
    pub code: String,
    /// Whether it is known to play the same with any looks ([`PROVEN`]). Without it no skin goes on the layout.
    #[serde(skip)]
    pub proven: bool,
    /// Its `.param`, and the path on the card of the one that the stage picks without buttons (the preview plays it
    /// from there).
    #[serde(skip)]
    pub param: Vec<u8>,
    #[serde(skip)]
    pub base_param: String,
    #[serde(skip)]
    pub place: Place,
}

/// What some layouts' code does with their file, found by playing on them.
struct Code {
    /// How its name starts.
    module: &'static str,
    waits_for: Option<i16>,
    cast: Option<(i16, i16)>,
    passing: &'static [i16],
    /// Of a layout with a file for each time of day, it takes a scene by the hour.
    by_hour: bool,
    /// The models whose ground it turns off for good ([`Place::unused`]).
    unused: &'static [&'static str],
    /// What its screen's text hangs on ([`Place::screen`]).
    screen: Option<i16>,
    /// The signs of Pokémon Stadium 2's changes, which are never seen now ([`Place::hides`]).
    hides: Option<(i16, i16)>,
    /// The model file it has the Pokémon Trainer in ([`Place::trainer`]).
    trainer: i16,
    /// What the file has to have: the game hangs without it.
    needs: &'static [(i16, i16)],
}

/// Smashville's plane, balloon, UFO, taxi and the taxi's lights.
const PASSING: [i16; 5] = [6, 11, 12, 15, 16];

/// The ground of the changes Pokémon Stadium 2 went through, which Project+'s own code for it doesn't have it do.
const CHANGES: [&str; 5] = ["StgStadium00Denki", "StgStadium00Koori", "StgStadium00Tuchi", "StgStadium00Hikou", "gr2_StgStadium00"];

const CODES: [Code; 9] = [
    // The wind is Whispy's.
    Code { module: "st_dreamland64", waits_for: Some(2), cast: None, passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[(MISC, 20)] },
    Code { module: "st_dxgreens", waits_for: Some(2), cast: None, passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
    Code { module: "st_ridley_stage", waits_for: Some(2), cast: None, passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
    Code { module: "st_bobomb", waits_for: Some(2), cast: None, passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
    // Its platforms, and what the water mirrors.
    Code { module: "st_dxfountain", waits_for: None, cast: None, passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[(MODEL, 81), (MODEL, 180)] },
    // Its villagers, and what goes by.
    Code { module: "st_smashville", waits_for: None, cast: Some((31, 67)), passing: &PASSING, by_hour: true, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
    Code { module: "st_village", waits_for: None, cast: Some((31, 67)), passing: &PASSING, by_hour: true, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
    Code { module: "st_stadium_static", waits_for: None, cast: None, passing: &[], by_hour: false, unused: &CHANGES, screen: Some(3), hides: Some((20, 24)), trainer: STADIUMS_TRAINER, needs: &[] },
    // Who runs by, and the way they take.
    Code { module: "st_greenhill", waits_for: None, cast: Some((10, 13)), passing: &[], by_hour: false, unused: &[], screen: None, hides: None, trainer: TRAINER, needs: &[] },
];

fn code(module: &str) -> Option<&'static Code> {
    CODES.iter().find(|c| module.to_lowercase().starts_with(c.module))
}

/// The two that most stages run with, which have nothing of their own in them.
const BLIND: [&str; 2] = ["st_final", "st_battle"];

/// The heap a stage's models are shown from (`StageInstance`). A stage that needs more never gets into the match.
const SHOWN: usize = 524_544;
/// What a stage's code takes of it, by how its name starts: measured on every layout of Project+ 3.2.1.
const OWN: usize = 150_000;
const OWN_OTHER: [(&str, usize); 10] = [
    ("st_bowsercastle.", 35_000),
    ("st_warioware", 345_000),
    ("st_pictochat", 251_000),
    ("st_pictchat", 251_000),
    ("st_crayon.", 251_000),
    ("st_planetzebes64", 196_000),
    ("st_starfox", 184_000),
    ("st_donkey", 179_000),
    ("st_dxcorneria", 176_000),
    ("st_mushroomkingdom64", 169_000),
];

/// The stage code that played the same with nothing to see and with other animations as with the stock stage
/// (`examples/module_proofs.rs`, `harness/tools/stage_modules.py`): a line for each, with what it takes of [`SHOWN`]
/// ("-": as its name says, [`OWN`]).
const PROVEN: &str = include_str!("proven.txt");

/// What names a stage's code: its bytes, or the disc's file when the card has none (`on_card`).
pub fn code_key(module: &str, on_card: Option<&[u8]>) -> String {
    match on_card {
        Some(b) => Sha256::digest(b).iter().take(8).map(|b| format!("{b:02x}")).collect(),
        None => format!("disc:{}", module.to_lowercase()),
    }
}

/// What the proven code `key` takes of [`SHOWN`], where that was measured.
fn proven(key: &str) -> Option<Option<usize>> {
    PROVEN.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        (words.next() == Some(key)).then(|| words.next().and_then(|own| own.parse().ok()))
    })
}

fn shown(module: &str) -> usize {
    SHOWN - OWN_OTHER.iter().find(|(m, _)| module.to_lowercase().starts_with(m)).map_or(OWN, |(_, own)| *own)
}

fn place(module: &str, param: &[u8]) -> Place {
    let own = code(module);
    let blind = BLIND.iter().any(|m| module.to_lowercase().starts_with(m));
    Place {
        room: room(param),
        shown: shown(module),
        waits_for: own.and_then(|c| c.waits_for),
        cast: own.and_then(|c| c.cast),
        passing: own.map_or(&[], |c| c.passing),
        blind,
        by_hour: false,
        // (Those that go by the hour ran with one scene, but for the ones `read` finds.)
        by_number: !blind && !own.is_some_and(|c| c.by_hour),
        unused: own.map_or(&[], |c| c.unused),
        screen: own.and_then(|c| c.screen),
        hides: own.and_then(|c| c.hides),
        trainer: own.map_or(TRAINER, |c| c.trainer),
    }
}

/// Whether the code `module` can take `file` in the place of its own.
pub fn runs(module: &str, file: &Read) -> bool {
    code(module).is_none_or(|c| c.needs.iter().all(|k| file.holds(*k)))
}

/// Stages that no match is played on: the controls' test, the results, the stage builder, Home-Run Contest, and the like.
fn is_played(stage: u32) -> bool {
    !matches!(stage, 0x26 | 0x28 | 0x34..=0x3F)
}

fn param_text(b: &[u8], at: usize) -> Option<String> {
    let u32_at = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    text_at(b, u32_at(4)?.checked_add(u32_at(at)?)?).filter(|n| !n.is_empty())
}

/// The room a `.param` leaves for the stage's file: +0x24 is what the stage's code wants of the heap for itself (0: it
/// takes 8 KB).
fn room(param: &[u8]) -> usize {
    let own = param.get(0x24..0x28).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    (MAX_STAGE + 0x2000).saturating_sub(own.max(0x2000))
}

/// "Battlefield_L_BF_Melee" without the stage's own name and the button.
fn short_name(id: &str, base: &str) -> String {
    let rest = match id.get(..base.len()) {
        Some(start) if start.eq_ignore_ascii_case(base) => &id[base.len()..],
        _ => id,
    };
    let mut parts: Vec<&str> = rest.split('_').filter(|p| !p.is_empty()).collect();
    if parts.len() > 1 && ["L", "R", "Z", "ML", "MR"].contains(&parts[0].to_uppercase().as_str()) {
        parts.remove(0);
    }
    // ("Smashville_00_Morning")
    if parts.len() > 1 && parts[0].bytes().all(|c| c.is_ascii_digit()) {
        parts.remove(0);
    }
    parts.join(" ")
}

/// The layouts of the build whose files are in `root` ("/Project+/pf"), in the order of the stage ids. Those whose
/// file is the disc's aren't among them.
pub fn read(vol: &Fat32Volume, root: &str) -> Result<Vec<Layout>, String> {
    let params = read_folder(vol, &format!("{root}/stage/stageinfo"), ".param")?;
    let mut files: BTreeMap<String, (String, u64)> = BTreeMap::new();
    if let Some(d) = vol.lookup(&format!("{root}/stage/melee")).map_err(|e| e.to_string())? {
        for e in vol.list_dir(d.first_cluster).map_err(|e| e.to_string())?.into_iter().filter(|e| !e.is_directory) {
            let low = e.name.to_lowercase();
            if let Some(name) = low.strip_prefix("stg").and_then(|n| n.strip_suffix(".pac")) {
                files.insert(name.to_owned(), (e.name, u64::from(e.size)));
            }
        }
    }
    // (`NAME_00_MORNING`: the module takes one of them by itself.)
    let files_of = |id: &str| -> Vec<(String, u64)> {
        let low = id.to_lowercase();
        if let Some(one) = files.get(&low) {
            return vec![one.clone()];
        }
        let numbered = |n: &str| n.strip_prefix(&low).and_then(|r| r.strip_prefix('_')).is_some_and(|r| r.len() >= 2 && r.as_bytes()[..2].iter().all(u8::is_ascii_digit));
        files.iter().filter(|(n, _)| numbered(n)).map(|(_, f)| f.clone()).collect()
    };
    let mut codes: BTreeMap<String, String> = BTreeMap::new();
    let mut code_of = |module: &str| -> Result<String, String> {
        let low = module.to_lowercase();
        if let Some(key) = codes.get(&low) {
            return Ok(key.clone());
        }
        let path = format!("{root}/module/{module}");
        let on_card = match vol.lookup(&path).map_err(|e| e.to_string())? {
            Some(_) => Some(vol.read_file(&path).map_err(|e| e.to_string())?),
            None => None,
        };
        let key = code_key(module, on_card.as_deref());
        codes.insert(low, key.clone());
        Ok(key)
    };
    let mut out: Vec<Layout> = Vec::new();
    for (stem, (_, asl)) in read_folder(vol, &format!("{root}/stage/stageslot"), ".asl")? {
        let (Ok(stage), Some(entries)) = (u32::from_str_radix(&stem, 16), parse_asl(&asl)) else { continue };
        if !is_played(stage) {
            continue;
        }
        let first = out.len();
        let Some(base) = entries.iter().find(|(f, _)| *f == 0).map(|(_, p)| p.clone()) else { continue };
        // (From 0xC000 on they are the events'. The secret ones, from 0x4000, have no button of their own.)
        for (flags, param) in entries.iter().filter(|(f, _)| *f < 0xC000) {
            let keys = keys_of(*flags);
            let Some((_, bytes)) = params.get(&param.to_lowercase()) else { continue };
            let (Some(id), Some(module)) = (param_text(bytes, 0x1C), param_text(bytes, 0x20)) else { continue };
            if let Some(same) = out[first..].iter_mut().find(|l| l.id.eq_ignore_ascii_case(&id)) {
                same.keys.extend(keys);
                same.place.room = same.place.room.min(room(bytes));
                continue;
            }
            let of = files_of(&id);
            if of.is_empty() {
                continue;
            }
            let (of, sizes): (Vec<String>, Vec<u64>) = of.into_iter().unzip();
            let name = if *flags == 0 { String::new() } else { short_name(&id, &base.replace('_', "")) };
            let code = code_of(&module)?;
            let known = proven(&code);
            let mut place = place(&module, bytes);
            if let Some(Some(own)) = known {
                place.shown = SHOWN.saturating_sub(own);
            }
            // (Project+'s own are played before a version of the launcher is made for them.)
            let proven = known.is_some() || root == PPLUS_ROOT;
            out.push(Layout { code, proven, id, stage, keys: keys.into_iter().collect(), name, files: of, size: sizes.iter().sum(), place, module, param: bytes.clone(), base_param: format!("{root}/stage/stageinfo/{base}.param") });
        }
    }
    // (Smashville with a file for each time of day: played at 2:00 and 13:00 with one scene, it never got into the match. Its
    // other layouts, of one file, do at any hour.)
    let timed: std::collections::BTreeSet<String> = out.iter().filter(|l| l.files.len() > 1).flat_map(|l| l.files.clone()).collect();
    for l in &mut out {
        l.place.by_hour = code(&l.module).is_some_and(|c| c.by_hour) && l.files.iter().any(|f| timed.contains(f));
    }
    Ok(out)
}

/// Short, and another one when any of the layouts or their files changed.
pub fn version(layouts: &[Layout]) -> String {
    let mut sha = Sha256::new();
    for l in layouts {
        sha.update(format!("{} {:?} {} {}\n", l.id, l.files, l.size, l.param.len()));
        sha.update(&l.param);
        // (Project+'s code is as its version has it.)
        if !l.base_param.starts_with(PPLUS_ROOT) {
            sha.update(format!("{} {} {}\n", l.code, l.proven, l.place.shown));
        }
    }
    sha.finalize().iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// The layouts with what each of their files is compared by.
pub struct Stock {
    pub root: String,
    /// Another one when the build's stages are ([`version`]).
    pub version: String,
    pub layouts: Vec<Layout>,
    /// By the file's name.
    outlines: BTreeMap<String, Outline>,
}

impl Stock {
    pub fn read(card: &std::path::Path, root: &str) -> Result<Stock, String> {
        let mut layouts = read(&open(card)?, root)?;
        let names: Vec<String> = layouts.iter().flat_map(|l| l.files.clone()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let next = std::sync::atomic::AtomicUsize::new(0);
        let threads = std::thread::available_parallelism().map_or(2, usize::from).div_ceil(2).clamp(1, 6);
        let one = || -> Result<Vec<(String, Outline)>, String> {
            let vol = open(card)?;
            let mut out = Vec::new();
            while let Some(name) = names.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                let bytes = vol.read_file(&format!("{root}/stage/melee/{name}")).map_err(|e| e.to_string())?;
                // (A stage that can't be read has no skins.)
                if let Some(read) = Read::new(&bytes) {
                    out.push((name.clone(), read.outline.small()));
                }
            }
            Ok(out)
        };
        let read = std::thread::scope(|s| {
            let all: Vec<_> = (0..threads).map(|_| s.spawn(one)).collect();
            all.into_iter().map(|t| t.join().map_err(|_| "a stage could not be read".to_owned())?).collect::<Result<Vec<_>, String>>()
        })?;
        let outlines: BTreeMap<String, Outline> = read.into_iter().flatten().collect();
        // What unproven code takes of the heap isn't known: no more goes there than the build itself has with it.
        let built = |l: &Layout| l.files.iter().filter_map(|f| outlines.get(f)).map(Outline::built).max().unwrap_or(0);
        let mut most: BTreeMap<String, usize> = BTreeMap::new();
        for l in layouts.iter().filter(|l| !l.proven) {
            let of = most.entry(l.code.clone()).or_default();
            *of = built(l).max(*of);
        }
        for l in layouts.iter_mut().filter(|l| !l.proven) {
            l.place.shown = l.place.shown.min(most[&l.code]);
        }
        Ok(Stock { root: root.to_owned(), version: version(&layouts), layouts, outlines })
    }

    pub fn layout(&self, id: &str) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.id == id)
    }

    pub fn outline(&self, file: &str) -> Option<&Outline> {
        self.outlines.get(file)
    }
}

/// Where the build in `/<folder>` has its files on `card` ("/Project+/pf").
pub fn root_of(card: &std::path::Path, folder: &str) -> Result<String, String> {
    let vol = open(card)?;
    // (Combo Mode has Brawl's own folder layout under its own.)
    let roots = [format!("/{folder}/pf"), format!("/{folder}/rsbe/pf")];
    let has = |r: &&String| vol.lookup(&format!("{r}/stage/stageslot")).ok().flatten().is_some_and(|e| e.is_directory);
    roots.iter().find(has).cloned().ok_or_else(|| "This game's stages can't be changed.".into())
}

pub fn open(card: &std::path::Path) -> Result<Fat32Volume, String> {
    Fat32Volume::open(card).map_err(|e| format!("Could not read the SD card: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::{entry, simple, stage};

    #[test]
    fn some_code_hangs_without_what_it_looks_for() {
        let with = |more: &[i16]| Read::new(&stage(simple(60.0, 20.0, 2, "Mine").into_iter().chain(more.iter().map(|i| entry(MODEL, *i, b"bres".to_vec()))).collect())).unwrap();
        assert!(runs("st_final.rel", &with(&[])) && !runs("st_dxfountain_ht.rel", &with(&[81])));
        assert!(runs("st_dxfountain_ht.rel", &with(&[81, 180])) && runs("ST_DREAMLAND64_ht.rel", &with(&[])));
    }

    #[test]
    fn a_layouts_code_leaves_less_room() {
        let param = |own: u32| [vec![0; 0x24], own.to_be_bytes().to_vec()].concat();
        assert_eq!((room(&param(0)), room(&param(0x20_2000)), room(&[])), (MAX_STAGE, MAX_STAGE - 0x20_0000, MAX_STAGE));
    }
}
