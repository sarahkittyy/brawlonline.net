//! FAT32 reader/writer for disk images such as Dolphin's virtual SD card (sd.raw).
//!
//! The write side of `tools/sdcard/fat32.py` (same allocation and naming rules): partitionless
//! ("superfloppy") images, which Dolphin creates, and MBR images with a FAT32 partition; VFAT long
//! names; create directories, add, replace and delete files; both FAT copies and the FSInfo free
//! count are updated on flush. `check()` is `patch_sd.py --check`.
//!
//! The image itself is never loaded: all access is positioned reads and writes on the file.
//! Only the first FAT (4 MB for P+'s 2 GB card) is held in memory while the volume is open.
use ppo_common::fs_stat::PathStat as _;
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::path::Path;

use ppo_common::node_error::NodeError;

use crate::fat32::{lfn_checksum, read_at, write_at};

/// What a volume reads and writes: positioned reads and writes, and a sync. A file is one; the skin
/// previews' card overlay (ppo-skins card_overlay.rs) is another, which keeps the writes in memory.
pub trait VolumeIo: Send + Sync {
    fn read_at(&self, buf: &mut [u8], position: u64) -> std::io::Result<usize>;
    fn write_at(&self, buf: &[u8], position: u64) -> std::io::Result<usize>;
    fn sync(&self) -> std::io::Result<()>;
}

impl VolumeIo for File {
    fn read_at(&self, buf: &mut [u8], position: u64) -> std::io::Result<usize> {
        read_at(self, buf, position)
    }
    fn write_at(&self, buf: &[u8], position: u64) -> std::io::Result<usize> {
        write_at(self, buf, position)
    }
    fn sync(&self) -> std::io::Result<()> {
        self.sync_all()
    }
}
use crate::js::{
    buffer_alloc, copy_into, latin1, latin1_bytes, pad_end, put_u16le, put_u32le, read_u16le, read_u32le, subarray,
    trim_end, utf16_len, Error, Result,
};

const ATTR_VOLUME: u8 = 0x08;
const ATTR_DIR: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0f;
const EOC: u32 = 0x0fff_ffff;
const FREE: u32 = 0;
const DIR_ENTRY: usize = 32;

// `FatError` is `Error` of kind `ErrorKind::Fat` (`Error::fat`, `Error::is_fat`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatWriterEntry {
    /// Long name if present, else the 8.3 name (with NT lower-case flags applied).
    pub name: String,
    /// Raw 8.3 name, "NAME.EXT".
    pub short_name: String,
    pub attr: u8,
    pub first_cluster: u32,
    pub size: u32,
    pub is_directory: bool,
    /// Absolute image offsets of every 32-byte slot of this entry (LFN slots, then the 8.3 slot).
    pub slot_offsets: Vec<i64>,
}

const SHORT_OK: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789$%'-_@~`!(){}^#&";
// Characters that may not appear in a VFAT long name (besides control characters). Slashes and
// backslashes never reach a name: paths are split on both.
const LONG_NAME_INVALID_CHARS: &str = "\"*:<>?|";

fn is_invalid_long_name(name: &str) -> bool {
    // `ch.charCodeAt(0)` of a character: its first UTF-16 unit, which is below 0x80 only for that character.
    name.chars().any(|ch| (ch as u32) < 0x20 || ch as u32 == 0x7f || LONG_NAME_INVALID_CHARS.contains(ch))
}

fn split_path(p: &str) -> Vec<String> {
    p.replace('\\', "/").split('/').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

fn looks_like_fat32_bpb(s: &[u8]) -> Result<bool> {
    if s[0] != 0xeb && s[0] != 0xe9 {
        return Ok(false);
    }
    let bps = read_u16le(s, 11)?;
    let spc = s[13];
    Ok([512, 1024, 2048, 4096].contains(&bps)
        && spc > 0
        && (spc & (spc - 1)) == 0
        && s[16] >= 1
        && s[16] <= 2
        && read_u16le(s, 22)? == 0 // FAT32: 16-bit FAT size is zero
        && read_u32le(s, 36)? != 0)
}

/// The local date and time a directory entry is stamped with (a JavaScript `Date`'s `getFullYear()`,
/// `getMonth() + 1`, `getDate()`, `getHours()`, `getMinutes()` and `getSeconds()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FatDateTime {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
}

impl FatDateTime {
    /// `new Date()`.
    pub fn now() -> FatDateTime {
        use chrono::{Datelike, Timelike};
        let now = chrono::Local::now();
        FatDateTime {
            year: now.year(),
            month: now.month(),
            day: now.day(),
            hours: now.hour(),
            minutes: now.minute(),
            seconds: now.second(),
        }
    }
}

/// FAT date/time words for a date (local time, 2 s resolution).
fn fat_timestamp(d: FatDateTime) -> (u16, u16) {
    let year = d.year.clamp(1980, 2107) as u32;
    let date = ((year - 1980) << 9) | (d.month << 5) | d.day;
    let time = (d.hours << 11) | (d.minutes << 5) | (d.seconds / 2);
    (date as u16, time as u16)
}

/// A run of consecutive clusters: `count` of them from `start`, the `index`th of the list they came from.
struct Run {
    start: u32,
    count: usize,
    index: usize,
}

/// A directory's slots as read, and where each cluster of it is.
struct DirSlots {
    buf: Vec<u8>,
    clusters: Vec<u32>,
}

pub struct Fat32Volume {
    fh: Option<Box<dyn VolumeIo>>,
    /// The changed FAT sectors, in the order they were first added. `None` is `NaN`: the sector of
    /// `setFat(undefined, ...)` (see `free_slots`).
    dirty_fat_sectors: Vec<Option<i64>>,
    /// Where the file is for a write with no position: Node writes at position `NaN` there and moves it on (its
    /// writes and reads at a position leave it where it was). Only the `NaN` sector moves it.
    cursor: i64,
    free_hint: i64,
    unsynced: bool,
    /// The time written into new entries instead of the clock's (tests and golden files).
    fixed_now: Option<FatDateTime>,
    pub writable: bool,
    /// Byte offset of the volume in the image (0 for a partitionless image).
    pub base: i64,
    pub bytes_per_sector: i64,
    pub sectors_per_cluster: i64,
    num_fats: i64,
    fat_sectors: i64,
    fat_offset: i64,
    data_offset: i64,
    pub root_cluster: u32,
    fs_info_sector: i64,
    pub cluster_count: i64,
    /// In-memory copy of the first FAT (entries 0 .. clusterCount + 1).
    fat: Vec<u32>,
}

impl std::fmt::Debug for Fat32Volume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fat32Volume")
            .field("writable", &self.writable)
            .field("base", &self.base)
            .field("cluster_count", &self.cluster_count)
            .finish()
    }
}

/// `fs.promises.open(path, flags)` for an image. On Windows Node opens a folder too, for reading and for writing, and
/// it is the first read that fails; Windows does not open one this way.
fn open_image(path: &Path, writable: bool) -> Result<File> {
    match OpenOptions::new().read(true).write(writable).open(path) {
        Ok(fh) => Ok(fh),
        Err(_) if cfg!(windows) && path.fs_is_dir() => {
            Err(Error::node(NodeError::with_code("EISDIR", "EISDIR: illegal operation on a directory, read")))
        }
        Err(e) => Err(Error::io_path(&e, "open", path)),
    }
}

fn read_exactly(fh: Option<&dyn VolumeIo>, pos: i64, len: i64) -> Result<Vec<u8>> {
    let mut buf = buffer_alloc(len)?;
    let mut done = 0usize;
    while done < buf.len() {
        let Some(fh) = fh else {
            return Err(Error::node(NodeError::with_code("EBADF", "file closed")));
        };
        let bytes_read =
            fh.read_at(&mut buf[done..], (pos + done as i64) as u64).map_err(|e| Error::io_call(&e, "read"))?;
        if bytes_read == 0 {
            return Err(Error::fat(format!("short read at 0x{:x}", pos + done as i64)));
        }
        done += bytes_read;
    }
    Ok(buf)
}

impl Fat32Volume {
    /// `Fat32Volume.open(imagePath)`: read-only.
    pub fn open(image_path: impl AsRef<Path>) -> Result<Fat32Volume> {
        Fat32Volume::open_with(image_path, false)
    }

    /// `Fat32Volume.open(imagePath, { writable })`.
    pub fn open_with(image_path: impl AsRef<Path>, writable: bool) -> Result<Fat32Volume> {
        let fh = open_image(image_path.as_ref(), writable)?;
        // An error closes the file (it is dropped).
        Fat32Volume::from_handle(Box::new(fh), writable)
    }

    /// A volume over `io` instead of a file (an image whose writes go elsewhere).
    pub fn open_io(io: Box<dyn VolumeIo>, writable: bool) -> Result<Fat32Volume> {
        Fat32Volume::from_handle(io, writable)
    }

    fn from_handle(fh: Box<dyn VolumeIo>, writable: bool) -> Result<Fat32Volume> {
        let read = |pos: i64, len: i64| read_exactly(Some(fh.as_ref()), pos, len);
        let s0 = read(0, 512)?;
        let mut base: i64 = -1;
        if looks_like_fat32_bpb(&s0)? {
            base = 0;
        } else if s0[510] == 0x55 && s0[511] == 0xaa {
            for i in 0..4 {
                let e = 0x1be + i * 16;
                let kind = s0[e + 4];
                let lba = read_u32le(&s0, e as i64 + 8)?;
                if kind != 0 && lba != 0 && [0x0b, 0x0c, 0x1b, 0x1c].contains(&kind) {
                    base = lba as i64 * 512;
                    break;
                }
            }
        }
        if base < 0 {
            return Err(Error::fat("no FAT32 volume found"));
        }
        let bs = if base == 0 { s0 } else { read(base, 512)? };
        if !looks_like_fat32_bpb(&bs)? {
            return Err(Error::fat("not a FAT32 volume"));
        }
        let bps = read_u16le(&bs, 11)? as i64;
        let spc = bs[13] as i64;
        let reserved = read_u16le(&bs, 14)? as i64;
        let num_fats = bs[16] as i64;
        let total_sectors = match read_u32le(&bs, 32)? {
            0 => read_u16le(&bs, 19)? as i64,
            v => v as i64,
        };
        let fat_sectors = read_u32le(&bs, 36)? as i64;
        let root_cluster = read_u32le(&bs, 44)?;
        let fs_info_sector = read_u16le(&bs, 48)? as i64;
        let fat_offset = base + reserved * bps;
        let data_offset = fat_offset + num_fats * fat_sectors * bps;
        let cluster_count = (total_sectors - (reserved + num_fats * fat_sectors)).div_euclid(spc);
        if cluster_count < 65525 {
            return Err(Error::fat("not a FAT32 volume (too few clusters)"));
        }
        let fat_bytes = read(fat_offset, fat_sectors * bps)?;
        let n = (cluster_count + 2).min((fat_bytes.len() / 4) as i64) as usize;
        let mut fat: Vec<u32> = Vec::with_capacity(n);
        for i in 0..n {
            fat.push(u32::from_le_bytes([
                fat_bytes[i * 4],
                fat_bytes[i * 4 + 1],
                fat_bytes[i * 4 + 2],
                fat_bytes[i * 4 + 3],
            ]));
        }
        drop(fat_bytes);
        Ok(Fat32Volume {
            fh: Some(fh),
            dirty_fat_sectors: Vec::new(),
            cursor: 0,
            free_hint: 2,
            unsynced: false,
            fixed_now: None,
            writable,
            base,
            bytes_per_sector: bps,
            sectors_per_cluster: spc,
            num_fats,
            fat_sectors,
            fat_offset,
            data_offset,
            root_cluster,
            fs_info_sector,
            cluster_count,
            fat,
        })
    }

    /// Makes every entry written from here on carry this date and time instead of the clock's (`None`: the clock
    /// again). For tests.
    pub fn set_now(&mut self, now: Option<FatDateTime>) {
        self.fixed_now = now;
    }

    fn now(&self) -> FatDateTime {
        self.fixed_now.unwrap_or_else(FatDateTime::now)
    }

    pub fn cluster_size(&self) -> i64 {
        self.bytes_per_sector * self.sectors_per_cluster
    }

    /// Flushes pending FAT changes (when writable) and closes the image.
    pub fn close(&mut self) -> Result<()> {
        let flushed = if self.writable { self.flush() } else { Ok(()) };
        self.fh = None;
        flushed
    }

    // ------------------------------------------------------------------ low level

    fn read(&self, pos: i64, len: i64) -> Result<Vec<u8>> {
        read_exactly(self.fh.as_deref(), pos, len)
    }

    /// `this.write(NaN, data)`: Node's `fh.write(data, done, length, NaN)` writes where the file is and moves it on.
    fn write_where_the_file_is(&mut self, data: &[u8]) -> Result<()> {
        if !self.writable {
            return Err(Error::fat("image opened read-only"));
        }
        let mut done = 0usize;
        while done < data.len() {
            let Some(fh) = &self.fh else {
                return Err(Error::node(NodeError::with_code("EBADF", "file closed")));
            };
            let bytes_written =
                fh.write_at(&data[done..], self.cursor as u64).map_err(|e| Error::io_call(&e, "write"))?;
            self.cursor += bytes_written as i64;
            done += bytes_written;
        }
        self.unsynced = true;
        Ok(())
    }

    fn write(&mut self, pos: i64, data: &[u8]) -> Result<()> {
        if !self.writable {
            return Err(Error::fat("image opened read-only"));
        }
        let mut done = 0usize;
        while done < data.len() {
            let Some(fh) = &self.fh else {
                return Err(Error::node(NodeError::with_code("EBADF", "file closed")));
            };
            let bytes_written =
                fh.write_at(&data[done..], (pos + done as i64) as u64).map_err(|e| Error::io_call(&e, "write"))?;
            done += bytes_written;
        }
        self.unsynced = true;
        Ok(())
    }

    fn cluster_offset(&self, c: u32) -> i64 {
        self.data_offset + (c as i64 - 2) * self.cluster_size()
    }

    /// The cluster byte `offset` of the image is in (none: the file tables).
    pub fn cluster_at(&self, offset: u64) -> Option<u32> {
        let at = i64::try_from(offset).ok()? - self.data_offset;
        (at >= 0).then(|| u32::try_from(at / self.cluster_size() + 2).ok()).flatten()
    }

    fn limit(&self) -> i64 {
        (self.fat.len() as i64).min(self.cluster_count + 2)
    }

    /// `this.fat[c] & 0x0fffffff`: 0 past the end of the table.
    fn next(&self, c: i64) -> u32 {
        usize::try_from(c).ok().and_then(|c| self.fat.get(c)).copied().unwrap_or(0) & 0x0fff_ffff
    }

    /// The clusters of a chain, in order. Fails on loops and out-of-range links.
    pub fn chain(&self, first: u32) -> Result<Vec<u32>> {
        let mut out: Vec<u32> = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        let mut c = first;
        while (2..0x0fff_fff8).contains(&c) {
            if seen.contains(&c) || c as i64 >= self.limit() {
                return Err(Error::fat(format!("bad cluster chain at 0x{c:x}")));
            }
            seen.insert(c);
            out.push(c);
            c = self.next(c as i64);
        }
        Ok(out)
    }

    /// Groups clusters into runs of consecutive clusters (one read or write each).
    fn runs(clusters: &[u32]) -> Vec<Run> {
        let mut out: Vec<Run> = Vec::new();
        for (i, &c) in clusters.iter().enumerate() {
            match out.last_mut() {
                Some(last) if last.start as u64 + last.count as u64 == c as u64 => last.count += 1,
                _ => out.push(Run { start: c, count: 1, index: i }),
            }
        }
        out
    }

    fn read_clusters(&self, clusters: &[u32]) -> Result<Vec<u8>> {
        let cs = self.cluster_size();
        let mut out = buffer_alloc(clusters.len() as i64 * cs)?;
        for r in Fat32Volume::runs(clusters) {
            let part = self.read(self.cluster_offset(r.start), r.count as i64 * cs)?;
            copy_into(&mut out, &part, r.index * cs as usize);
        }
        Ok(out)
    }

    /// Writes `data` over the clusters (zero-padding the last one).
    fn write_clusters(&mut self, clusters: &[u32], data: &[u8]) -> Result<()> {
        let cs = self.cluster_size();
        for r in Fat32Volume::runs(clusters) {
            let mut chunk = buffer_alloc(r.count as i64 * cs)?;
            copy_into(&mut chunk, subarray(data, r.index as i64 * cs, (r.index + r.count) as i64 * cs), 0);
            self.write(self.cluster_offset(r.start), &chunk)?;
        }
        Ok(())
    }

    // ------------------------------------------------------------------ reading

    fn dir_slots(&self, first: u32) -> Result<DirSlots> {
        let clusters = self.chain(first)?;
        let buf = self.read_clusters(&clusters)?;
        Ok(DirSlots { buf, clusters })
    }

    /// `offsetOf(i)` of a directory's slots: where byte `i` of them is on the image.
    fn offset_of(&self, slots: &DirSlots, i: usize) -> i64 {
        let cs = self.cluster_size() as usize;
        self.cluster_offset(slots.clusters[i / cs]) + (i % cs) as i64
    }

    pub fn list_dir(&self, first: u32) -> Result<Vec<FatWriterEntry>> {
        let slots = self.dir_slots(first)?;
        let buf = &slots.buf;
        let mut out: Vec<FatWriterEntry> = Vec::new();
        // The parts of a long name by their number, in UTF-16 units (a pair of surrogates may lie across two).
        let mut lfn_parts: BTreeMap<u8, Vec<u16>> = BTreeMap::new();
        let mut lfn_offsets: Vec<i64> = Vec::new();
        let mut lfn_sum: i32 = -1;
        let mut i = 0usize;
        while i + DIR_ENTRY <= buf.len() {
            let at = i;
            i += DIR_ENTRY;
            let e = &buf[at..at + DIR_ENTRY];
            if e[0] == 0x00 {
                break;
            }
            if e[0] == 0xe5 {
                lfn_parts.clear();
                lfn_offsets.clear();
                lfn_sum = -1;
                continue;
            }
            let attr = e[11];
            if attr == ATTR_LFN {
                if e[0] & 0x40 != 0 {
                    lfn_parts.clear();
                    lfn_offsets.clear();
                    lfn_sum = e[13] as i32;
                }
                let raw: Vec<u8> = [&e[1..11], &e[14..26], &e[28..32]].concat();
                let mut s: Vec<u16> = Vec::new();
                for k in 0..13 {
                    let u = u16::from_le_bytes([raw[k * 2], raw[k * 2 + 1]]);
                    if u == 0x0000 {
                        break;
                    }
                    if u != 0xffff {
                        s.push(u);
                    }
                }
                lfn_parts.insert(e[0] & 0x1f, s);
                lfn_offsets.push(self.offset_of(&slots, at));
                continue;
            }
            if attr & ATTR_VOLUME != 0 {
                lfn_parts.clear();
                lfn_offsets.clear();
                lfn_sum = -1;
                continue;
            }
            let mut nm = trim_end(&latin1(&e[0..8])).to_string();
            let mut ext = trim_end(&latin1(&e[8..11])).to_string();
            if e[0] == 0x05 {
                nm = format!("\u{e5}{}", nm.chars().skip(1).collect::<String>());
            }
            let join = |nm: &str, ext: &str| if ext.is_empty() { nm.to_string() } else { format!("{nm}.{ext}") };
            let short_name = join(&nm, &ext);
            if e[12] & 0x08 != 0 {
                nm = nm.to_lowercase();
            }
            if e[12] & 0x10 != 0 {
                ext = ext.to_lowercase();
            }
            let display = join(&nm, &ext);
            let mut long: Option<String> = None;
            if !lfn_parts.is_empty() && lfn_sum == lfn_checksum(&e[0..11]) as i32 {
                let units: Vec<u16> = lfn_parts.values().flatten().copied().collect();
                long = Some(String::from_utf16_lossy(&units));
            }
            let mut slot_offsets = if long.is_some() { std::mem::take(&mut lfn_offsets) } else { Vec::new() };
            slot_offsets.push(self.offset_of(&slots, at));
            let entry = FatWriterEntry {
                name: long.unwrap_or(display),
                short_name,
                attr,
                first_cluster: ((u16::from_le_bytes([e[20], e[21]]) as u32) << 16)
                    | u16::from_le_bytes([e[26], e[27]]) as u32,
                size: u32::from_le_bytes([e[28], e[29], e[30], e[31]]),
                is_directory: (attr & ATTR_DIR) != 0,
                slot_offsets,
            };
            lfn_parts.clear();
            lfn_offsets.clear();
            lfn_sum = -1;
            if entry.short_name == "." || entry.short_name == ".." {
                continue;
            }
            out.push(entry);
        }
        Ok(out)
    }

    fn root_entry(&self) -> FatWriterEntry {
        FatWriterEntry {
            name: "/".to_string(),
            short_name: "/".to_string(),
            attr: ATTR_DIR,
            first_cluster: self.root_cluster,
            size: 0,
            is_directory: true,
            slot_offsets: Vec::new(),
        }
    }

    /// Looks up a path (case-insensitive, long or 8.3 names).
    pub fn lookup(&self, p: &str) -> Result<Option<FatWriterEntry>> {
        let mut cur = self.root_entry();
        for part in split_path(p) {
            if !cur.is_directory {
                return Ok(None);
            }
            let want = part.to_lowercase();
            let hit = self
                .list_dir(cur.first_cluster)?
                .into_iter()
                .find(|e| e.name.to_lowercase() == want || e.short_name.to_lowercase() == want);
            match hit {
                Some(hit) => cur = hit,
                None => return Ok(None),
            }
        }
        Ok(Some(cur))
    }

    pub fn read_file(&self, p: &str) -> Result<Vec<u8>> {
        let e = match self.lookup(p)? {
            Some(e) if !e.is_directory => e,
            _ => return Err(Error::fat(format!("no such file: {p}"))),
        };
        self.read_entry(&e)
    }

    /// The bytes of a file as [`Fat32Volume::list_dir`] or [`Fat32Volume::lookup`] found it.
    pub fn read_entry(&self, e: &FatWriterEntry) -> Result<Vec<u8>> {
        if e.size == 0 {
            return Ok(Vec::new());
        }
        let mut out = self.read_clusters(&self.chain(e.first_cluster)?)?;
        out.truncate(e.size as usize);
        Ok(out)
    }

    // ------------------------------------------------------------------ allocation

    fn set_fat(&mut self, c: u32, v: u32) {
        if let Some(slot) = self.fat.get_mut(c as usize) {
            *slot = (*slot & 0xf000_0000) | (v & 0x0fff_ffff);
        }
        self.mark_dirty(Some(c as i64 / (self.bytes_per_sector / 4)));
        if v == FREE && (c as i64) < self.free_hint {
            self.free_hint = c as i64;
        }
    }

    fn mark_dirty(&mut self, sector: Option<i64>) {
        if !self.dirty_fat_sectors.contains(&sector) {
            self.dirty_fat_sectors.push(sector);
        }
    }

    /// Allocates `n` clusters (lowest free first) and links them into a chain ending in EOC.
    fn alloc(&mut self, n: usize) -> Result<Vec<u32>> {
        let mut out: Vec<u32> = Vec::new();
        let limit = self.limit();
        let mut c = self.free_hint;
        while out.len() < n {
            while c < limit && self.next(c) != FREE {
                c += 1;
            }
            if c >= limit {
                return Err(Error::fat("the SD card image is full"));
            }
            out.push(c as u32);
            c += 1;
        }
        for i in 0..out.len().saturating_sub(1) {
            self.set_fat(out[i], out[i + 1]);
        }
        if let Some(&last) = out.last() {
            self.set_fat(last, EOC);
        }
        self.free_hint = c;
        Ok(out)
    }

    fn free_chain(&mut self, first: u32) -> Result<()> {
        if first < 2 {
            return Ok(());
        }
        for c in self.chain(first)? {
            self.set_fat(c, FREE);
        }
        Ok(())
    }

    /// Free clusters according to the in-memory FAT.
    pub fn free_clusters(&self) -> u32 {
        let mut free = 0;
        for c in 2..self.limit() {
            if self.next(c) == FREE {
                free += 1;
            }
        }
        free
    }

    /// Writes changed FAT sectors to every FAT copy, updates FSInfo and syncs the file.
    pub fn flush(&mut self) -> Result<()> {
        if !self.dirty_fat_sectors.is_empty() {
            self.write_fats()?;
        }
        if self.unsynced {
            match &self.fh {
                Some(fh) => fh.sync().map_err(|e| Error::io_call(&e, "fsync"))?,
                None => return Err(Error::node(NodeError::with_code("EBADF", "file closed"))),
            }
            self.unsynced = false;
        }
        Ok(())
    }

    fn write_fats(&mut self) -> Result<()> {
        let per_sector = self.bytes_per_sector / 4;
        // `[...this.dirtyFatSectors].sort((a, b) => a - b)`
        let sectors = v8_sort_numbers(self.dirty_fat_sectors.clone());
        for s in sectors {
            let mut data = vec![0u8; self.bytes_per_sector as usize];
            let Some(s) = s else {
                // Sector NaN: no cluster of it is in the FAT, so a sector of zeros, written at position NaN (where the
                // file is), once for each FAT.
                for _ in 0..self.num_fats {
                    self.write_where_the_file_is(&data)?;
                }
                continue;
            };
            for i in 0..per_sector {
                let c = s * per_sector + i;
                if c < self.fat.len() as i64 {
                    put_u32le(&mut data, self.fat[c as usize], i as usize * 4);
                }
            }
            for k in 0..self.num_fats {
                self.write(
                    self.fat_offset + k * self.fat_sectors * self.bytes_per_sector + s * self.bytes_per_sector,
                    &data,
                )?;
            }
        }
        self.dirty_fat_sectors.clear();
        if self.fs_info_sector != 0 && self.fs_info_sector != 0xffff {
            let off = self.base + self.fs_info_sector * self.bytes_per_sector;
            let mut info = self.read(off, 512)?;
            if &info[0..4] == b"RRaA" && &info[0x1e4..0x1e8] == b"rrAa" {
                let mut next_free: u32 = 0xffff_ffff;
                for c in 2..self.limit() {
                    if self.next(c) == FREE {
                        next_free = c as u32;
                        break;
                    }
                }
                put_u32le(&mut info, self.free_clusters(), 0x1e8);
                put_u32le(&mut info, next_free, 0x1ec);
                self.write(off, &info)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ writing

    /// An 11-byte 8.3 name for `name` in the directory, and whether a long name is needed.
    fn short_name_for(&self, dir_cluster: u32, name: &str) -> Result<(Vec<u8>, bool)> {
        let existing: HashSet<String> =
            self.list_dir(dir_cluster)?.into_iter().map(|e| e.short_name.to_uppercase()).collect();
        // `name.lastIndexOf(".")`: a dot is one byte and one UTF-16 unit, so "after the first character" is the same.
        let (base, ext) = match name.rfind('.') {
            Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
            _ => (name, ""),
        };
        let clean = |s: &str| -> String { s.to_uppercase().chars().filter(|&ch| SHORT_OK.contains(ch)).collect() };
        let dotted = |b: &str, e: &str| if e.is_empty() { b.to_string() } else { format!("{b}.{e}") };
        let exact = utf16_len(base) <= 8 && utf16_len(ext) <= 3 && clean(base) == base && clean(ext) == ext;
        if exact && !existing.contains(&dotted(base, ext)) {
            return Ok((latin1_bytes(&format!("{}{}", pad_end(base, 8), pad_end(ext, 3))), false));
        }
        let mut cb = clean(base);
        if cb.is_empty() {
            cb = "FILE".to_string();
        }
        let ce: String = clean(ext).chars().take(3).collect();
        for i in 1..100000 {
            let tail = format!("~{i}");
            let stem = format!("{}{tail}", cb.chars().take(8 - tail.len()).collect::<String>());
            if !existing.contains(&dotted(&stem, &ce)) {
                return Ok((latin1_bytes(&format!("{}{}", pad_end(&stem, 8), pad_end(&ce, 3))), true));
            }
        }
        Err(Error::fat("no free short name"))
    }

    /// Offsets of `need` consecutive free slots in a directory, growing the directory if needed.
    fn free_slots(&mut self, dir_cluster: u32, need: usize) -> Result<Vec<i64>> {
        let slots = self.dir_slots(dir_cluster)?;
        let mut run: Vec<i64> = Vec::new();
        let mut i = 0usize;
        while i + DIR_ENTRY <= slots.buf.len() {
            if slots.buf[i] == 0x00 || slots.buf[i] == 0xe5 {
                run.push(self.offset_of(&slots, i));
                if run.len() == need {
                    return Ok(run);
                }
            } else {
                run.clear();
            }
            i += DIR_ENTRY;
        }
        let per_cluster = self.cluster_size() as usize / DIR_ENTRY;
        let n = (need - run.len()).div_ceil(per_cluster);
        let chain = self.chain(dir_cluster)?;
        let added = self.alloc(n)?;
        // A folder with no cluster of its own (a damaged card) has nothing to link the new ones to:
        // `setFat(undefined, ...)` changes no entry and marks FAT sector NaN as changed, which `flush` writes over
        // the start of the image (README.md, "Decided behaviours").
        match chain.last() {
            Some(&last) => self.set_fat(last, added[0]),
            None => self.mark_dirty(None),
        }
        self.write_clusters(&added, &[])?;
        for &c in &added {
            let mut i = 0i64;
            while i < self.cluster_size() && run.len() < need {
                run.push(self.cluster_offset(c) + i);
                i += DIR_ENTRY as i64;
            }
        }
        Ok(run)
    }

    fn dir_entry(short: &[u8], attr: u8, first: u32, size: u32, when: FatDateTime) -> [u8; DIR_ENTRY] {
        let (date, time) = fat_timestamp(when);
        let mut e = [0u8; DIR_ENTRY];
        copy_into(&mut e, &short[..short.len().min(11)], 0);
        e[11] = attr;
        put_u16le(&mut e, time, 14); // created
        put_u16le(&mut e, date, 16);
        put_u16le(&mut e, date, 18); // accessed
        put_u16le(&mut e, (first >> 16) as u16, 20);
        put_u16le(&mut e, time, 22); // written
        put_u16le(&mut e, date, 24);
        put_u16le(&mut e, (first & 0xffff) as u16, 26);
        put_u32le(&mut e, size, 28);
        e
    }

    fn add_entry(&mut self, dir_cluster: u32, name: &str, attr: u8, first: u32, size: u32) -> Result<()> {
        let length = utf16_len(name);
        if length == 0 || length > 255 || is_invalid_long_name(name) || name == "." || name == ".." {
            let quoted = serde_json::to_string(name).unwrap_or_default();
            return Err(Error::fat(format!("invalid file name: {quoted}")));
        }
        let (short, need_lfn) = self.short_name_for(dir_cluster, name)?;
        let mut slots: Vec<[u8; DIR_ENTRY]> = Vec::new();
        if need_lfn {
            let mut units: Vec<u16> = name.encode_utf16().collect();
            if units.len() % 13 != 0 {
                // A name of exactly 13*k units has no terminator.
                units.push(0x0000);
                while units.len() % 13 != 0 {
                    units.push(0xffff);
                }
            }
            let count = units.len() / 13;
            let sum = lfn_checksum(&short);
            for idx in (1..=count).rev() {
                let part = &units[(idx - 1) * 13..idx * 13];
                let mut e = [0u8; DIR_ENTRY];
                e[0] = (idx | if idx == count { 0x40 } else { 0 }) as u8;
                for (k, &u) in part[..5].iter().enumerate() {
                    put_u16le(&mut e, u, 1 + k * 2);
                }
                e[11] = ATTR_LFN;
                e[12] = 0;
                e[13] = sum;
                for (k, &u) in part[5..11].iter().enumerate() {
                    put_u16le(&mut e, u, 14 + k * 2);
                }
                for (k, &u) in part[11..13].iter().enumerate() {
                    put_u16le(&mut e, u, 28 + k * 2);
                }
                slots.push(e);
            }
        }
        slots.push(Fat32Volume::dir_entry(&short, attr, first, size, self.now()));
        let offsets = self.free_slots(dir_cluster, slots.len())?;
        for (slot, &offset) in slots.iter().zip(&offsets) {
            self.write(offset, slot)?;
        }
        Ok(())
    }

    fn parent_of(&self, p: &str) -> Result<(u32, String)> {
        let mut parts = split_path(p);
        let Some(name) = parts.pop() else {
            return Err(Error::fat("empty path"));
        };
        let parent = format!("/{}", parts.join("/"));
        match self.lookup(&parent)? {
            Some(pe) if pe.is_directory => Ok((pe.first_cluster, name)),
            _ => Err(Error::fat(format!("no such directory: {parent}"))),
        }
    }

    /// Creates a directory (and its parents). Returns its first cluster.
    pub fn mkdir(&mut self, p: &str) -> Result<u32> {
        if let Some(existing) = self.lookup(p)? {
            if !existing.is_directory {
                return Err(Error::fat(format!("{p} exists and is a file")));
            }
            return Ok(existing.first_cluster);
        }
        let parts = split_path(p);
        if parts.len() > 1 {
            self.mkdir(&format!("/{}", parts[..parts.len() - 1].join("/")))?;
        }
        let (parent_cluster, name) = self.parent_of(p)?;
        let c = self.alloc(1)?[0];
        let now = self.now();
        let mut buf = buffer_alloc(self.cluster_size())?;
        copy_into(&mut buf, &Fat32Volume::dir_entry(b".          ", ATTR_DIR, c, 0, now), 0);
        let dotdot = if parent_cluster == self.root_cluster { 0 } else { parent_cluster };
        copy_into(&mut buf, &Fat32Volume::dir_entry(b"..         ", ATTR_DIR, dotdot, 0, now), DIR_ENTRY);
        self.write(self.cluster_offset(c), &buf)?;
        self.add_entry(parent_cluster, &name, ATTR_DIR, c, 0)?;
        Ok(c)
    }

    /// Deletes a file. Returns false if it did not exist.
    pub fn delete(&mut self, p: &str) -> Result<bool> {
        let Some(e) = self.lookup(p)? else {
            return Ok(false);
        };
        if e.is_directory {
            return Err(Error::fat("deleting directories is not supported"));
        }
        self.free_chain(e.first_cluster)?;
        for &off in &e.slot_offsets {
            self.write(off, &[0xe5])?;
        }
        Ok(true)
    }

    /// Adds or replaces a file, creating missing parent directories. Call flush() or close() after.
    pub fn write_file(&mut self, p: &str, data: &[u8]) -> Result<()> {
        let parts = split_path(p);
        if parts.len() > 1 {
            self.mkdir(&format!("/{}", parts[..parts.len() - 1].join("/")))?;
        }
        self.delete(p)?;
        let (parent_cluster, name) = self.parent_of(p)?;
        let mut first = 0;
        if !data.is_empty() {
            let clusters = self.alloc(data.len().div_ceil(self.cluster_size() as usize))?;
            self.write_clusters(&clusters, data)?;
            first = clusters[0];
        }
        // `size >>> 0`
        self.add_entry(parent_cluster, &name, ATTR_ARCHIVE, first, data.len() as u32)
    }

    /// Adds or replaces a file of `size` bytes whose clusters are allocated but not written: the
    /// byte runs `(image offset, length)` where its bytes go, in file order, which together are
    /// `size` bytes long. A card overlay takes those bytes from a file on the host (card_overlay's
    /// virtual files). Call flush() or close() after.
    pub fn allocate_file(&mut self, p: &str, size: u32) -> Result<Vec<(u64, u64)>> {
        let parts = split_path(p);
        if parts.len() > 1 {
            self.mkdir(&format!("/{}", parts[..parts.len() - 1].join("/")))?;
        }
        self.delete(p)?;
        let (parent_cluster, name) = self.parent_of(p)?;
        let cs = self.cluster_size() as u64;
        let mut first = 0;
        let mut out: Vec<(u64, u64)> = Vec::new();
        if size > 0 {
            let clusters = self.alloc((size as u64).div_ceil(cs) as usize)?;
            first = clusters[0];
            let mut left = size as u64;
            for r in Fat32Volume::runs(&clusters) {
                let len = (r.count as u64 * cs).min(left);
                out.push((self.cluster_offset(r.start) as u64, len));
                left -= len;
            }
        }
        self.add_entry(parent_cluster, &name, ATTR_ARCHIVE, first, size)?;
        Ok(out)
    }

    // ------------------------------------------------------------------ checks

    /// Consistency check (`patch_sd.py --check`): every reachable chain is valid, file chains match
    /// their sizes, no cluster is shared, and no allocated cluster is unreachable (lost chains).
    /// Returns the problems found (empty = clean). Uses the in-memory FAT, so call it after flush().
    pub fn check(&self) -> Vec<String> {
        let mut problems: Vec<String> = Vec::new();
        let mut owner: HashMap<u32, String> = HashMap::new();
        match self.chain(self.root_cluster) {
            Ok(chain) => {
                for c in chain {
                    owner.insert(c, "/".to_string());
                }
            }
            Err(err) => return vec![format!("/: {}", err.message)],
        }
        let mut stack: Vec<(String, u32)> = vec![(String::new(), self.root_cluster)];
        while let Some((dir_path, dir_cluster)) = stack.pop() {
            let entries = match self.list_dir(dir_cluster) {
                Ok(entries) => entries,
                Err(err) => {
                    problems.push(format!("{}: {}", if dir_path.is_empty() { "/" } else { &dir_path }, err.message));
                    continue;
                }
            };
            for e in entries {
                let full = format!("{dir_path}/{}", e.name);
                if e.first_cluster < 2 {
                    if !e.is_directory && e.size > 0 {
                        problems.push(format!("{full}: {} bytes but no clusters", e.size));
                    }
                    continue;
                }
                let chain = match self.chain(e.first_cluster) {
                    Ok(chain) => chain,
                    Err(err) => {
                        problems.push(format!("{full}: {}", err.message));
                        continue;
                    }
                };
                if !e.is_directory {
                    let need = (e.size as i64 + self.cluster_size() - 1) / self.cluster_size();
                    if chain.len() as i64 != need {
                        problems.push(format!("{full}: chain {} clusters, size needs {need}", chain.len()));
                    }
                }
                let mut shared = false;
                for &c in &chain {
                    if self.next(c as i64) == FREE {
                        problems.push(format!("{full}: chain links to free cluster 0x{c:x}"));
                    }
                    if let Some(prev) = owner.get(&c) {
                        problems.push(format!("{full}: cluster 0x{c:x} shared with {prev}"));
                        shared = true;
                    }
                    owner.insert(c, full.clone());
                }
                if e.is_directory && !shared {
                    stack.push((full, e.first_cluster));
                }
            }
        }
        let mut lost = 0u64;
        for c in 2..self.limit() {
            if self.next(c) != FREE && !owner.contains_key(&(c as u32)) {
                lost += 1;
            }
        }
        if lost > 0 {
            problems.push(format!("{lost} allocated clusters are not reachable (lost chains)"));
        }
        problems
    }
}

/// `numbers.sort((a, b) => a - b)` as V8 sorts (`None` is `NaN`, for which every comparison is false). Without a
/// `NaN` that is the numbers' order. With one, where it ends up depends on V8's TimSort: an array of fewer than 64 is
/// a first run (`CountAndMakeRun`) then a binary insertion sort, which this is. (A longer one is merged from runs; this
/// sorts it the same way, which can put the `NaN` elsewhere than V8 would.)
fn v8_sort_numbers(mut a: Vec<Option<i64>>) -> Vec<Option<i64>> {
    use std::cmp::Ordering;
    if !a.contains(&None) {
        a.sort();
        return a;
    }
    // `a - b`: Some(order), or None for NaN.
    let cmp = |x: Option<i64>, y: Option<i64>| -> Option<Ordering> { Some(x?.cmp(&y?)) };
    let lt0 = |o: Option<Ordering>| o == Some(Ordering::Less);
    let ge0 = |o: Option<Ordering>| matches!(o, Some(Ordering::Equal | Ordering::Greater));
    let n = a.len();
    if n < 2 {
        return a;
    }
    // CountAndMakeRun(0, n)
    let mut run = 2;
    let descending = lt0(cmp(a[1], a[0]));
    let mut previous = a[1];
    for &current in &a[2..] {
        let order = cmp(current, previous);
        if (descending && ge0(order)) || (!descending && lt0(order)) {
            break;
        }
        previous = current;
        run += 1;
    }
    if descending {
        a[..run].reverse();
    }
    // BinaryInsertionSort(0, run, n)
    for start in run..n {
        let pivot = a[start];
        let (mut left, mut right) = (0, start);
        while left < right {
            let mid = left + ((right - left) >> 1);
            if lt0(cmp(pivot, a[mid])) {
                right = mid;
            } else {
                left = mid + 1;
            }
        }
        a[left..=start].rotate_right(1);
    }
    a
}
