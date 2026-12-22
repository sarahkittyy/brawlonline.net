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
//! Version 3 ("BOSDOVL3") is version 2 with the card's size (u64) after the counts: a card without room
//! for the files is made larger for the game alone (`grow`), as empty as it was past the image's end.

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
/// Dolphin's limit of an overlay's bytes.
pub const MAX_OVERLAY_BYTES: u64 = 256 * 1024 * 1024;

/// A card image read from disk, whose writes stay in memory (by sector).
pub struct OverlayIo {
    base: File,
    /// The image's size.
    image: u64,
    /// The card's: the image's, or more once it is grown.
    size: u64,
    sectors: Mutex<BTreeMap<u64, Box<[u8; SECTOR as usize]>>>,
}

impl OverlayIo {
    pub fn open(card: &Path) -> io::Result<OverlayIo> {
        let base = File::open(card)?;
        let size = ppo_common::fs_stat::file_len(&base)?;
        Ok(OverlayIo { base, image: size, size, sectors: Mutex::new(BTreeMap::new()) })
    }

    /// (Zeros past the image's end.)
    fn read_base(&self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        buf.fill(0);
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

impl OverlayIo {
    /// The written sectors and `virtual_ranges` (card offset, length, index into `hosts`, offset
    /// in that file) as a version 2 overlay file.
    pub fn overlay_v2(&self, hosts: &[String], virtual_ranges: &[(u64, u64, u32, u64)]) -> io::Result<Vec<u8>> {
        if hosts.len() > MAX_VIRTUAL_FILES {
            return Err(io::Error::other("too many skin files for one card"));
        }
        let v1 = self.overlay()?;
        // The literal ranges of the v1 file, then the virtual ones, by offset.
        enum Part<'a> {
            Bytes(&'a [u8]),
            File(u32, u64),
        }
        let mut parts: Vec<(u64, u64, Part)> = Vec::new();
        let count = u32::from_le_bytes(v1[8..12].try_into().unwrap());
        let mut at = 16usize;
        for _ in 0..count {
            let offset = u64::from_le_bytes(v1[at..at + 8].try_into().unwrap());
            let length = u32::from_le_bytes(v1[at + 8..at + 12].try_into().unwrap()) as usize;
            parts.push((offset, length as u64, Part::Bytes(&v1[at + 16..at + 16 + length])));
            at += 16 + length;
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
        let mut out = Vec::with_capacity(v1.len() + hosts.len() * 64 + virtual_ranges.len() * 24);
        out.extend_from_slice(if self.size > self.image { MAGIC_V3 } else { MAGIC_V2 });
        out.extend_from_slice(&(parts.len() as u32).to_le_bytes());
        out.extend_from_slice(&(hosts.len() as u32).to_le_bytes());
        if self.size > self.image {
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
                Part::Bytes(b) => {
                    out.extend_from_slice(&LITERAL.to_le_bytes());
                    out.extend_from_slice(b);
                }
                Part::File(file, file_offset) => {
                    out.extend_from_slice(&file.to_le_bytes());
                    out.extend_from_slice(&file_offset.to_le_bytes());
                }
            }
        }
        Ok(out)
    }
}

/// Where a FAT32 volume's parts are, from its boot sector (512-byte sectors, no partitions).
struct Layout {
    sectors_per_cluster: u64,
    reserved: u64,
    fats: u64,
    fat_sectors: u64,
    clusters: u64,
    backup: u64,
}

impl Layout {
    fn read(io: &OverlayIo) -> io::Result<Option<(Layout, [u8; SECTOR as usize])>> {
        let mut b = [0u8; SECTOR as usize];
        VolumeIo::read_at(io, &mut b, 0)?;
        let u16_at = |at: usize| u64::from(u16::from_le_bytes([b[at], b[at + 1]]));
        let u32_at = |at: usize| u64::from(u32::from_le_bytes(b[at..at + 4].try_into().unwrap()));
        let l = Layout {
            sectors_per_cluster: u64::from(b[13]),
            reserved: u16_at(14),
            fats: u64::from(b[16]),
            fat_sectors: u32_at(36),
            clusters: 0,
            backup: u16_at(50),
        };
        let (total, data) = (u32_at(32), l.data());
        // (A card with partitions has no such boot sector first.)
        if &b[82..87] != b"FAT32" || u16_at(11) != SECTOR || l.sectors_per_cluster == 0 || !(1..=2).contains(&l.fats) || total <= data {
            return Ok(None);
        }
        Ok(Some((Layout { clusters: (total - data) / l.sectors_per_cluster, ..l }, b)))
    }

    fn data(&self) -> u64 {
        self.reserved + self.fats * self.fat_sectors
    }

    /// The most clusters it can have with one file table in the place of the two.
    fn most(&self) -> u64 {
        (self.fats * self.fat_sectors * (SECTOR / 4) - 2).min(0x0fff_fff0)
    }
}

/// The card's size is a multiple of this, as a real one's (its size registers count in such steps).
const SIZE_STEP: u64 = 4 << 20;

impl OverlayIo {
    /// Makes the card larger by at least `bytes` (as far as it goes). A card has two copies of its file
    /// table: the second becomes the end of the first, which can then name twice the clusters, and no file
    /// moves. The Wii reads cards with one table like any other (REX Raturdays' has one).
    fn grow(&mut self, bytes: u64) -> io::Result<()> {
        let Some((l, mut boot)) = Layout::read(self)? else { return Ok(()) };
        let clusters = (l.clusters + bytes.div_ceil(l.sectors_per_cluster * SECTOR)).min(l.most());
        if clusters <= l.clusters {
            return Ok(());
        }
        let total = l.data() + clusters * l.sectors_per_cluster;
        self.size = self.size.max((total * SECTOR).next_multiple_of(SIZE_STEP));
        // The new clusters are free: what is there now is unused, or the second table's.
        let (first, end) = (l.reserved * SECTOR + (l.clusters + 2) * 4, l.reserved * SECTOR + (clusters + 2) * 4);
        let mut at = first;
        while at < end {
            let to = end.min((at / SECTOR + 1) * SECTOR);
            let mut b = vec![0u8; (to - at) as usize];
            VolumeIo::read_at(self, &mut b, at)?;
            if b.iter().any(|v| *v != 0) {
                b.fill(0);
                self.write_at(&b, at)?;
            }
            at = to;
        }
        boot[16] = 1;
        boot[32..36].copy_from_slice(&u32::try_from(total).map_err(io::Error::other)?.to_le_bytes());
        boot[36..40].copy_from_slice(&((l.fats * l.fat_sectors) as u32).to_le_bytes());
        self.write_at(&boot, 0)?;
        if l.backup != 0 && l.backup < l.reserved {
            self.write_at(&boot, l.backup * SECTOR)?;
        }
        Ok(())
    }
}

/// Left free on a card for what the game itself saves.
const GAME_ROOM: u64 = 64 << 20;

/// `card` for writing files of `sizes` in it: made larger when they would leave the game too little room.
fn open_with_room(card: &Path, sizes: impl Iterator<Item = u64>) -> Result<OverlayIo, String> {
    let read = |e: io::Error| format!("Could not read the SD card: {e}");
    let mut io = OverlayIo::open(card).map_err(read)?;
    let volume = Fat32Volume::open(card).map_err(|e| e.to_string())?;
    let cluster = volume.cluster_size() as u64;
    let free = u64::from(volume.free_clusters()) * cluster;
    drop(volume);
    // (And a cluster each for what their names take in the folders, by far enough.)
    let need: u64 = sizes.map(|s| s.next_multiple_of(cluster) + cluster).sum();
    if need + GAME_ROOM.min(free / 4) > free {
        io.grow(need + GAME_ROOM - free.min(GAME_ROOM)).map_err(read)?;
    }
    Ok(io)
}

/// How many bytes of files can be put on `card` for the game, with the room made for them.
pub fn room_for_files(card: &Path) -> Result<u64, String> {
    let io = OverlayIo::open(card).map_err(|e| format!("Could not read the SD card: {e}"))?;
    let volume = Fat32Volume::open(card).map_err(|e| e.to_string())?;
    let mut free = u64::from(volume.free_clusters());
    if let Ok(Some((l, _))) = Layout::read(&io) {
        free += l.most().saturating_sub(l.clusters);
    }
    Ok((free * volume.cluster_size() as u64).saturating_sub(GAME_ROOM))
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
    write_card_overlay_v2(card, files, &[], out)
}

/// Writes `files` and `virtual_files` into `card` as an overlay at `out` (the card is only read):
/// version 1 when there are no virtual files, and version 3 when the card had to be made larger.
pub fn write_card_overlay_v2(card: &Path, files: &[CardFile], virtual_files: &[VirtualFile], out: &Path) -> Result<(), String> {
    let sizes = files.iter().map(|f| f.data.len() as u64).chain(virtual_files.iter().map(|v| u64::from(v.size)));
    let io = Arc::new(open_with_room(card, sizes)?);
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
    let bytes = if hosts.is_empty() && io.size == io.image { io.overlay() } else { io.overlay_v2(&hosts, &ranges) };
    let bytes = bytes.map_err(|e| e.to_string())?;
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

    /// Dolphin's reading of a version 2 or 3 overlay: literal ranges and host files (zeros when short).
    fn apply_overlay_v2(card: &[u8], overlay: &[u8]) -> Vec<u8> {
        let grown = &overlay[..8] == MAGIC_V3;
        assert!(grown || &overlay[..8] == MAGIC_V2);
        let mut out = card.to_vec();
        if grown {
            out.resize(u64::from_le_bytes(overlay[16..24].try_into().unwrap()) as usize, 0);
        }
        let size = out.len();
        let count = u32::from_le_bytes(overlay[8..12].try_into().unwrap());
        let files = u32::from_le_bytes(overlay[12..16].try_into().unwrap());
        let mut at = if grown { 24usize } else { 16 };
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
            assert!(offset >= end && offset + length <= size);
            at += 16;
            if file == LITERAL {
                out[offset..offset + length].copy_from_slice(&overlay[at..at + length]);
                at += length;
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
        write_card_overlay_v2(&card, &files, &virtual_files, &out).unwrap();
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
    fn a_full_card_is_made_larger_for_the_game_alone() {
        let tmp = std::env::temp_dir().join(format!("card-overlay-grown-{}", std::process::id()));
        ppo_common::fs_stat::create_dir_all(&tmp).unwrap();
        let card = tmp.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        // 33 MB, and all but 1 MB of it taken.
        let full = pattern(32 << 20, 3);
        {
            let mut vol = Fat32Volume::open_with(&card, true).unwrap();
            vol.write_file("/Project+/pf/full.bin", &full).unwrap();
            vol.close().unwrap();
        }
        let before = std::fs::read(&card).unwrap();
        let host = tmp.join("song.brstm");
        std::fs::write(&host, pattern(20 << 20, 4)).unwrap();
        let song = |i: u32| VirtualFile { path: format!("/Project+/pf/sound/strm/bo/{i}.brstm"), host: host.clone(), size: 20 << 20 };
        let list = [CardFile { path: "/Project+/pf/sound/tracklist/Menu.tlst".into(), data: pattern(3000, 5) }];
        let out = tmp.join("play.overlay");
        // (The two tables of this card name 66,176 clusters more at most: 33 MB.)
        let room = room_for_files(&card).unwrap();
        assert!(room < 1 << 20, "{room}");
        write_card_overlay_v2(&card, &list, &[song(1)], &out).unwrap();
        assert!(std::fs::read(&card).unwrap() == before, "the card was written");
        let overlay = std::fs::read(&out).unwrap();
        assert_eq!(&overlay[..8], MAGIC_V3);
        assert!(overlay.len() < 1 << 20, "{}", overlay.len());
        // The same files make the same card.
        write_card_overlay_v2(&card, &list, &[song(1)], &out).unwrap();
        assert!(std::fs::read(&out).unwrap() == overlay);

        let patched = tmp.join("patched.raw");
        let seen = apply_overlay_v2(&before, &overlay);
        assert_eq!(seen.len() as u64 % SIZE_STEP, 0);
        std::fs::write(&patched, seen).unwrap();
        let mut seen = Fat32Volume::open_with(&patched, true).unwrap();
        assert_eq!(seen.check(), Vec::<String>::new());
        assert!(seen.read_file("/Project+/pf/full.bin").unwrap() == full);
        assert!(seen.read_file("/Project+/pf/sound/strm/bo/1.brstm").unwrap() == pattern(20 << 20, 4));
        assert_eq!(seen.read_file("/Project+/pf/sound/tracklist/Menu.tlst").unwrap(), pattern(3000, 5));
        // And the game can save on it.
        seen.write_file("/private/wii/photo.bin", &pattern(8 << 20, 6)).unwrap();
        assert_eq!(seen.check(), Vec::<String>::new());
        seen.close().unwrap();
        // More than it can ever hold.
        assert!(write_card_overlay_v2(&card, &list, &[song(1), song(2)], &out).is_err());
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
