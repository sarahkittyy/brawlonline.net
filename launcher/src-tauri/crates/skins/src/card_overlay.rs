//! A skin preview's SD card changes (docs/design/skins.md §3): the costume files a preview shows,
//! written into the game's card as the game would read them, but only into an overlay file. The
//! render Dolphin reads the card through it (`-C Dolphin.Core.WiiSDCardOverlay=<file>`, Dolphin's
//! SDCardOverlayStorage): the card itself is never written, so a preview can't damage it, and the
//! Play Dolphin may have it open meanwhile.
//!
//! Overlay file (Dolphin's SDCardStorage.h, little-endian): "BOSDOVL1", u32 range count, u32 0, then
//! per range u64 offset, u32 length, u32 0 and its bytes; ranges sorted, apart, inside the card.

use ppo_brawl_assets::fat32::read_at;
use ppo_brawl_assets::fat32_writer::{Fat32Volume, VolumeIo};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

const SECTOR: u64 = 512;
const MAGIC: &[u8; 8] = b"BOSDOVL1";
/// Dolphin's limit of an overlay's bytes.
pub const MAX_OVERLAY_BYTES: u64 = 256 * 1024 * 1024;

/// A card image read from disk, whose writes stay in memory (by sector).
pub struct OverlayIo {
    base: File,
    size: u64,
    sectors: Mutex<BTreeMap<u64, Box<[u8; SECTOR as usize]>>>,
}

impl OverlayIo {
    pub fn open(card: &Path) -> io::Result<OverlayIo> {
        let base = File::open(card)?;
        let size = ppo_common::fs_stat::file_len(&base)?;
        Ok(OverlayIo { base, size, sectors: Mutex::new(BTreeMap::new()) })
    }

    fn read_base(&self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        let mut done = 0;
        while done < buf.len() {
            let n = read_at(&self.base, &mut buf[done..], position + done as u64)?;
            if n == 0 {
                break;
            }
            done += n;
        }
        Ok(done)
    }

    /// The written sectors as the overlay file.
    pub fn overlay(&self) -> io::Result<Vec<u8>> {
        let sectors = self.sectors.lock().unwrap();
        let total = sectors.len() as u64 * SECTOR;
        if total > MAX_OVERLAY_BYTES {
            return Err(io::Error::other("the skin's files are too large to preview"));
        }
        // (offset, sectors) runs of consecutive sectors.
        let mut ranges: Vec<(u64, Vec<&[u8; SECTOR as usize]>)> = Vec::new();
        let mut last: Option<u64> = None;
        for (&i, data) in sectors.iter() {
            match ranges.last_mut() {
                Some(run) if last == Some(i - 1) => run.1.push(data),
                _ => ranges.push((i * SECTOR, vec![data])),
            }
            last = Some(i);
        }
        let mut out = Vec::with_capacity(16 + ranges.len() * 16 + total as usize);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&(ranges.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for (offset, data) in ranges {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&((data.len() as u64 * SECTOR) as u32).to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            for s in data {
                out.extend_from_slice(&s[..]);
            }
        }
        Ok(out)
    }
}

impl VolumeIo for OverlayIo {
    fn read_at(&self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.size.saturating_sub(position)) as usize;
        let buf = &mut buf[..n];
        self.read_base(buf, position)?;
        let sectors = self.sectors.lock().unwrap();
        let end = position + n as u64;
        for (&i, s) in sectors.range(position / SECTOR..end.div_ceil(SECTOR)) {
            let from = position.max(i * SECTOR);
            let to = end.min((i + 1) * SECTOR);
            buf[(from - position) as usize..(to - position) as usize]
                .copy_from_slice(&s[(from - i * SECTOR) as usize..(to - i * SECTOR) as usize]);
        }
        Ok(n)
    }

    fn write_at(&self, buf: &[u8], position: u64) -> io::Result<usize> {
        let end = position + buf.len() as u64;
        if end > self.size {
            return Err(io::Error::other("write outside the card"));
        }
        let mut sectors = self.sectors.lock().unwrap();
        for i in position / SECTOR..end.div_ceil(SECTOR) {
            let s = match sectors.entry(i) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let mut s = Box::new([0u8; SECTOR as usize]);
                    self.read_base(&mut s[..], i * SECTOR)?;
                    e.insert(s)
                }
            };
            let from = position.max(i * SECTOR);
            let to = end.min((i + 1) * SECTOR);
            s[(from - i * SECTOR) as usize..(to - i * SECTOR) as usize]
                .copy_from_slice(&buf[(from - position) as usize..(to - position) as usize]);
        }
        Ok(buf.len())
    }

    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

/// `Arc<OverlayIo>` as the volume's I/O, so the overlay can be read once the volume is closed.
struct Shared(Arc<OverlayIo>);

impl VolumeIo for Shared {
    fn read_at(&self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        self.0.read_at(buf, position)
    }
    fn write_at(&self, buf: &[u8], position: u64) -> io::Result<usize> {
        self.0.write_at(buf, position)
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

/// One file the card should have: its path on the card ("/Project+/pf/fighter/mario/FitMario00.pac") and bytes.
#[derive(Debug, Clone)]
pub struct CardFile {
    pub path: String,
    pub data: Vec<u8>,
}

/// Writes `files` into `card` as an overlay at `out` (the card is only read).
pub fn write_card_overlay(card: &Path, files: &[CardFile], out: &Path) -> Result<(), String> {
    let io = Arc::new(OverlayIo::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?);
    let mut volume = Fat32Volume::open_io(Box::new(Shared(io.clone())), true).map_err(|e| e.to_string())?;
    let written = files.iter().try_for_each(|f| volume.write_file(&f.path, &f.data)).and_then(|()| volume.flush());
    // (Closing the volume flushes its FAT into the overlay.)
    let closed = volume.close();
    written.and(closed).map_err(|e| e.to_string())?;
    let bytes = io.overlay().map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| format!("Could not write the preview's card changes: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};

    /// The card as Dolphin's SDCardOverlayStorage reads it: the overlay's ranges over the card's bytes.
    fn apply_overlay(card: &[u8], overlay: &[u8]) -> Vec<u8> {
        assert_eq!(&overlay[..8], MAGIC);
        let mut out = card.to_vec();
        let count = u32::from_le_bytes(overlay[8..12].try_into().unwrap());
        let (mut at, mut end) = (16usize, 0usize);
        for _ in 0..count {
            let offset = u64::from_le_bytes(overlay[at..at + 8].try_into().unwrap()) as usize;
            let length = u32::from_le_bytes(overlay[at + 8..at + 12].try_into().unwrap()) as usize;
            assert!(offset >= end && offset + length <= card.len());
            out[offset..offset + length].copy_from_slice(&overlay[at + 16..at + 16 + length]);
            end = offset + length;
            at += 16 + length;
        }
        assert_eq!(at, overlay.len());
        out
    }

    #[test]
    fn replaces_a_costume_file_without_writing_the_card() {
        let tmp = std::env::temp_dir().join(format!("card-overlay-{}", std::process::id()));
        ppo_common::fs_stat::create_dir_all(&tmp).unwrap();
        let card = tmp.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        {
            let mut vol = Fat32Volume::open_with(&card, true).unwrap();
            vol.write_file("/Project+/pf/fighter/mario/FitMario00.pac", &pattern(70_000, 1)).unwrap();
            vol.write_file("/Project+/pf/fighter/mario/FitMario03.pac", &pattern(5000, 2)).unwrap();
            vol.close().unwrap();
        }
        let before = std::fs::read(&card).unwrap();
        let skin = pattern(123_457, 9);
        let out = tmp.join("skin.overlay");
        let files = [CardFile { path: "/Project+/pf/fighter/mario/FitMario00.pac".into(), data: skin.clone() }];
        write_card_overlay(&card, &files, &out).unwrap();

        assert!(std::fs::read(&card).unwrap() == before, "the card was written");
        let patched = tmp.join("patched.raw");
        std::fs::write(&patched, apply_overlay(&before, &std::fs::read(&out).unwrap())).unwrap();
        let seen = Fat32Volume::open(&patched).unwrap();
        assert_eq!(seen.read_file("/Project+/pf/fighter/mario/FitMario00.pac").unwrap(), skin);
        assert_eq!(seen.read_file("/Project+/pf/fighter/mario/FitMario03.pac").unwrap(), pattern(5000, 2));
        assert_eq!(seen.check(), Vec::<String>::new());
        drop(seen);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
