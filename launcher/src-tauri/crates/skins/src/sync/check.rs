//! The receiver's checks of another player's skin (docs/design/skins-sync.md §4): the file is the one
//! asked for, passes the server's `skin_check` within this card's largest stock costume of that
//! fighter, and has exactly the skeleton of the stock costume it stands in for on this card.

use super::{sha256_hex, SharedSkin};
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
    /// The largest unpacked size of `fighter`'s stock costumes (what its resource heap is known to
    /// hold).
    fn fighter_max_unpacked(&self, fighter: u8) -> Result<usize, String>;
}

/// `bytes` received for `skin`: Ok when this machine may load it in place of the base slot.
pub fn check_received(bytes: &[u8], skin: &SharedSkin, stock: &dyn Stock) -> Result<(), String> {
    if bytes.len() as u64 != skin.size {
        return Err(format!("{} bytes where the server listed {}", bytes.len(), skin.size));
    }
    if sha256_hex(bytes) != skin.sha256 {
        return Err("not the file that was asked for".into());
    }
    let max = stock.fighter_max_unpacked(skin.fighter)?;
    let costume = skin_check::check_costume_within(bytes, max).map_err(|e| e.to_string())?;
    let base = stock.base(skin.fighter, skin.base_slot)?;
    skin_check::same_skeletons(&costume, &base)
}

/// The stock costumes on a card (Project+'s layout: Masquerade's lists, `costume_slots`), read once
/// each and kept.
pub struct CardStock {
    card: PathBuf,
    root: String,
    bases: Mutex<HashMap<(u8, u8), Arc<Costume>>>,
    maxima: Mutex<HashMap<u8, usize>>,
}

impl CardStock {
    /// `root`: the game's folder on the card ("/Project+").
    pub fn new(card: impl Into<PathBuf>, root: impl Into<String>) -> CardStock {
        CardStock { card: card.into(), root: root.into(), bases: Mutex::default(), maxima: Mutex::default() }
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

    fn fighter_max_unpacked(&self, fighter: u8) -> Result<usize, String> {
        if let Some(&max) = self.maxima.lock().unwrap().get(&fighter) {
            return Ok(max);
        }
        let (kind, mut volume, mut numbers) = self.files(fighter)?;
        numbers.sort_unstable();
        numbers.dedup();
        let mut max = 0;
        for n in numbers {
            let Some(path) = costume_file_path(&self.root, kind, u32::from(n)) else { continue };
            // A listed file the card lacks is the game's problem, not a size.
            let Ok(bytes) = volume.read_file(&path) else { continue };
            max = max.max(skin_check::unpacked_size(&bytes).unwrap_or(bytes.len()));
        }
        let _ = volume.close();
        if max == 0 {
            return Err("this fighter has no costume on this card".into());
        }
        self.maxima.lock().unwrap().insert(fighter, max);
        Ok(max)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::sync::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use skin_check::fixtures::{bones, costume, lz11_literals, Bone};

    /// Stock costumes in memory: fighter 0's slots 0 and 1 (3 bones; slot 1's hip moved), at most
    /// `max` unpacked.
    pub struct FakeStock {
        pub max: usize,
    }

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

    pub fn shared(file: &[u8], base_slot: u8) -> SharedSkin {
        SharedSkin { sha256: sha256_hex(file), fighter: 0, base_slot, size: file.len() as u64 }
    }

    impl Stock for FakeStock {
        fn base(&self, fighter: u8, base_slot: u8) -> Result<Arc<Costume>, String> {
            if fighter != 0 || base_slot > 1 {
                return Err("no such costume on this card".into());
            }
            Ok(Arc::new(skin_check::check_costume(&stock_file(base_slot)).unwrap()))
        }
        fn fighter_max_unpacked(&self, _fighter: u8) -> Result<usize, String> {
            Ok(self.max)
        }
    }

    #[test]
    fn a_recolour_of_its_base_slot_passes() {
        let stock = FakeStock { max: 1 << 20 };
        for slot in [0, 1] {
            let file = skin_file(slot, 7);
            check_received(&file, &shared(&file, slot), &stock).unwrap();
        }
    }

    #[test]
    fn another_slots_skeleton_is_refused() {
        let stock = FakeStock { max: 1 << 20 };
        let file = skin_file(1, 7);
        let err = check_received(&file, &shared(&file, 0), &stock).unwrap_err();
        assert!(err.contains("differs"), "{err}");
    }

    #[test]
    fn the_wrong_bytes_or_size_or_a_larger_unpacked_file_are_refused() {
        let file = skin_file(0, 7);
        let mut other = shared(&file, 0);
        other.sha256 = sha256_hex(b"x");
        assert!(check_received(&file, &other, &FakeStock { max: 1 << 20 }).unwrap_err().contains("asked for"));
        let mut short = shared(&file, 0);
        short.size -= 1;
        assert!(check_received(&file, &short, &FakeStock { max: 1 << 20 }).is_err());
        let unpacked = skin_check::unpacked_size(&file).unwrap();
        let err = check_received(&file, &shared(&file, 0), &FakeStock { max: unpacked - 1 }).unwrap_err();
        assert!(err.contains("unpacks to"), "{err}");
        check_received(&file, &shared(&file, 0), &FakeStock { max: unpacked }).unwrap();
    }

    #[test]
    fn reads_the_base_slot_and_the_fighters_largest_costume_from_the_card() {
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
        assert_eq!(stock.fighter_max_unpacked(0).unwrap(), skin_check::unpacked_size(&big).unwrap());
        let file = skin_file(1, 9);
        check_received(&file, &shared(&file, 1), &stock).unwrap();
        assert!(check_received(&file, &shared(&file, 0), &stock).is_err());
        assert!(check_received(&file, &shared(&file, 2), &stock).unwrap_err().contains("no such costume"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
