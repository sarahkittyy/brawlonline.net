//! What the game saved on its card while it played through an overlay (replays, photos, stages, a
//! mod's own settings). Dolphin keeps those writes in a file (SDCardOverlayStorage::KeepWritesIn);
//! once it is gone they are put on the card itself, file by file: the overlay's file tables aren't
//! the card's, so the written bytes can't go where the game put them.

use crate::card_overlay::{LITERAL, MAGIC, MAGIC_V2, MAGIC_V3, SECTOR};
use ppo_brawl_assets::fat32::read_at;
use ppo_brawl_assets::fat32_writer::{Fat32Volume, FatWriterEntry, VolumeIo};
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io;
use std::path::Path;

pub const JOURNAL_MAGIC: &[u8; 8] = b"BOSDWRT1";

enum Bytes {
    Literal(Vec<u8>),
    /// From a skin's file: never the game's, so what is in it does not matter here.
    Host,
}

/// The card as the game saw it: the image, the overlay's ranges and the game's writes.
struct GameCard {
    base: File,
    /// The image's, or more when the overlay made the card larger.
    size: u64,
    ranges: BTreeMap<u64, (u64, Bytes)>,
    written: BTreeMap<u64, [u8; SECTOR as usize]>,
}

fn damaged() -> io::Error {
    io::Error::other("the card's changes are damaged")
}

fn u32_at(b: &[u8], at: usize) -> io::Result<u32> {
    Ok(u32::from_le_bytes(b.get(at..at + 4).ok_or_else(damaged)?.try_into().unwrap()))
}

fn u64_at(b: &[u8], at: usize) -> io::Result<u64> {
    Ok(u64::from_le_bytes(b.get(at..at + 8).ok_or_else(damaged)?.try_into().unwrap()))
}

/// The overlay's ranges, and the card's size when it is larger than the image.
fn read_ranges(b: &[u8]) -> io::Result<(BTreeMap<u64, (u64, Bytes)>, u64)> {
    let v3 = b.starts_with(MAGIC_V3);
    let v2 = v3 || b.starts_with(MAGIC_V2);
    if !v2 && !b.starts_with(MAGIC) {
        return Err(damaged());
    }
    let (count, files) = (u32_at(b, 8)?, if v2 { u32_at(b, 12)? } else { 0 });
    let (mut at, size) = if v3 { (24, u64_at(b, 16)?) } else { (16, 0) };
    for _ in 0..files {
        at += 2 + usize::from(u16::from_le_bytes(b.get(at..at + 2).ok_or_else(damaged)?.try_into().unwrap()));
    }
    let mut out = BTreeMap::new();
    for _ in 0..count {
        let (offset, length, file) = (u64_at(b, at)?, u32_at(b, at + 8)?, u32_at(b, at + 12)?);
        at += 16;
        let bytes = if v2 && file != LITERAL {
            at += 8;
            Bytes::Host
        } else {
            at += length as usize;
            Bytes::Literal(b.get(at - length as usize..at).ok_or_else(damaged)?.to_vec())
        };
        out.insert(offset, (u64::from(length), bytes));
    }
    Ok((out, size))
}

/// The game's writes in order: where, and the bytes. The last one may be cut short (Dolphin ended).
fn read_journal(b: &[u8]) -> io::Result<Vec<(u64, &[u8])>> {
    if !b.starts_with(JOURNAL_MAGIC) {
        return Err(damaged());
    }
    let (mut at, mut out) = (8, Vec::new());
    while let (Ok(offset), Ok(length)) = (u64_at(b, at), u32_at(b, at + 8)) {
        let Some(bytes) = b.get(at + 12..at + 12 + length as usize) else { break };
        out.push((offset, bytes));
        at += 12 + length as usize;
    }
    Ok(out)
}

impl GameCard {
    fn open(card: &Path, overlay: &[u8]) -> io::Result<GameCard> {
        let base = File::open(card)?;
        let size = ppo_common::fs_stat::file_len(&base)?;
        let (ranges, larger) = read_ranges(overlay)?;
        Ok(GameCard { base, size: size.max(larger), ranges, written: BTreeMap::new() })
    }

    fn lay(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let end = offset.checked_add(bytes.len() as u64).filter(|e| *e <= self.size).ok_or_else(damaged)?;
        for i in offset / SECTOR..end.div_ceil(SECTOR) {
            if !self.written.contains_key(&i) {
                let mut s = [0u8; SECTOR as usize];
                VolumeIo::read_at(self, &mut s, i * SECTOR)?;
                self.written.insert(i, s);
            }
            let s = self.written.get_mut(&i).unwrap();
            let (from, to) = (offset.max(i * SECTOR), end.min((i + 1) * SECTOR));
            s[(from - i * SECTOR) as usize..(to - i * SECTOR) as usize].copy_from_slice(&bytes[(from - offset) as usize..(to - offset) as usize]);
        }
        Ok(())
    }
}

impl VolumeIo for GameCard {
    fn read_at(&self, buf: &mut [u8], position: u64) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.size.saturating_sub(position)) as usize;
        let buf = &mut buf[..n];
        buf.fill(0);
        let mut done = 0;
        while done < n {
            match read_at(&self.base, &mut buf[done..], position + done as u64)? {
                0 => break,
                got => done += got,
            }
        }
        let end = position + n as u64;
        // (Ranges never overlap: the one that holds `position` starts last before it.)
        let first = self.ranges.range(..=position).next_back().map_or(position, |(o, _)| *o);
        for (&offset, (length, bytes)) in self.ranges.range(first..end) {
            let (from, to) = (position.max(offset), end.min(offset + length));
            if from >= to {
                continue;
            }
            let out = &mut buf[(from - position) as usize..(to - position) as usize];
            match bytes {
                Bytes::Literal(b) => out.copy_from_slice(&b[(from - offset) as usize..(to - offset) as usize]),
                Bytes::Host => out.fill(0),
            }
        }
        for (&i, s) in self.written.range(position / SECTOR..end.div_ceil(SECTOR)) {
            let (from, to) = (position.max(i * SECTOR), end.min((i + 1) * SECTOR));
            buf[(from - position) as usize..(to - position) as usize].copy_from_slice(&s[(from - i * SECTOR) as usize..(to - i * SECTOR) as usize]);
        }
        Ok(n)
    }
    fn write_at(&self, _: &[u8], _: u64) -> io::Result<usize> {
        Err(io::Error::other("the game's card is only read"))
    }
    fn sync(&self) -> io::Result<()> {
        Ok(())
    }
}

/// Every file of a card by its path in lower case, with the path as written.
fn files(vol: &Fat32Volume) -> Result<BTreeMap<String, (String, FatWriterEntry)>, String> {
    let mut out = BTreeMap::new();
    let root = vol.lookup("/").map_err(|e| e.to_string())?.ok_or("no root folder")?.first_cluster;
    let (mut dirs, mut seen) = (vec![(String::new(), root)], HashSet::new());
    while let Some((dir, cluster)) = dirs.pop() {
        if !seen.insert(cluster) {
            return Err("the card's folders loop".into());
        }
        for e in vol.list_dir(cluster).map_err(|e| e.to_string())? {
            if e.name == "." || e.name == ".." {
                continue;
            }
            let path = format!("{dir}/{}", e.name);
            if e.is_directory {
                dirs.push((path, e.first_cluster));
            } else {
                out.insert(path.to_lowercase(), (path, e));
            }
        }
    }
    Ok(out)
}

fn same(a: &FatWriterEntry, b: &FatWriterEntry) -> bool {
    a.first_cluster == b.first_cluster && a.size == b.size
}

/// Puts on `card` what the game wrote in `journal` while it read the card through `overlay`: the
/// files it made, changed or deleted, except the overlay's own. Returns their paths. The card must
/// be as it was when the overlay was made.
pub fn put_on_card(card: &Path, overlay: &Path, journal: &Path) -> Result<Vec<String>, String> {
    let text = |e: io::Error| e.to_string();
    let journal = std::fs::read(journal).map_err(text)?;
    let writes = read_journal(&journal).map_err(text)?;
    if writes.is_empty() {
        return Ok(Vec::new());
    }
    let overlay = std::fs::read(overlay).map_err(text)?;
    let before = GameCard::open(card, &overlay).map_err(text)?;
    let mut after = GameCard::open(card, &overlay).map_err(text)?;
    for (offset, bytes) in &writes {
        after.lay(*offset, bytes).map_err(text)?;
    }
    let sectors: Vec<u64> = after.written.keys().copied().collect();
    let open = |io: GameCard| Fat32Volume::open_io(Box::new(io), false).map_err(|e| e.to_string());
    let (before, after) = (open(before)?, open(after)?);
    let written: HashSet<u32> = sectors.iter().filter_map(|s| after.cluster_at(s * SECTOR)).collect();
    let mut real = Fat32Volume::open_with(card, true).map_err(|e| e.to_string())?;
    let (was, now, on_card) = (files(&before)?, files(&after)?, files(&real)?);
    // A file the overlay has and the card has not, or has otherwise: a skin's.
    let ours = |key: &str| was.get(key).is_some_and(|(_, w)| !on_card.get(key).is_some_and(|(_, c)| same(w, c)));

    let mut done = Vec::new();
    let result = (|| -> Result<(), String> {
        for (key, (path, e)) in &now {
            if ours(key) {
                continue;
            }
            // (A chain or size that doesn't hold together: a file the game was still writing.)
            let Ok(chain) = after.chain(e.first_cluster) else { continue };
            if (chain.len() as i64) * after.cluster_size() < i64::from(e.size) {
                continue;
            }
            let changed = !was.get(key).is_some_and(|(_, w)| same(w, e)) || chain.iter().any(|c| written.contains(c));
            if changed {
                let data = after.read_file(path).map_err(|e| e.to_string())?;
                if on_card.contains_key(key) && real.read_file(path).is_ok_and(|have| have == data) {
                    continue;
                }
                real.write_file(path, &data).map_err(|e| e.to_string())?;
                done.push(path.clone());
            }
        }
        for (key, (path, _)) in &was {
            if !now.contains_key(key) && !ours(key) && on_card.contains_key(key) {
                real.delete(path).map_err(|e| e.to_string())?;
                done.push(path.clone());
            }
        }
        Ok(())
    })();
    // (Closed either way: what was written so far is whole, its file tables too.)
    let closed = real.close().map_err(|e| e.to_string());
    result.and(closed).map(|()| done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card_overlay::{write_card_overlay_v2, CardFile, VirtualFile};
    use crate::online::testing::temp_dir;
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern, EmptyFat32};

    #[test]
    fn the_games_files_go_on_the_card_and_the_skins_do_not() {
        saves_go_on_the_card("card-writes", 6000);
    }

    #[test]
    fn they_do_from_a_card_made_larger_for_the_game() {
        // (More than the card's 33 MB.)
        saves_go_on_the_card("card-writes-larger", 40 << 20);
    }

    fn saves_go_on_the_card(name: &str, hosted: u32) {
        let dir = temp_dir(name);
        let card = dir.join("sd.raw");
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file("/P/pf/fighter/mario/FitMario00.pac", &pattern(5000, 1)).unwrap();
        vol.write_file("/P/settings.bin", &pattern(900, 2)).unwrap();
        vol.write_file("/P/old.bin", &pattern(700, 3)).unwrap();
        vol.write_file("/P/kept.bin", &pattern(800, 4)).unwrap();
        vol.close().unwrap();

        let host = dir.join("skin.pac");
        std::fs::write(&host, pattern(6000, 5)).unwrap();
        let overlay = dir.join("p.overlay");
        let skins = [CardFile { path: "/P/pf/fighter/mario/FitMario00.pac".into(), data: pattern(9000, 6) }];
        let hosted_files = [VirtualFile { path: "/P/pf/fighter/mario/FitMario$E001E003.pac".into(), host, size: hosted }];
        write_card_overlay_v2(&card, &skins, &hosted_files, &overlay).unwrap();

        // The game, on the card as the overlay shows it: a photo, its settings again, a file gone.
        let seen = dir.join("seen.raw");
        let view = GameCard::open(&card, &std::fs::read(&overlay).unwrap()).unwrap();
        let mut image = vec![0u8; view.size as usize];
        view.read_at(&mut image, 0).unwrap();
        std::fs::write(&seen, &image).unwrap();
        let mut game = Fat32Volume::open_with(&seen, true).unwrap();
        game.write_file("/private/wii/photo.bin", &pattern(40_000, 7)).unwrap();
        game.write_file("/P/settings.bin", &pattern(950, 8)).unwrap();
        game.delete("/P/old.bin").unwrap();
        game.close().unwrap();
        let changed = std::fs::read(&seen).unwrap();
        let mut journal = JOURNAL_MAGIC.to_vec();
        for (i, (a, b)) in image.chunks(512).zip(changed.chunks(512)).enumerate() {
            if a != b {
                journal.extend_from_slice(&(i as u64 * 512).to_le_bytes());
                journal.extend_from_slice(&512u32.to_le_bytes());
                journal.extend_from_slice(b);
            }
        }
        // (Dolphin ended in the middle of the next write.)
        journal.extend_from_slice(&0u64.to_le_bytes());
        journal.extend_from_slice(&512u32.to_le_bytes());
        journal.extend_from_slice(&[0xff; 100]);
        let kept = dir.join("p.writes");
        std::fs::write(&kept, &journal).unwrap();

        let done = put_on_card(&card, &overlay, &kept).unwrap();
        assert_eq!(done, ["/P/settings.bin", "/private/wii/photo.bin", "/P/old.bin"]);
        let vol = Fat32Volume::open(&card).unwrap();
        assert_eq!(vol.read_file("/private/wii/photo.bin").unwrap(), pattern(40_000, 7));
        assert_eq!(vol.read_file("/P/settings.bin").unwrap(), pattern(950, 8));
        assert_eq!(vol.read_file("/P/kept.bin").unwrap(), pattern(800, 4));
        assert_eq!(vol.read_file("/P/pf/fighter/mario/FitMario00.pac").unwrap(), pattern(5000, 1));
        assert!(vol.lookup("/P/old.bin").unwrap().is_none());
        assert!(vol.lookup("/P/pf/fighter/mario/FitMario$E001E003.pac").unwrap().is_none());
        assert_eq!(vol.check(), Vec::<String>::new());
        drop(vol);

        // Nothing written: the card isn't touched.
        std::fs::write(&kept, JOURNAL_MAGIC).unwrap();
        let bytes = std::fs::read(&card).unwrap();
        assert!(put_on_card(&card, &overlay, &kept).unwrap().is_empty());
        assert!(std::fs::read(&card).unwrap() == bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
