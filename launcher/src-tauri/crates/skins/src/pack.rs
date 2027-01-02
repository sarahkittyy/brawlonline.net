//! What a player's costume is checked for (docs/design/skins-library.md §10), and how it is kept.
//!
//! A costume is [`Verdict::Safe`], so it may show online on its player's machine, when it passes
//! `skin_check`:
//! - within what the game's memory holds (`skin_check::MAX_STORED` stored, its fighter's
//!   `skin_check::max_memory` unpacked and with its model built; measured, docs/design/skins-library.md
//!   §11);
//! - LZ77, ARC, BRRES and MDL0 in bounds;
//! - exactly the skeleton of the stock costume it stands in for: bone names, parents and bind pose
//!   drive where hitboxes are, so a different skeleton plays differently on this machine alone.
//!
//! A costume the game loads but that fails the skeleton checks is [`Verdict::OfflineOnly`]. Damaged
//! ones, and ones larger than the game's memory holds, are [`Verdict::Refused`]. A costume shipped
//! unpacked (a plain ARC) is packed with LZ77 first, as the game's own are: most then fit.

use crate::align::{fit, Missing, StockCostume};
use crate::costume_check::read_costume;
use crate::costume_slots::costume_file_path;
use crate::extra_slots::{read_fighter, PPLUS_ROOT};
use crate::fighters::Fighter;
use crate::import::Found;
use crate::stock::{NoStock, Stock};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_mod_pack::verify::{is_dolphin_texture, Finding, Kind, Report, Verdict};
use std::borrow::Cow;

/// What an archive's entries are read for: costumes, Brawl's and Melee's, and their pictures.
pub fn wanted(path: &str, size: u64) -> bool {
    let low = path.to_lowercase();
    (low.ends_with(".dat") && size <= crate::melee::MAX_FILE) || low.ends_with(".pac") || low.ends_with(".pcs") || (low.ends_with(".png") && !is_dolphin_texture(path))
}

fn is_plain_arc(pac: &[u8]) -> bool {
    pac.starts_with(b"ARC\0")
}

/// The costume as the library keeps it: LZ77-packed (type 0x11, as Project+'s own).
pub fn packed_costume(pac: &[u8]) -> Vec<u8> {
    if is_plain_arc(pac) {
        ppo_brawl_assets::formats::lz77::compress_lz77(pac, true)
    } else {
        pac.to_vec()
    }
}

/// The CSS slot a costume stands in for: the slot that loads its file number when its name has one
/// (`FitMario05.pac`), else the first.
pub fn base_slot_for(vol: Option<&Fat32Volume>, fighter: &Fighter, variant: &str) -> u32 {
    let Ok(no) = variant.trim().parse::<u32>() else {
        return 0;
    };
    vol.and_then(|v| read_fighter(v, PPLUS_ROOT, u32::from(fighter.kind)).ok())
        .and_then(|f| f.list.iter().position(|p| u32::from(p.1) == no))
        .map_or(0, |s| s as u32)
}

/// What a model skin_check can't read is taken to need: about the most of a stock costume's.
const UNREAD_MODEL: usize = 256 * 1024;

/// Within what the game's memory holds for a costume of `cosmetic` whose model can't be read (skin_check's
/// limits).
pub fn fits_memory(stored: usize, unpacked: usize, cosmetic: u8) -> bool {
    stored <= skin_check::MAX_STORED && skin_check::max_memory(cosmetic).is_some_and(|max| unpacked + UNREAD_MODEL <= max)
}

/// Checks `pac` (as packed by [`packed_costume`]) of `fighter` standing in for `base_slot`.
/// `stock`: the build's costumes (None: no card here, so not provably safe).
pub fn verify_costume(pac: &[u8], path: &str, fighter: &Fighter, base_slot: u32, stock: Option<&dyn Stock>) -> Report {
    let mut r = Report::new(Kind::Costume, path);
    r.fact("stored", pac.len());
    r.fact("fighter", fighter.cosmetic);
    r.fact("baseSlot", base_slot);
    let cosmetic = fighter.cosmetic;
    // Sizes first: what the game's memory holds (skin_check's limits, the same online and offline).
    let costume = match skin_check::check_costume_for(pac, cosmetic) {
        Ok(c) => c,
        Err(e @ (skin_check::Refusal::TooLarge(_) | skin_check::Refusal::UnpackedTooLarge(_) | skin_check::Refusal::ModelTooLarge(_))) => {
            if let Ok(c) = read_costume(pac) {
                r.fact("unpacked", c.unpacked.len());
            }
            r.find(Finding::new("tooLarge", e.to_string(), Verdict::Refused));
            return r;
        }
        Err(e) => {
            // What the online checks refuse but the game reads (a model's lists past its declared
            // size, as some tools write them) is the player's to play offline.
            let offline = read_costume(pac).is_ok_and(|c| fits_memory(pac.len(), c.unpacked.len(), cosmetic));
            r.find(Finding::new("structure", e.to_string(), if offline { Verdict::OfflineOnly } else { Verdict::Refused }));
            return r;
        }
    };
    r.fact("unpacked", costume.unpacked);
    r.fact("memory", costume.memory());
    r.fact("models", costume.models.len());
    r.fact("bones", costume.models.first().map_or(0, |m| m.bones));
    let Some(stock) = stock else {
        r.find(Finding::new("noCard", "no Project+ card to check the skeleton against", Verdict::OfflineOnly));
        return r;
    };
    match stock.base(cosmetic, u8::try_from(base_slot).unwrap_or(0)) {
        Ok(base) => {
            if let Err(e) = skin_check::same_skeletons(&costume, &base) {
                r.find(Finding::new("skeleton", e, Verdict::OfflineOnly));
            }
        }
        Err(e) => r.find(Finding::new("noCard", e, Verdict::OfflineOnly)),
    }
    r
}

/// The costume as it is kept, and its report: [`packed_costume`], checked, and when only
/// float noise and recomputed flags keep its skeleton from the stock one's, aligned with it
/// ([`crate::align`]) and checked again (finding "aligned", facts "alignedBones", "moved", "turned").
pub fn prepare_costume(raw: &[u8], path: &str, fighter: &Fighter, base_slot: u32, stock: Option<&dyn Stock>) -> (Vec<u8>, Report) {
    let costume = packed_costume(raw);
    let report = verify_costume(&costume, path, fighter, base_slot, stock);
    let skeleton_only = report.findings.iter().all(|f| f.code == "skeleton") && !report.findings.is_empty();
    let (Some(stock), true) = (stock, skeleton_only) else {
        return (costume, report);
    };
    let aligned = (|| {
        let base = stock.base(fighter.cosmetic, u8::try_from(base_slot).ok()?).ok()?;
        let skin = skin_check::check_costume(&costume).ok()?;
        let arc = crate::costume_check::unpack(&costume).ok()?;
        fit(&arc, &skin, &base, Missing::Refuse)
    })();
    let Some(a) = aligned else {
        return (costume, report);
    };
    let packed = ppo_brawl_assets::formats::lz77::compress_lz77(&a.arc, true);
    let mut again = verify_costume(&packed, path, fighter, base_slot, Some(stock));
    if again.verdict != Verdict::Safe {
        return (costume, report);
    }
    again.find(Finding::new("aligned", format!("{} bones set to the stock costume's", a.bones), Verdict::Safe));
    again.fact("alignedBones", a.bones);
    again.fact("moved", a.moved);
    again.fact("turned", a.turned);
    again.fact("shifted", a.shifted);
    for (code, models) in [("dropped", a.dropped), ("replaced", a.replaced)] {
        if !models.is_empty() {
            again.fact(code, models.join(", "));
        }
    }
    (packed, again)
}

/// [`prepare_costume`] for the slot it is safe with, and that slot: `base_slot`, or where its skeleton isn't
/// that costume's (or another tool replaced it on the card, stock.rs), one of the fighter's others, of the same
/// team colour first: every other player has those as they are, and sees that one. None is: as for `base_slot`.
pub fn prepare_for_card(raw: &[u8], path: &str, fighter: &Fighter, base_slot: u32, stock: Option<&dyn Stock>) -> (Vec<u8>, Report, u32) {
    let asked = |slot| prepare_costume(raw, path, fighter, slot, stock);
    let base = |slot: u32| stock.and_then(|s| s.base(fighter.cosmetic, u8::try_from(slot).ok()?).ok());
    let own_base = base(base_slot);
    let (pac, report) = asked(base_slot);
    let others = report.verdict == Verdict::OfflineOnly && report.findings.iter().all(|f| f.code == "skeleton" || f.code == "noCard");
    if !others {
        return (pac, report, base_slot);
    }
    let colours = stock.map(|s| s.colours(fighter.cosmetic)).unwrap_or_default();
    let colour = colours.get(base_slot as usize);
    let mut slots: Vec<u32> = (0..colours.len() as u32).filter(|&s| s != base_slot).collect();
    slots.sort_by_key(|&s| colours.get(s as usize) != colour);
    // (Most of a fighter's costumes have one skeleton: each is tried once.)
    let no_base = own_base.is_none();
    let mut tried: Vec<std::sync::Arc<StockCostume>> = own_base.into_iter().collect();
    let mut first = None;
    for slot in slots {
        let Some(b) = base(slot) else { continue };
        if tried.iter().any(|t| skin_check::same_skeletons(t, &b).is_ok()) {
            continue;
        }
        tried.push(b);
        let (pac, report) = asked(slot);
        if report.verdict == Verdict::Safe {
            return (pac, report, slot);
        }
        first.get_or_insert((pac, report, slot));
    }
    // (Compared with a costume that is there, the report says more than that its own isn't.)
    first.filter(|_| no_base).unwrap_or((pac, report, base_slot))
}

/// A found costume as [`prepare_for_card`] takes it, and the slot it stands in for: a Melee one is made into one of
/// Project+'s here, on the first of the fighter's own costumes there is.
pub fn as_projects<'a>(f: &'a Found, base_slot: u32, stock: Option<&dyn Stock>) -> Result<(Cow<'a, [u8]>, u32), String> {
    let Some(melee) = &f.melee else { return Ok((Cow::Borrowed(&f.pac), base_slot)) };
    let stock = stock.ok_or("no Project+ card to make it on")?;
    let cosmetic = f.fighter.cosmetic;
    let slots = 0..stock.colours(cosmetic).len().clamp(1, 255) as u8;
    let mut files = slots.map(|slot| stock.file(cosmetic, slot).map(|file| (file, slot)));
    let first = files.next().unwrap_or_else(|| Err("no such fighter on this card".into()));
    let (file, slot) = first.or_else(|e| files.find_map(Result::ok).ok_or(e))?;
    let made = melee.convert(&f.pac, &crate::costume_check::unpack(&file)?, cosmetic)?;
    Ok((Cow::Owned(made), u32::from(slot)))
}

/// A costume's name from the mod's name and the file's variant ("Metal Mario (Gold)").
pub fn skin_name(mod_name: &str, fighter: &Fighter, variant: &str, several: bool) -> String {
    let variant = variant.trim();
    match (mod_name.trim(), several || variant.chars().any(|c| c.is_alphabetic())) {
        ("", _) => format!("{} {variant}", fighter.name).trim().to_owned(),
        (n, true) if !variant.is_empty() && !n.to_lowercase().contains(&variant.to_lowercase()) => format!("{n} ({variant})"),
        (n, _) => n.to_owned(),
    }
}

/// Reads a file of the Brawl disc by its path under `files/` ("fighter/fox/FitFox00.pac").
pub type DiscRead = std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// The disc as a [`DiscRead`]: an extracted folder (one holding `DATA/files` or `files`), or an image
/// read file by file through DolphinTool.
pub fn disc_reader(disc: &str, dolphin_tool: Option<&str>) -> DiscRead {
    use ppo_brawl_assets::sources::{DiscFolderSource, DiscIsoOptions, DiscIsoSource, GameFileSource};
    let (disc, tool) = (disc.to_owned(), dolphin_tool.map(str::to_owned));
    std::sync::Arc::new(move |rel: &str| {
        let mut src: Box<dyn GameFileSource> = match &tool {
            _ if ppo_common::fs_stat::is_dir(&disc) => Box::new(DiscFolderSource::open(&disc).ok()?),
            Some(tool) => Box::new(
                DiscIsoSource::open(DiscIsoOptions { iso_path: disc.clone(), dolphin_tool_path: tool.clone(), tmp_dir: None, exec: None }).ok()?,
            ),
            None => return None,
        };
        let got = src.read(rel).ok().flatten().map(|d| d.to_vec());
        let _ = src.close();
        got
    })
}

/// The build's stock costumes, the card's and then the disc's: Project+'s card holds only the files
/// that differ from the disc, so some slots load the disc's file (Fox's first six on 3.x cards).
pub struct CardAndDisc {
    card_path: std::path::PathBuf,
    card: crate::stock::CardStock,
    disc: Option<DiscRead>,
    bases: std::sync::Mutex<std::collections::HashMap<(u8, u8), std::sync::Arc<StockCostume>>>,
}

impl CardAndDisc {
    pub fn new(card: &std::path::Path, disc: Option<DiscRead>) -> CardAndDisc {
        CardAndDisc {
            card_path: card.to_owned(),
            card: crate::stock::CardStock::new(card, PPLUS_ROOT),
            disc,
            bases: Default::default(),
        }
    }

    /// The disc's path of each of `fighter`'s Masquerade file numbers, slot by slot.
    fn disc_paths(&self, fighter: u8) -> Option<Vec<(String, String)>> {
        use crate::costume_slots::{kind_for_cosmetic, masq_path, parse_masq};
        let kind = kind_for_cosmetic(fighter)?;
        let vol = Fat32Volume::open(&self.card_path).ok()?;
        let numbers = parse_masq(&vol.read_file(&masq_path(PPLUS_ROOT, kind)?).ok()?);
        // costume_file_path("", ..) is "/pf/fighter/<folder>/Fit<Name><NN>.pac"; the disc has no pf/.
        numbers
            .iter()
            .map(|&no| {
                let card = costume_file_path(PPLUS_ROOT, kind, u32::from(no))?;
                Some((card, costume_file_path("", kind, u32::from(no))?.trim_start_matches("/pf/").to_owned()))
            })
            .collect()
    }

    /// A disc's costume file (Brawl's are plain ARCs, larger than what online play sends) checked
    /// as the game would hold it packed.
    fn disc_costume(&self, path: &str) -> Option<Result<StockCostume, String>> {
        let bytes = (self.disc.as_ref()?)(path)?;
        Some(StockCostume::read(&packed_costume(&bytes)).map_err(|e| format!("the disc's {path}: {e}")))
    }
}

impl Stock for CardAndDisc {
    fn base(&self, fighter: u8, base_slot: u8) -> Result<std::sync::Arc<StockCostume>, String> {
        let card_err = match self.card.find(fighter, base_slot) {
            Ok(c) => return Ok(c),
            // (The disc's is Brawl's costume, not the one Project+ has there.)
            Err(e @ NoStock::Replaced) => return Err(e.to_string()),
            Err(NoStock::AskDisc(e)) => e,
        };
        if let Some(c) = self.bases.lock().unwrap().get(&(fighter, base_slot)) {
            return Ok(c.clone());
        }
        let Some((_, path)) = self.disc_paths(fighter).and_then(|p| p.into_iter().nth(usize::from(base_slot))) else {
            return Err(card_err);
        };
        let costume = std::sync::Arc::new(self.disc_costume(&path).ok_or(card_err)??);
        self.bases.lock().unwrap().insert((fighter, base_slot), costume.clone());
        Ok(costume)
    }

    fn file(&self, fighter: u8, base_slot: u8) -> Result<Vec<u8>, String> {
        let why = match self.card.read(fighter, base_slot) {
            Ok(file) => return Ok(file),
            Err(e @ NoStock::Replaced) => return Err(e.to_string()),
            Err(NoStock::AskDisc(e)) => e,
        };
        let (_, path) = self.disc_paths(fighter).and_then(|p| p.into_iter().nth(usize::from(base_slot))).ok_or(why.clone())?;
        self.disc.as_ref().and_then(|disc| disc(&path)).ok_or(why)
    }

    fn colours(&self, fighter: u8) -> Vec<u8> {
        self.card.colours(fighter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighters::FIGHTERS;
    use crate::stock::tests::{skin_file, stock_file, FakeStock};

    fn mario() -> &'static Fighter {
        &FIGHTERS[0]
    }

    /// Three slots, of colours 0, 1 and 0: the first replaced by another tool, the last like it was.
    struct ReplacedStock;

    impl Stock for ReplacedStock {
        fn base(&self, fighter: u8, base_slot: u8) -> Result<std::sync::Arc<StockCostume>, String> {
            match base_slot {
                0 => Err(NoStock::Replaced.to_string()),
                1 => FakeStock.base(fighter, 1),
                _ => FakeStock.base(fighter, 0),
            }
        }

        fn colours(&self, _: u8) -> Vec<u8> {
            vec![0, 1, 0]
        }
    }

    #[test]
    fn a_skin_stands_for_another_costume_where_a_tool_replaced_its_own() {
        let made = |skin: &[u8], slot, stock: &dyn Stock| {
            let (_, r, slot) = prepare_for_card(skin, "FitMarioX.pac", mario(), slot, Some(stock));
            (r.verdict, slot)
        };
        assert_eq!(made(&skin_file(0, 9), 0, &ReplacedStock), (Verdict::Safe, 2));
        assert_eq!(made(&skin_file(1, 9), 0, &ReplacedStock), (Verdict::Safe, 1));
        // And where its own is there, but has other bones.
        assert_eq!(made(&skin_file(0, 9), 1, &ReplacedStock), (Verdict::Safe, 2));
        let mut other = skin_check::fixtures::bones(3);
        other[1].parent = -1;
        let other = skin_check::fixtures::costume(&other, 9);
        assert_eq!(made(&other, 1, &ReplacedStock), (Verdict::OfflineOnly, 1));
        assert_eq!(made(&skin_file(0, 9), 0, &FakeStock), (Verdict::Safe, 0));
    }

    #[test]
    fn a_recolour_with_the_stock_skeleton_is_safe() {
        let stock = FakeStock;
        let r = verify_costume(&skin_file(0, 9), "FitMarioX.pac", mario(), 0, Some(&stock));
        assert_eq!(r.verdict, Verdict::Safe, "{:?}", r.findings);
        assert!(r.facts["bones"].as_u64().unwrap() > 0);
    }

    #[test]
    fn another_skeleton_is_offline_only() {
        let stock = FakeStock;
        // A skin for slot 1 (its hip moved) checked as standing in for slot 0.
        let r = verify_costume(&skin_file(1, 9), "FitMarioX.pac", mario(), 0, Some(&stock));
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        assert_eq!(r.findings[0].code, "skeleton");
        let r = verify_costume(&skin_file(1, 9), "FitMarioX.pac", mario(), 1, Some(&stock));
        assert_eq!(r.verdict, Verdict::Safe);
    }

    #[test]
    fn larger_than_its_fighters_limit_is_refused() {
        // Kirby's limit is his largest stock costume.
        let kirby = crate::fighters::by_cosmetic(6).unwrap();
        let mut f = skin_check::fixtures::costume(&skin_check::fixtures::bones(3), 9);
        f.resize(skin_check::max_memory(6).unwrap() + 1, 0);
        let r = verify_costume(&f, "FitKirbyX.pac", kirby, 0, Some(&FakeStock));
        assert_eq!(r.verdict, Verdict::Refused);
        assert_eq!(r.findings[0].code, "tooLarge");
        assert!(fits_memory(1_000_000, 1_900_000, 17), "Marth past his largest stock costume");
        assert!(!fits_memory(skin_check::MAX_STORED + 1, 1_000_000, 17));
    }

    #[test]
    fn without_a_card_nothing_is_called_safe() {
        let r = verify_costume(&skin_file(0, 9), "FitMarioX.pac", mario(), 0, None);
        assert_eq!(r.verdict, Verdict::OfflineOnly);
        assert_eq!(r.findings[0].code, "noCard");
    }

    #[test]
    fn damaged_is_refused() {
        let mut f = skin_file(0, 9);
        let n = f.len();
        f.truncate(n / 2);
        let r = verify_costume(&f, "FitMarioX.pac", mario(), 0, Some(&FakeStock));
        assert_eq!(r.verdict, Verdict::Refused);
        assert!(!stock_file(0).is_empty());
    }

    #[test]
    fn a_plain_arc_is_packed_like_the_games_own() {
        let plain = b"ARC\0rest of an archive".repeat(50);
        let packed = packed_costume(&plain);
        assert_eq!(packed[0], 0x11);
        assert!(packed.len() < plain.len());
        assert_eq!(packed_costume(&packed), packed);
    }
}
