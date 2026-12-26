//! A skin preview's SD card changes (docs/design/skins.md §3): the costume files a preview shows,
//! written into the game's card as the game would read them, but only into an overlay file. The
//! render Dolphin reads the card through it (`-C Dolphin.Core.WiiSDCardOverlay=<file>`, Dolphin's
//! SDCardOverlayStorage): the card itself is never written, so a preview can't damage it, and the
//! Play Dolphin may have it open meanwhile.
//!
//! Overlay file (Dolphin's SDCardStorage.h, little-endian): "BOSDOVL1", u32 range count, u32 0, then
//! per range u64 offset, u32 length, u32 0 and its bytes; ranges sorted, apart, inside the card.
//!
//! Version 2 ("BOSDOVL2", u32 range count, u32 file count, the files' paths as u16 length + UTF-8,
//! then the ranges) also has ranges whose bytes Dolphin reads from a file on this machine when the
//! game reads them: u64 offset, u32 length, u32 file index, u64 offset in the file (a file index of
//! 0xFFFFFFFF: literal bytes follow, as in version 1). A missing or short file reads as zeros. Play
//! puts the player's own skins on the card for online matches that way (online::play_files), from the
//! library's files.
//!
//! Version 3 ("BOSDOVL3", u32 range count, u32 file count, u64 the card's size, then as version 2) is a
//! card larger than its image: what is past the image's end, and in no range, reads as zeros. A file
//! index of 0xFFFFFFFE is a range of zeros, with nothing after it. Play's overlays are of this version,
//! with [`GROW_BYTES`] more room than the card has (`OverlayIo::grow`).

use ppo_brawl_assets::fat32::read_at;
use ppo_brawl_assets::fat32_writer::{Fat32Volume, FatDateTime, VolumeIo};
use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};

pub(crate) const SECTOR: u64 = 512;
pub(crate) const MAGIC: &[u8; 8] = b"BOSDOVL1";
pub(crate) const MAGIC_V2: &[u8; 8] = b"BOSDOVL2";
pub(crate) const MAGIC_V3: &[u8; 8] = b"BOSDOVL3";
pub(crate) const LITERAL: u32 = u32::MAX;
pub(crate) const ZEROS: u32 = u32::MAX - 1;
/// Dolphin's limit of an overlay's bytes.
pub const MAX_OVERLAY_BYTES: u64 = 256 * 1024 * 1024;
/// How much larger Play's overlays make a card. The builds' cards come nearly full (vBrawl's and Raturdays'
/// have 7 MB free); the skins a build may have on ([`crate::library::MAX_SKINS_ON`]) take at most about 200 MB, and the
/// rest is for the player's songs (players filled the 800 MB that 1 GB left them, bug report #1100). Project+'s file
/// table, twice as large, has entries for just this much.
pub const GROW_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// A card image read from disk, whose writes stay in memory (by sector).
pub struct OverlayIo {
    base: File,
    size: u64,
    /// The image is smaller than `size` ([`OverlayIo::grow`]).
    grown: bool,
    /// Bytes of the image that read as zeros (from, to): the second file table, which became the first's end.
    zeros: (u64, u64),
    sectors: Mutex<BTreeMap<u64, Box<[u8; SECTOR as usize]>>>,
}

impl OverlayIo {
    pub fn open(card: &Path) -> io::Result<OverlayIo> {
        let base = File::open(card)?;
        let size = ppo_common::fs_stat::file_len(&base)?;
        Ok(OverlayIo { base, size, grown: false, zeros: (0, 0), sectors: Mutex::new(BTreeMap::new()) })
    }

    /// Makes the card up to `by` bytes larger, with no file of it moved. A FAT32 volume can only have as many
    /// clusters as its file table has entries, and the builds' tables are full; but there are two of them, one
    /// a copy of the other, right before the first cluster. Together they are one table of twice the size. (A
    /// table with entries to spare stays as it is.) A card this can't be done for keeps its size.
    pub fn grow(&mut self, by: u64) -> io::Result<()> {
        let mut boot = [0u8; SECTOR as usize];
        self.read_base(&mut boot, 0)?;
        let u16_at = |at: usize| u64::from(u16::from_le_bytes([boot[at], boot[at + 1]]));
        let u32_at = |at: usize| u64::from(u32::from_le_bytes(boot[at..at + 4].try_into().unwrap()));
        let (bytes, per_cluster, reserved, tables) = (u16_at(11), u64::from(boot[13]), u16_at(14), u64::from(boot[16]));
        let (sectors, table, backup) = (u32_at(32), u32_at(36), u16_at(50));
        // (FAT32 with no partition table, whose volume is the whole image: as Dolphin and the builds make them.)
        let whole = matches!(boot[0], 0xeb | 0xe9) && u16_at(22) == 0 && bytes == SECTOR && per_cluster > 0 && sectors * bytes == self.size;
        let data = reserved + tables * table;
        if !whole || !(1..=2).contains(&tables) || table == 0 || sectors <= data {
            return Ok(());
        }
        let had = (sectors - data) / per_cluster;
        let entries = |table: u64| table * bytes / 4 - 2;
        let wanted = had + by / (per_cluster * bytes);
        let joined = tables == 2 && wanted > entries(table);
        let now = wanted.min(entries(if joined { 2 * table } else { table }));
        let total = data + now * per_cluster;
        if now <= had || u32::try_from(total).is_err() {
            return Ok(());
        }
        // The new clusters are free: entries past the old last one may hold anything.
        let (start, end) = (reserved * bytes + (had + 2) * 4, (reserved + table) * bytes);
        let mut rest = vec![0u8; (end - start).min((now - had) * 4) as usize];
        self.read_base(&mut rest, start)?;
        let stale = rest.iter().any(|b| *b != 0);
        if joined {
            self.zeros = (end, end + table * bytes);
            boot[16] = 1;
            boot[36..40].copy_from_slice(&(2 * table as u32).to_le_bytes());
            boot[40..42].fill(0);
        }
        boot[32..36].copy_from_slice(&(total as u32).to_le_bytes());
        self.size = total * bytes;
        self.grown = true;
        if stale {
            rest.fill(0);
            for copy in 0..if joined { 1 } else { tables } {
                VolumeIo::write_at(self, &rest, start + copy * table * bytes)?;
            }
        }
        VolumeIo::write_at(self, &boot, 0)?;
        if backup != 0 && backup < reserved {
            VolumeIo::write_at(self, &boot, backup * bytes)?;
        }
        Ok(())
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
        // (Past the image's end a grown card is zeros.)
        buf[done..].fill(0);
        let (from, to) = (self.zeros.0.max(position), self.zeros.1.min(position + buf.len() as u64));
        if from < to {
            buf[(from - position) as usize..(to - position) as usize].fill(0);
        }
        Ok(done)
    }

    /// The written sectors as the overlay file.
    pub fn overlay(&self) -> io::Result<Vec<u8>> {
        self.overlay_with(&[], &[])
    }

    /// The written sectors and `virtual_ranges` (card offset, length, index into `hosts`, offset
    /// in that file) as an overlay file, of the first version that can hold them.
    pub fn overlay_with(&self, hosts: &[String], virtual_ranges: &[(u64, u64, u32, u64)]) -> io::Result<Vec<u8>> {
        if hosts.len() > MAX_VIRTUAL_FILES {
            return Err(io::Error::other("too many skin files for one card"));
        }
        let sectors = self.sectors.lock().unwrap();
        if sectors.len() as u64 * SECTOR > MAX_OVERLAY_BYTES {
            return Err(io::Error::other("the skin's files are too large to preview"));
        }
        enum Part<'a> {
            Bytes(Vec<&'a [u8; SECTOR as usize]>),
            File(u32, u64),
            Zeros,
        }
        // (offset, length, what is there): runs of consecutive sectors, and the zeros between them.
        let mut parts: Vec<(u64, u64, Part)> = Vec::new();
        for (&i, data) in sectors.iter() {
            match parts.last_mut() {
                Some((offset, length, Part::Bytes(run))) if *offset + *length == i * SECTOR => {
                    run.push(data);
                    *length += SECTOR;
                }
                _ => parts.push((i * SECTOR, SECTOR, Part::Bytes(vec![data]))),
            }
        }
        let mut from = self.zeros.0;
        let written: Vec<(u64, u64)> = parts.iter().map(|p| (p.0, p.0 + p.1)).filter(|p| p.1 > self.zeros.0 && p.0 < self.zeros.1).collect();
        for (start, end) in written.into_iter().chain([(self.zeros.1, self.zeros.1)]) {
            if from < start {
                parts.push((from, start - from, Part::Zeros));
            }
            from = end;
        }
        for &(offset, length, file, file_offset) in virtual_ranges {
            if file as usize >= hosts.len() || length == 0 || length > u32::MAX as u64 || offset + length > self.size {
                return Err(io::Error::other("a skin file's place on the card is wrong"));
            }
            parts.push((offset, length, Part::File(file, file_offset)));
        }
        parts.sort_by_key(|p| p.0);
        if parts.windows(2).any(|w| w[0].0 + w[0].1 > w[1].0) {
            return Err(io::Error::other("the card's changes overlap"));
        }
        let mut out = Vec::with_capacity((sectors.len() as u64 * SECTOR) as usize + hosts.len() * 64 + parts.len() * 24 + 24);
        let plain = !self.grown && hosts.is_empty();
        out.extend_from_slice(if self.grown { MAGIC_V3 } else if plain { MAGIC } else { MAGIC_V2 });
        out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
        out.extend_from_slice(&(hosts.len() as u32).to_le_bytes());
        if self.grown {
            out.extend_from_slice(&self.size.to_le_bytes());
        }
        for h in hosts {
            let b = h.as_bytes();
            if b.is_empty() || b.len() > u16::MAX as usize {
                return Err(io::Error::other("a skin file's path is too long"));
            }
            out.extend_from_slice(&(b.len() as u16).to_le_bytes());
            out.extend_from_slice(b);
        }
        for (offset, length, part) in parts {
            out.extend_from_slice(&offset.to_le_bytes());
            out.extend_from_slice(&(length as u32).to_le_bytes());
            match part {
                Part::Bytes(run) => {
                    out.extend_from_slice(&if plain { 0 } else { LITERAL }.to_le_bytes());
                    for s in run {
                        out.extend_from_slice(&s[..]);
                    }
                }
                Part::File(file, file_offset) => {
                    out.extend_from_slice(&file.to_le_bytes());
                    out.extend_from_slice(&file_offset.to_le_bytes());
                }
                Part::Zeros => out.extend_from_slice(&ZEROS.to_le_bytes()),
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

/// A file on the card whose bytes Dolphin reads from `host` when the game reads them (overlay v2):
/// `size` is its size on the card, whatever `host` holds then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualFile {
    pub path: String,
    pub host: std::path::PathBuf,
    pub size: u32,
}

/// The most host files one overlay names (Dolphin's MAX_FILES).
pub const MAX_VIRTUAL_FILES: usize = 4096;

/// One file the card should have: its path on the card ("/Project+/pf/fighter/mario/FitMario00.pac") and bytes.
#[derive(Debug, Clone)]
pub struct CardFile {
    pub path: String,
    pub data: Vec<u8>,
}

/// The date of an overlay's files: always the same, so that the same skins on the same card make the
/// same overlay (a snapshot of the game names the overlay it was made with).
const MADE: FatDateTime = FatDateTime { year: 2026, month: 1, day: 1, hours: 0, minutes: 0, seconds: 0 };

/// Writes `files` into `card` as an overlay at `out` (the card is only read).
pub fn write_card_overlay(card: &Path, files: &[CardFile], out: &Path) -> Result<(), String> {
    let io = Arc::new(OverlayIo::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?);
    let mut volume = Fat32Volume::open_io(Box::new(Shared(io.clone())), true).map_err(|e| e.to_string())?;
    volume.set_now(Some(MADE));
    let written = files.iter().try_for_each(|f| volume.write_file(&f.path, &f.data)).and_then(|()| volume.flush());
    // (Closing the volume flushes its FAT into the overlay.)
    let closed = volume.close();
    written.and(closed).map_err(|e| e.to_string())?;
    let bytes = io.overlay().map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| format!("Could not write the preview's card changes: {e}"))
}

/// `card` with `by` bytes more room.
fn open_grown(card: &Path, by: u64) -> Result<Arc<OverlayIo>, String> {
    let mut io = OverlayIo::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    io.grow(by).map_err(|e| format!("Could not read the SD card: {e}"))?;
    Ok(Arc::new(io))
}

/// The free bytes of `card` in Play's overlays.
pub fn play_room(card: &Path) -> Result<u64, String> {
    let volume = Fat32Volume::open_io(Box::new(Shared(open_grown(card, GROW_BYTES)?)), false).map_err(|e| e.to_string())?;
    Ok(u64::from(volume.free_clusters()) * volume.cluster_size() as u64)
}

/// Writes `files` and `virtual_files` into `card`, with [`GROW_BYTES`] more room, as Play's overlay at
/// `out` (the card is only read).
pub fn write_play_overlay(card: &Path, files: &[CardFile], virtual_files: &[VirtualFile], out: &Path) -> Result<(), String> {
    write_grown(card, GROW_BYTES, files, virtual_files, out)
}

fn write_grown(card: &Path, by: u64, files: &[CardFile], virtual_files: &[VirtualFile], out: &Path) -> Result<(), String> {
    let io = open_grown(card, by)?;
    let mut volume = Fat32Volume::open_io(Box::new(Shared(io.clone())), true).map_err(|e| e.to_string())?;
    volume.set_now(Some(MADE));
    let mut hosts: Vec<String> = Vec::new();
    let mut ranges: Vec<(u64, u64, u32, u64)> = Vec::new();
    let written = files.iter().try_for_each(|f| volume.write_file(&f.path, &f.data)).and_then(|()| {
        for v in virtual_files {
            let runs = volume.allocate_file(&v.path, v.size)?;
            let index = match hosts.iter().position(|h| Path::new(h) == v.host) {
                Some(i) => i,
                None => {
                    hosts.push(v.host.to_string_lossy().into_owned());
                    hosts.len() - 1
                }
            } as u32;
            let mut in_file = 0u64;
            for (offset, length) in runs {
                ranges.push((offset, length, index, in_file));
                in_file += length;
            }
        }
        volume.flush()
    });
    let closed = volume.close();
    written.and(closed).map_err(|e| e.to_string())?;
    let bytes = io.overlay_with(&hosts, &ranges).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| format!("Could not write the card changes: {e}"))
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

    /// Dolphin's reading of a version 2 or 3 overlay: literal ranges, zeros and host files (zeros when short).
    fn apply_overlay_v2(card: &[u8], overlay: &[u8]) -> Vec<u8> {
        let v3 = &overlay[..8] == MAGIC_V3;
        assert!(v3 || &overlay[..8] == MAGIC_V2);
        let mut out = card.to_vec();
        if v3 {
            out.resize(u64::from_le_bytes(overlay[16..24].try_into().unwrap()) as usize, 0);
            assert!(out.len() > card.len());
        }
        let count = u32::from_le_bytes(overlay[8..12].try_into().unwrap());
        let files = u32::from_le_bytes(overlay[12..16].try_into().unwrap());
        let mut at = if v3 { 24usize } else { 16 };
        let mut hosts = Vec::new();
        for _ in 0..files {
            let n = u16::from_le_bytes(overlay[at..at + 2].try_into().unwrap()) as usize;
            hosts.push(String::from_utf8(overlay[at + 2..at + 2 + n].to_vec()).unwrap());
            at += 2 + n;
        }
        let mut end = 0usize;
        for _ in 0..count {
            let offset = u64::from_le_bytes(overlay[at..at + 8].try_into().unwrap()) as usize;
            let length = u32::from_le_bytes(overlay[at + 8..at + 12].try_into().unwrap()) as usize;
            let file = u32::from_le_bytes(overlay[at + 12..at + 16].try_into().unwrap());
            assert!(offset >= end && offset + length <= out.len());
            at += 16;
            if file == LITERAL {
                out[offset..offset + length].copy_from_slice(&overlay[at..at + length]);
                at += length;
            } else if file == ZEROS {
                out[offset..offset + length].fill(0);
            } else {
                let from = u64::from_le_bytes(overlay[at..at + 8].try_into().unwrap()) as usize;
                at += 8;
                let data = std::fs::read(&hosts[file as usize]).unwrap_or_default();
                for i in 0..length {
                    out[offset + i] = data.get(from + i).copied().unwrap_or(0);
                }
            }
            end = offset + length;
        }
        assert_eq!(at, overlay.len());
        out
    }

    #[test]
    fn virtual_files_read_from_the_host_file_when_it_is_there() {
        let tmp = std::env::temp_dir().join(format!("card-overlay-v2-{}", std::process::id()));
        ppo_common::fs_stat::create_dir_all(&tmp).unwrap();
        let card = tmp.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let before = std::fs::read(&card).unwrap();
        let host = tmp.join("skin.pac");
        let skin = pattern(200_001, 4);
        let later = tmp.join("later.pac");
        let files = [CardFile { path: "/Project+/pf/fighter/mario/FitMario50.pac".into(), data: pattern(3000, 5) }];
        let virtual_files = [
            VirtualFile { path: "/Project+/pf/fighter/mario/FitMario$E000E000E005.pac".into(), host: host.clone(), size: skin.len() as u32 },
            VirtualFile { path: "/Project+/pf/fighter/luigi/FitLuigi$E001E013.pac".into(), host: later.clone(), size: 7000 },
        ];
        std::fs::write(&host, &skin).unwrap();
        let out = tmp.join("play.overlay");
        write_play_overlay(&card, &files, &virtual_files, &out).unwrap();
        assert!(std::fs::read(&card).unwrap() == before, "the card was written");

        let overlay = std::fs::read(&out).unwrap();
        let patched = tmp.join("patched.raw");
        std::fs::write(&patched, apply_overlay_v2(&before, &overlay)).unwrap();
        {
            let seen = Fat32Volume::open(&patched).unwrap();
            assert_eq!(seen.read_file("/Project+/pf/fighter/mario/FitMario$E000E000E005.pac").unwrap(), skin);
            assert_eq!(seen.read_file("/Project+/pf/fighter/mario/FitMario50.pac").unwrap(), pattern(3000, 5));
            // Not downloaded yet: there, as zeros.
            assert_eq!(seen.read_file("/Project+/pf/fighter/luigi/FitLuigi$E001E013.pac").unwrap(), vec![0u8; 7000]);
            assert_eq!(seen.check(), Vec::<String>::new());
        }
        // Fetched while the game runs: the same overlay now reads it.
        std::fs::write(&later, pattern(7000, 6)).unwrap();
        std::fs::write(&patched, apply_overlay_v2(&before, &overlay)).unwrap();
        let seen = Fat32Volume::open(&patched).unwrap();
        assert_eq!(seen.read_file("/Project+/pf/fighter/luigi/FitLuigi$E001E013.pac").unwrap(), pattern(7000, 6));
        drop(seen);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn a_full_card_gets_room_and_no_file_moves() {
        let tmp = std::env::temp_dir().join(format!("card-overlay-grow-{}", std::process::id()));
        ppo_common::fs_stat::create_dir_all(&tmp).unwrap();
        let (card, patched, out) = (tmp.join("sd.raw"), tmp.join("patched.raw"), tmp.join("play.overlay"));
        // A table with no entry to spare (joined with its copy), and one with (Raturdays' card).
        for (clusters, by, joined) in [(66_000, GROW_BYTES, true), (140_000, 4 << 20, false)] {
            make_empty_fat32_image(&card, EmptyFat32 { clusters, ..EmptyFat32::default() }).unwrap();
            let mut image = std::fs::read(&card).unwrap();
            let table = u32::from_le_bytes(image[36..40].try_into().unwrap()) as usize;
            let sectors = 32 + 2 * table + 66_000;
            image.truncate(sectors * 512);
            image[32..36].copy_from_slice(&(sectors as u32).to_le_bytes());
            // (An entry past the last cluster may hold anything.)
            for copy in 0..2 {
                let at = (32 + copy * table) * 512 + 66_010 * 4;
                image[at..at + 4].copy_from_slice(&7u32.to_le_bytes());
            }
            std::fs::write(&card, &image).unwrap();
            let mut vol = Fat32Volume::open_with(&card, true).unwrap();
            let fill = (vol.free_clusters() as usize - 10) * 512;
            vol.write_file("/filler.bin", &pattern(fill, 3)).unwrap();
            vol.close().unwrap();
            let before = std::fs::read(&card).unwrap();

            let skin = pattern(900_000, 9);
            let files = [CardFile { path: "/Project+/pf/fighter/mario/FitMario50.pac".into(), data: skin.clone() }];
            write_grown(&card, by, &files, &[], &out).unwrap();
            assert!(std::fs::read(&card).unwrap() == before, "the card was written");
            let seen = apply_overlay_v2(&before, &std::fs::read(&out).unwrap());
            assert_eq!(seen[16], if joined { 1 } else { 2 });
            std::fs::write(&patched, seen).unwrap();
            let (was, seen) = (Fat32Volume::open(&card).unwrap(), Fat32Volume::open(&patched).unwrap());
            assert_eq!(seen.read_file("/Project+/pf/fighter/mario/FitMario50.pac").unwrap(), skin);
            assert_eq!(seen.read_file("/filler.bin").unwrap(), pattern(fill, 3));
            assert_eq!(seen.lookup("/filler.bin").unwrap(), was.lookup("/filler.bin").unwrap());
            assert_eq!(seen.check(), Vec::<String>::new());
            let room = seen.free_clusters() as u64 * 512 + 900_000;
            assert!(room > if joined { 33_000_000 } else { 4 << 20 }, "{room}");
        }
        std::fs::remove_dir_all(&tmp).unwrap();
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
