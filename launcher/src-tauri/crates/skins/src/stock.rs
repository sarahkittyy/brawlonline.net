//! The build's stock costumes, whose skeleton a skin is checked against (pack.rs): a skin may show
//! online only with exactly the skeleton of the costume it stands in for.

use crate::costume_slots::{costume_file_path, kind_for_cosmetic, masq_path, parse_masq};
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use skin_check::Costume;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A build's stock costumes, which a skin is checked against.
pub trait Stock: Send + Sync {
    /// The stock costume of `fighter`'s CSS slot `base_slot`, checked.
    fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<Costume>, String>;
}

/// The stock costumes on a card (Project+'s layout: Masquerade's lists, `costume_slots`), read once
/// each and kept.
pub struct CardStock {
    card: PathBuf,
    root: String,
    bases: Mutex<HashMap<(u8, u8), Arc<Costume>>>,
}

impl CardStock {
    /// `root`: the game's folder on the card ("/Project+").
    pub fn new(card: impl Into<PathBuf>, root: impl Into<String>) -> CardStock {
        CardStock { card: card.into(), root: root.into(), bases: Mutex::default() }
    }

    /// `fighter`'s gmCharacterKind, the card volume and its Masquerade list's file numbers.
    fn files(&self, fighter: u8) -> Result<(u32, Fat32Volume, Vec<u8>), String> {
        let kind = kind_for_cosmetic(fighter).ok_or("a fighter this build does not have")?;
        let masq = masq_path(&self.root, kind).ok_or("a fighter this build does not have")?;
        let volume = Fat32Volume::open(&self.card).map_err(|e| e.to_string())?;
        let numbers = parse_masq(&volume.read_file(&masq).map_err(|e| e.to_string())?);
        Ok((kind, volume, numbers))
    }
}

impl Stock for CardStock {
    fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<Costume>, String> {
        if let Some(c) = self.bases.lock().unwrap().get(&(fighter, base_slot)) {
            return Ok(c.clone());
        }
        let (kind, mut volume, numbers) = self.files(fighter)?;
        let read = || {
            let n = *numbers.get(usize::from(base_slot)).ok_or("no such costume on this card")?;
            let path = costume_file_path(&self.root, kind, u32::from(n)).ok_or("no such costume on this card")?;
            volume.read_file(&path).map_err(|e| e.to_string())
        };
        let bytes = read();
        let _ = volume.close();
        let costume = skin_check::check_costume(&bytes?).map_err(|e| format!("the stock costume: {e}"))?;
        let costume = Arc::new(costume);
        self.bases.lock().unwrap().insert((fighter, base_slot), costume.clone());
        Ok(costume)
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
        fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<Costume>, String> {
            if fighter != 0 || base_slot > 1 {
                return Err("no such costume on this card".into());
            }
            Ok(Arc::new(skin_check::check_costume(&stock_file(base_slot)).unwrap()))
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
}
