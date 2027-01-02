//! The build's stock costumes, whose skeleton a skin is checked against (pack.rs): a skin may show
//! online only with exactly the skeleton of the costume it stands in for.
//!
//! Other tools (the P+ Modding Tool) put their skins on the card in the place of Project+'s costumes,
//! with bones that may be slightly off. Such a costume is not what the other players have, so it is never
//! a stock one here ([`origin`]).

use crate::align::StockCostume;
use crate::costume_slots::{costume_file_path, kind_for_cosmetic, masq_path, masq_slots};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

/// A build's stock costumes, which a skin is checked against.
pub trait Stock: Send + Sync {
    /// The stock costume of `fighter`'s CSS slot `base_slot`, checked.
    fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<StockCostume>, String>;

    /// The file of `fighter`'s CSS slot `base_slot`, as the game has it.
    fn file(&self, _fighter: u8, _base_slot: u8) -> Result<Vec<u8>, String> {
        Err("there are no stock costumes here".into())
    }

    /// The team colour of each of `fighter`'s CSS slots (none: not known).
    fn colours(&self, _fighter: u8) -> Vec<u8> {
        Vec::new()
    }
}

/// Project+'s own costume files, `<fighter>/fit<name><nn>.pac <sha256, 16 digits>` a line after the
/// release's name (tools/pplus_packs/stock_costumes.py, run for each new release).
const STOCK_COSTUMES: &str = include_str!("stock_costumes.txt");
/// A card with this file is Project+'s, so its costumes can be compared with the release's.
pub(crate) const CODESET: &str = "/Project+/NETPLAY.GCT";

static STOCK_SHAS: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| STOCK_COSTUMES.lines().filter_map(|l| l.split_once(' ')).collect());

/// Whose a costume file on the card is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Stock,
    /// Not Project+'s, where Project+ has none: the game would load the Brawl disc's.
    OverDisc,
    /// Not Project+'s, in the place of Project+'s own.
    Replaced,
}

/// Whose the costume at `path` ("/Project+/pf/fighter/mario/FitMario06.pac") with these bytes is.
pub fn origin(path: &str, bytes: &[u8]) -> Origin {
    let name = path.rsplit('/').take(2).collect::<Vec<_>>();
    let [file, folder] = name[..] else { return Origin::Replaced };
    match STOCK_SHAS.get(format!("{folder}/{file}").to_lowercase().as_str()) {
        None => Origin::OverDisc,
        Some(sha) if crate::library::sha256_hex(bytes).starts_with(sha) => Origin::Stock,
        Some(_) => Origin::Replaced,
    }
}

/// Why a slot's costume can't be compared with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoStock {
    /// The card has none (or a replaced one where the disc has the real one).
    AskDisc(String),
    /// Another tool replaced it, and the real one is nowhere here.
    Replaced,
}

impl std::fmt::Display for NoStock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoStock::AskDisc(why) => f.write_str(why),
            NoStock::Replaced => f.write_str("the costume on the card is not Project+'s own"),
        }
    }
}

/// The stock costumes on a card (Project+'s layout: Masquerade's lists, `costume_slots`), read once
/// each and kept.
pub struct CardStock {
    card: PathBuf,
    root: String,
    bases: Mutex<HashMap<(u8, u8), Arc<StockCostume>>>,
}

impl CardStock {
    /// `root`: the game's folder on the card ("/Project+").
    pub fn new(card: impl Into<PathBuf>, root: impl Into<String>) -> CardStock {
        CardStock { card: card.into(), root: root.into(), bases: Mutex::default() }
    }

    /// `fighter`'s gmCharacterKind, the card volume and its Masquerade list.
    fn files(&self, fighter: u8) -> Result<(u32, Fat32Volume, Vec<(u8, u8)>), String> {
        let kind = kind_for_cosmetic(fighter).ok_or("a fighter this build does not have")?;
        let masq = masq_path(&self.root, kind).ok_or("a fighter this build does not have")?;
        let volume = Fat32Volume::open(&self.card).map_err(|e| e.to_string())?;
        let slots = masq_slots(&volume.read_file(&masq).map_err(|e| e.to_string())?);
        Ok((kind, volume, slots))
    }

    /// [`Stock::base`], with why there is none.
    pub fn find(&self, fighter: u8, base_slot: u8) -> Result<Arc<StockCostume>, NoStock> {
        if let Some(c) = self.bases.lock().unwrap().get(&(fighter, base_slot)) {
            return Ok(c.clone());
        }
        let bytes = self.read(fighter, base_slot)?;
        let costume = StockCostume::read(&bytes).map_err(|e| NoStock::AskDisc(format!("the stock costume: {e}")))?;
        let costume = Arc::new(costume);
        self.bases.lock().unwrap().insert((fighter, base_slot), costume.clone());
        Ok(costume)
    }

    /// Project+'s own file of a slot, or why there is none.
    pub fn read(&self, fighter: u8, base_slot: u8) -> Result<Vec<u8>, NoStock> {
        let (kind, mut volume, slots) = self.files(fighter).map_err(NoStock::AskDisc)?;
        let read = || {
            let (_, n) = *slots.get(usize::from(base_slot)).ok_or("no such costume on this card")?;
            let path = costume_file_path(&self.root, kind, u32::from(n)).ok_or("no such costume on this card")?;
            let bytes = volume.read_file(&path).map_err(|e| e.to_string())?;
            Ok::<_, String>((path, bytes))
        };
        let read = read();
        let ours = matches!(volume.lookup(CODESET), Ok(Some(_)));
        let _ = volume.close();
        let (path, bytes) = read.map_err(NoStock::AskDisc)?;
        if ours {
            match origin(&path, &bytes) {
                Origin::Stock => {}
                Origin::OverDisc => return Err(NoStock::AskDisc(NoStock::Replaced.to_string())),
                Origin::Replaced => return Err(NoStock::Replaced),
            }
        }
        Ok(bytes)
    }
}

impl Stock for CardStock {
    fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<StockCostume>, String> {
        self.find(fighter, base_slot).map_err(|e| e.to_string())
    }

    fn file(&self, fighter: u8, base_slot: u8) -> Result<Vec<u8>, String> {
        self.read(fighter, base_slot).map_err(|e| e.to_string())
    }

    fn colours(&self, fighter: u8) -> Vec<u8> {
        self.files(fighter).map(|(_, _, slots)| slots.into_iter().map(|s| s.0).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use skin_check::fixtures::{bones, costume, lz11_literals, Bone};

    /// Stock costumes in memory: fighter 0's slots 0 and 1 (3 bones; slot 1's hip moved).
    pub struct FakeStock;

    pub fn stock_file(slot: u8) -> Vec<u8> {
        let mut b = bones(3);
        if slot == 1 {
            b[2] = Bone { x: 2.5, ..b[2].clone() };
        }
        lz11_literals(&costume(&b, 0))
    }

    /// A skin of fighter 0 for `base_slot` (its textures recoloured).
    pub fn skin_file(base_slot: u8, fill: u8) -> Vec<u8> {
        let mut b = bones(3);
        if base_slot == 1 {
            b[2] = Bone { x: 2.5, ..b[2].clone() };
        }
        lz11_literals(&costume(&b, fill))
    }

    impl Stock for FakeStock {
        fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<StockCostume>, String> {
            if fighter != 0 || base_slot > 1 {
                return Err("no such costume on this card".into());
            }
            Ok(Arc::new(StockCostume::read(&stock_file(base_slot)).unwrap()))
        }

        fn file(&self, fighter: u8, base_slot: u8) -> Result<Vec<u8>, String> {
            self.base(fighter, base_slot).map(|_| stock_file(base_slot))
        }
    }

    #[test]
    fn reads_the_base_slot_from_the_card() {
        let dir = temp_dir("card-stock");
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        // Mario's slots: files 00, 06.
        let mut masq = vec![0u8; 102];
        masq[..6].copy_from_slice(&[0, 0, 9, 6, 0x0c, 0]);
        vol.write_file("/Project+/pf/info/costumeslots/00.masq", &masq).unwrap();
        vol.write_file("/Project+/pf/fighter/mario/FitMario00.pac", &stock_file(0)).unwrap();
        let big = lz11_literals(&costume(&{
            let mut b = bones(3);
            b[2] = Bone { x: 2.5, ..b[2].clone() };
            b
        }, 0));
        vol.write_file("/Project+/pf/fighter/mario/FitMario06.pac", &big).unwrap();
        vol.close().unwrap();

        let stock = CardStock::new(&card, "/Project+");
        let skin = skin_check::check_costume(&skin_file(1, 9)).unwrap();
        assert_eq!(skin_check::same_skeletons(&skin, &stock.base(0, 1).unwrap()), Ok(()));
        assert!(skin_check::same_skeletons(&skin, &stock.base(0, 0).unwrap()).is_err());
        assert!(stock.base(0, 2).err().unwrap().contains("no such costume"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_costume_list_is_the_launchers_release() {
        assert_eq!(STOCK_COSTUMES.lines().next().unwrap(), ppo_dolphin_install::pplus_release::pplus_release().version);
        assert!(STOCK_SHAS.len() > 600);
        assert_eq!(origin("/Project+/pf/fighter/mario/FitMario06.pac", b"x"), Origin::Replaced);
        // Fox's first are the disc's.
        assert_eq!(origin("/Project+/pf/fighter/fox/FitFox00.pac", b"x"), Origin::OverDisc);
    }

    /// Every costume of a real Project+ card is Project+'s own: `PPO_PPLUS_CARD=<sd.raw>`.
    #[test]
    #[ignore]
    fn a_real_cards_costumes_are_stock() {
        let card = std::env::var("PPO_PPLUS_CARD").expect("PPO_PPLUS_CARD");
        let stock = CardStock::new(&card, "/Project+");
        let mut found = 0;
        for f in &crate::fighters::FIGHTERS {
            for slot in 0..stock.colours(f.cosmetic).len() as u8 {
                match stock.find(f.cosmetic, slot) {
                    Ok(_) => found += 1,
                    Err(NoStock::Replaced) => panic!("{} slot {slot} is not Project+'s", f.name),
                    Err(NoStock::AskDisc(why)) => assert!(!why.contains("not Project+'s"), "{} slot {slot}: {why}", f.name),
                }
            }
        }
        println!("{found} costumes");
        assert!(found > 500);
    }
}
