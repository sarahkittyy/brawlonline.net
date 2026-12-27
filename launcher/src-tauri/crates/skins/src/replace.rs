//! Skins in the other Brawl builds (docs/design/skins-library.md §7): a skin takes the place of one
//! of the build's own costume files, `pf/fighter/<folder>/Fit<Name><NN>.pac`, on this machine. That
//! works in every build, whatever lists its costumes (BrawlEx's configs, Brawl's fixed slots), and
//! needs no list changed. Everyone who plays that costume shows the skin here.
//!
//! The file goes on the card's overlay as the build has its own: packed where the build's is packed.
//! Online it needs exactly the skeleton of the costume it replaces, as in Project+ (pack.rs). A
//! build's memory limits aren't measured as Project+'s are (skin_check), so a skin may be as large
//! as the largest costume the build itself has of the fighter.
//!
//! In Project+, where a skin is an extra costume by default (extra_slots.rs), a skin the player puts in a
//! costume's place goes the same way, within Project+'s measured limits.

use crate::align::{fit, Missing, StockCostume};
use crate::card_overlay::CardFile;
use crate::costume_check::unpack;
use crate::extra_slots::PPLUS_ROOT;
use crate::fighters::Fighter;
use crate::pack::{packed_costume, DiscRead};
use crate::stock::{origin, Origin, CODESET};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use serde::Serialize;
use skin_check::Costume;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// The costumes of a fighter that Brawl's disc has at most (`FitMario06.pac`).
const DISC_NUMBERS: std::ops::RangeInclusive<u32> = 0..=6;

/// One of a build's costumes a skin may replace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceSlot {
    /// The file's number.
    pub no: u32,
    /// The skin may show there online.
    pub online: bool,
}

/// A fighter's costume files in a build.
pub struct BuildCostumes {
    fighter: &'static Fighter,
    folder: String,
    /// By number: the card's path (as the card spells it), and the file.
    files: BTreeMap<u32, (String, Vec<u8>)>,
    /// Another tool's files in the place of Project+'s (stock.rs): not what the other players have.
    foreign: BTreeSet<u32>,
    largest: usize,
    /// Project+'s measured memory for the fighter; another build's isn't measured.
    memory: Option<usize>,
}

fn number_of(name: &str, fighter: &Fighter) -> Option<u32> {
    let low = name.to_lowercase();
    let no = low.strip_prefix(&format!("fit{}", fighter.name.to_lowercase()))?.strip_suffix(".pac")?;
    (no.len() == 2 && no.bytes().all(|b| b.is_ascii_digit())).then(|| no.parse().ok()).flatten()
}

fn is_plain(pac: &[u8]) -> bool {
    pac.starts_with(b"ARC\0")
}

fn unpacked_len(pac: &[u8]) -> usize {
    if is_plain(pac) {
        pac.len()
    } else {
        skin_check::unpacked_size(pac).unwrap_or(0)
    }
}

impl BuildCostumes {
    /// `root`: the build's folder on the card ("/Cobalt"). The disc's costumes count where the card
    /// has none of that number: the build then loads the disc's. `only`: the numbers the build uses, when known.
    pub fn read(vol: &Fat32Volume, root: &str, fighter: &'static Fighter, disc: Option<&DiscRead>, only: Option<&BTreeSet<u32>>) -> Result<BuildCostumes, String> {
        let folder = format!("{root}/pf/fighter/{}", fighter.folder);
        let used = |no: &u32| only.is_none_or(|o| o.contains(no));
        let mut files = BTreeMap::new();
        let mut foreign = BTreeSet::new();
        let pplus = root == PPLUS_ROOT && matches!(vol.lookup(CODESET), Ok(Some(_)));
        if let Some(dir) = vol.lookup(&folder).map_err(|e| e.to_string())?.filter(|d| d.is_directory) {
            for e in vol.list_dir(dir.first_cluster).map_err(|e| e.to_string())? {
                let Some(no) = number_of(&e.name, fighter).filter(|no| !e.is_directory && used(no)) else { continue };
                let path = format!("{folder}/{}", e.name);
                let pac = vol.read_file(&path).map_err(|e| e.to_string())?;
                if pplus && origin(&path, &pac) != Origin::Stock {
                    foreign.insert(no);
                }
                files.insert(no, (path, pac));
            }
        }
        if let Some(disc) = disc {
            // (Side by side: from an image, each file is a DolphinTool of its own.)
            let missing: Vec<u32> = DISC_NUMBERS.filter(|no| used(no) && !files.contains_key(no)).collect();
            let name = |no: u32| format!("Fit{}{no:02}.pac", fighter.name);
            let read: Vec<Option<Vec<u8>>> = std::thread::scope(|s| {
                let running: Vec<_> = missing.iter().map(|&no| s.spawn(move || disc(&format!("fighter/{}/{}", fighter.folder, name(no))))).collect();
                running.into_iter().map(|t| t.join().ok().flatten()).collect()
            });
            for (no, pac) in missing.into_iter().zip(read) {
                if let Some(pac) = pac {
                    files.insert(no, (format!("{folder}/{}", name(no)), pac));
                }
            }
        }
        let own = files.values().map(|(_, pac)| unpacked_len(pac)).max().unwrap_or(0);
        let memory = Some(fighter.cosmetic).filter(|_| root == PPLUS_ROOT).and_then(skin_check::max_memory);
        Ok(BuildCostumes { fighter, folder, files, foreign, largest: memory.map_or(own, |m| m.max(own)), memory })
    }

    /// `pac` unpacked, with its checks, when the game's memory holds it.
    fn held(&self, pac: &[u8]) -> Option<(Vec<u8>, Option<Costume>)> {
        let arc = unpack(pac).ok().filter(|a| a.len() <= self.largest)?;
        let skin = skin_check::check_unpacked(&arc).ok();
        let over = self.memory.zip(skin.as_ref()).is_some_and(|(max, c)| c.memory() > max);
        (!over).then_some((arc, skin))
    }

    /// The most any of the build's own costumes takes of the fighter's memory (a skin that takes more may
    /// leave the game without the room it needs, and online go another way than the other machines).
    fn most_memory(&self) -> usize {
        let own = |(_, pac): &(String, Vec<u8>)| skin_check::check_unpacked(&unpack(pac).ok()?).ok().map(|c| c.memory());
        self.memory.unwrap_or_else(|| self.files.values().filter_map(own).max().unwrap_or(0))
    }

    fn stock(&self, no: u32) -> Option<StockCostume> {
        let (_, pac) = self.files.get(&no).filter(|_| !self.foreign.contains(&no))?;
        let arc = unpack(pac).ok()?;
        StockCostume::of(&arc, skin_check::check_unpacked(&arc).ok()?).ok()
    }

    /// `pac` (a library skin) as it plays in a match where the other machines play costume `no` in its place: fitted to
    /// that costume, packed, or `pac` itself where it has the very skeleton. None: it can't be.
    pub fn online_for<'a>(&self, pac: &'a [u8], no: u32) -> Option<Cow<'a, [u8]>> {
        let (arc, skin) = self.held(pac)?;
        let (aligned, online) = self.fitted(&arc, skin.as_ref(), no, self.most_memory());
        let file = aligned.map_or(Cow::Borrowed(pac), |a| Cow::Owned(packed_costume(&a)));
        (online && file.len() <= skin_check::MAX_STORED).then_some(file)
    }

    /// `skin` (an unpacked costume and its checks) in the place of costume `no`: what the file holds,
    /// and whether it may show online.
    fn fitted(&self, arc: &[u8], skin: Option<&Costume>, no: u32, most: usize) -> (Option<Vec<u8>>, bool) {
        let (Some(skin), Some(stock)) = (skin, self.stock(no)) else { return (None, false) };
        if skin_check::same_skeletons(skin, &stock).is_ok() {
            return (None, skin.memory() <= most);
        }
        // (Fitted to this build's costume, as pack.rs does to Project+'s; a model only this build's has,
        // Mario's water pump in Brawl, is needed by its fighter.)
        let aligned = fit(arc, skin, &stock, Missing::Add).map(|a| a.arc).filter(|a| a.len() <= self.largest);
        let safe = aligned.as_ref().and_then(|a| skin_check::check_unpacked(a).ok()).is_some_and(|c| c.memory() <= most);
        (aligned, safe)
    }

    /// `pac` (a library skin) in the place of costume `no`: the file as this build has its own, and
    /// whether it may show online. None: the build has no such costume, or the skin is too large.
    pub fn file_for(&self, pac: &[u8], no: u32) -> Option<(CardFile, bool)> {
        let (path, own) = self.files.get(&no)?;
        let (arc, skin) = self.held(pac)?;
        let (aligned, online) = self.fitted(&arc, skin.as_ref(), no, self.most_memory());
        let data = match (is_plain(own), aligned) {
            (true, aligned) => aligned.unwrap_or(arc),
            (false, Some(aligned)) => packed_costume(&aligned),
            (false, None) => packed_costume(pac),
        };
        (is_plain(own) || data.len() <= skin_check::MAX_STORED).then(|| (CardFile { path: path.clone(), data }, online))
    }

    /// The costumes `pac` may replace.
    pub fn slots(&self, pac: &[u8]) -> Vec<ReplaceSlot> {
        let Some((arc, skin)) = self.held(pac) else { return vec![] };
        let most = self.most_memory();
        self.files.keys().map(|&no| ReplaceSlot { no, online: self.fitted(&arc, skin.as_ref(), no, most).1 }).collect()
    }

    pub fn describe(&self) -> String {
        format!("{} ({} costumes in {}, the largest {} bytes)", self.fighter.name, self.files.len(), self.folder, self.largest)
    }
}

/// The costume a skin replaces when the player picks none: the one its file is named after when it
/// may show online there, else the first that may, else the first; one no other skin has (`taken`)
/// before one that is taken.
pub fn default_slot(slots: &[ReplaceSlot], named: Option<u32>, taken: &[u32]) -> Option<u32> {
    slots.iter().max_by_key(|s| (!taken.contains(&s.no), s.online, named == Some(s.no), std::cmp::Reverse(s.no))).map(|s| s.no)
}

/// The number in a costume file's name ("pack/FitFox02.pac": 2).
pub fn named_number(origin: Option<&str>, fighter: &Fighter) -> Option<u32> {
    number_of(origin?.rsplit(['/', '\\']).next()?, fighter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use crate::online::testing::temp_dir;
    use crate::stock::tests::{skin_file, stock_file};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};

    #[test]
    fn a_skin_takes_a_costume_of_another_build_in_its_form() {
        let dir = temp_dir("replace");
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        // Mario's 00 packed, 03 (another skeleton) plain, and files that are no costume.
        let plain = unpack(&stock_file(1)).unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/fitmario00.pac", &stock_file(0)).unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/FitMario03.pac", &plain).unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/FitMarioMotionEtc.pac", b"x").unwrap();
        vol.write_file("/Cobalt/pf/fighter/mario/FitMario$FF33.pac", b"x").unwrap();
        let disc: DiscRead = std::sync::Arc::new(|p: &str| (p == "fighter/mario/FitMario02.pac").then(|| unpack(&stock_file(0)).unwrap()));
        let c = BuildCostumes::read(&vol, "/Cobalt", &FIGHTERS[0], Some(&disc), None).unwrap();
        let slot = |no, online| ReplaceSlot { no, online };
        assert_eq!(c.slots(&skin_file(0, 9)), [slot(0, true), slot(2, true), slot(3, false)]);
        assert_eq!(c.slots(&skin_file(1, 9)), [slot(0, false), slot(2, false), slot(3, true)]);

        let (file, online) = c.file_for(&skin_file(0, 9), 0).unwrap();
        assert!(online && file.path == "/Cobalt/pf/fighter/mario/fitmario00.pac" && file.data[0] == 0x11);
        let (file, _) = c.file_for(&skin_file(1, 9), 3).unwrap();
        assert_eq!(file.data, unpack(&skin_file(1, 9)).unwrap());
        assert!(c.file_for(&skin_file(0, 9), 1).is_none());
        // Larger than any the build has.
        let mut big = unpack(&skin_file(0, 9)).unwrap();
        big.resize(c.largest + 1, 0);
        assert!(c.slots(&packed_costume(&big)).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_first_pick_is_the_files_own_number() {
        let s = |no, online| ReplaceSlot { no, online };
        let slots = [s(0, false), s(1, true), s(2, true), s(3, false)];
        assert_eq!(default_slot(&slots, Some(2), &[]), Some(2));
        assert_eq!(default_slot(&slots, Some(3), &[]), Some(1));
        assert_eq!(default_slot(&slots, None, &[1]), Some(2));
        assert_eq!(default_slot(&slots, Some(2), &[1, 2]), Some(0));
        assert_eq!(default_slot(&[], None, &[]), None);
        assert_eq!(named_number(Some("a/b/FitMario05.pac"), &FIGHTERS[0]), Some(5));
        assert_eq!(named_number(Some("FitMarioGold.pac"), &FIGHTERS[0]), None);
    }
}
