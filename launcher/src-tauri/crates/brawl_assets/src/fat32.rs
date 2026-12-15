//! Read-only FAT32 (and FAT16) reader for disk images such as Dolphin's virtual SD card (sd.raw).
//! Supports MBR-partitioned and partitionless ("superfloppy") images and VFAT long file names.
//! Reads go straight to the file; nothing but small FAT windows is cached.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::Path;

use crate::js::{alloc_zeroed, buffer_alloc, latin1, read_u16le, read_u32le, subarray, trim_end, Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatDirEntry {
    pub name: String,
    pub short_name: String,
    pub is_directory: bool,
    pub size: u32,
    pub first_cluster: u32,
}

/// Where an image's bytes come from. Positions and lengths are the numbers the code works out from the image's
/// own fields, so a damaged image can ask for a length below zero.
pub trait ByteReader: Send {
    fn read(&mut self, position: i64, length: i64) -> Result<Vec<u8>>;
    fn close(&mut self) -> Result<()>;
}

/// `fh.read(buf, 0, buf.length, position)`: one read at a position of the file, not moving anything else.
pub fn read_at(file: &File, buf: &mut [u8], position: u64) -> std::io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        match file.seek_read(buf, position) {
            // Past the end of the file Windows says so with an error; Node reads 0 bytes there.
            Err(e) if e.raw_os_error() == Some(38) => Ok(0),
            other => other,
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_at(buf, position)
    }
}

/// `fh.write(buf, 0, buf.length, position)`.
pub fn write_at(file: &File, buf: &[u8], position: u64) -> std::io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        file.seek_write(buf, position)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_at(buf, position)
    }
}

struct FileReader {
    fh: Option<File>,
}

impl ByteReader for FileReader {
    fn read(&mut self, position: i64, length: i64) -> Result<Vec<u8>> {
        let mut buf = buffer_alloc(length)?;
        let mut done = 0usize;
        while done < buf.len() {
            let Some(fh) = &self.fh else {
                // A closed FileHandle.
                return Err(Error::node(ppo_common::node_error::NodeError::with_code("EBADF", "file closed")));
            };
            let bytes_read =
                read_at(fh, &mut buf[done..], (position + done as i64) as u64).map_err(|e| Error::io_call(&e, "read"))?;
            if bytes_read == 0 {
                return Err(Error::new(format!("FAT: read past end of image at {}", position + done as i64)));
            }
            done += bytes_read;
        }
        Ok(buf)
    }

    fn close(&mut self) -> Result<()> {
        self.fh = None;
        Ok(())
    }
}

/// In-memory reader (used by tests).
pub struct BufferReader {
    buf: Vec<u8>,
}

impl BufferReader {
    pub fn new(buf: Vec<u8>) -> Self {
        BufferReader { buf }
    }
}

impl ByteReader for BufferReader {
    fn read(&mut self, position: i64, length: i64) -> Result<Vec<u8>> {
        if position + length > self.buf.len() as i64 {
            return Err(Error::new("FAT: read past end of image"));
        }
        Ok(subarray(&self.buf, position, position + length).to_vec())
    }

    fn close(&mut self) -> Result<()> {
        // nothing to release
        Ok(())
    }
}

const FAT_WINDOW: i64 = 64 * 1024;

/// A run of contiguous clusters.
#[derive(Debug, Clone, Copy)]
struct Run {
    start: i64,
    count: i64,
}

/// A file of the image with where its bytes are on the image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FatFileRuns {
    pub size: u32,
    /// Runs of `(offset, length)`, in the file's order.
    pub runs: Vec<(i64, i64)>,
}

pub struct FatImage {
    reader: Box<dyn ByteReader>,
    fat_cache: HashMap<i64, Vec<u8>>,
    dir_cache: HashMap<String, Vec<FatDirEntry>>,
    /// 16 or 32.
    pub fat_type: u8,
    /// Byte offset of the FAT volume inside the image (0 for a partitionless image).
    pub part_start: i64,
    bytes_per_sector: i64,
    sectors_per_cluster: i64,
    fat_start: i64,
    root_dir_start: i64,
    root_dir_entries: i64,
    data_start: i64,
    root_cluster: i64,
    cluster_count: i64,
    fat_bytes: i64,
}

impl std::fmt::Debug for FatImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FatImage")
            .field("fat_type", &self.fat_type)
            .field("part_start", &self.part_start)
            .field("cluster_count", &self.cluster_count)
            .finish()
    }
}

impl FatImage {
    pub fn open(path: impl AsRef<Path>) -> Result<FatImage> {
        let path = path.as_ref();
        let fh = match File::open(path) {
            Ok(fh) => fh,
            // Node opens a folder for reading on every system; it is the first read that fails. Windows does not
            // open one this way.
            Err(_) if cfg!(windows) && path.is_dir() => {
                return Err(Error::node(ppo_common::node_error::NodeError::with_code(
                    "EISDIR",
                    "EISDIR: illegal operation on a directory, read",
                )))
            }
            Err(e) => return Err(Error::io_path(&e, "open", path)),
        };
        // An error closes the file (it is dropped with the reader).
        FatImage::from_reader(FileReader { fh: Some(fh) })
    }

    pub fn from_reader(reader: impl ByteReader + 'static) -> Result<FatImage> {
        let mut reader: Box<dyn ByteReader> = Box::new(reader);
        let s0 = reader.read(0, 512)?;
        let mut part_start: i64 = 0;
        if !looks_like_bpb(&s0)? {
            if s0.get(510) != Some(&0x55) || s0.get(511) != Some(&0xaa) {
                return Err(Error::new("FAT: no MBR or boot sector signature"));
            }
            let mut found: i64 = -1;
            for i in 0..4 {
                let e = 0x1be + i * 16;
                let kind = s0[e + 4];
                if [0x01, 0x04, 0x06, 0x0b, 0x0c, 0x0e].contains(&kind) {
                    found = read_u32le(&s0, e as i64 + 8)? as i64;
                    break;
                }
            }
            if found < 0 {
                return Err(Error::new("FAT: no FAT partition in MBR"));
            }
            part_start = found * 512;
        }
        let bs = if part_start == 0 { s0 } else { reader.read(part_start, 512)? };
        if !looks_like_bpb(&bs)? {
            return Err(Error::new("FAT: invalid boot sector"));
        }
        let bps = read_u16le(&bs, 11)? as i64;
        let spc = bs[13] as i64;
        let reserved = read_u16le(&bs, 14)? as i64;
        let num_fats = bs[16] as i64;
        let root_entries = read_u16le(&bs, 17)? as i64;
        let or = |a: i64, b: i64| if a != 0 { a } else { b };
        let tot_sec = or(read_u16le(&bs, 19)? as i64, read_u32le(&bs, 32)? as i64);
        let fat_sz = or(read_u16le(&bs, 22)? as i64, read_u32le(&bs, 36)? as i64);
        let root_dir_sectors = (root_entries * 32 + bps - 1) / bps;
        let first_data = reserved + num_fats * fat_sz + root_dir_sectors;
        let clusters = (tot_sec - first_data).div_euclid(spc);
        if clusters < 4085 {
            return Err(Error::new("FAT12 volumes are not supported"));
        }
        let fat_type: u8 = if clusters < 65525 { 16 } else { 32 };
        Ok(FatImage {
            reader,
            fat_cache: HashMap::new(),
            dir_cache: HashMap::new(),
            fat_type,
            part_start,
            bytes_per_sector: bps,
            sectors_per_cluster: spc,
            fat_start: part_start + reserved * bps,
            root_dir_start: part_start + (reserved + num_fats * fat_sz) * bps,
            root_dir_entries: root_entries,
            data_start: part_start + first_data * bps,
            root_cluster: if fat_type == 32 { read_u32le(&bs, 44)? as i64 } else { 0 },
            cluster_count: clusters,
            fat_bytes: fat_sz * bps,
        })
    }

    pub fn cluster_size(&self) -> i64 {
        self.bytes_per_sector * self.sectors_per_cluster
    }

    pub fn close(&mut self) -> Result<()> {
        self.reader.close()
    }

    fn fat_entry(&mut self, cluster: i64) -> Result<i64> {
        let bytes: i64 = if self.fat_type == 32 { 4 } else { 2 };
        let off = cluster * bytes;
        let win = off.div_euclid(FAT_WINDOW);
        if !self.fat_cache.contains_key(&win) {
            let start = win * FAT_WINDOW;
            let buf = self.reader.read(self.fat_start + start, FAT_WINDOW.min(self.fat_bytes - start))?;
            if self.fat_cache.len() > 256 {
                self.fat_cache.clear();
            }
            self.fat_cache.insert(win, buf);
        }
        let buf = &self.fat_cache[&win];
        let o = off - win * FAT_WINDOW;
        if o + bytes > buf.len() as i64 {
            return Err(Error::new(format!("FAT: cluster {cluster} beyond the FAT")));
        }
        Ok(if self.fat_type == 32 {
            (read_u32le(buf, o)? & 0x0fff_ffff) as i64
        } else {
            read_u16le(buf, o)? as i64
        })
    }

    fn is_end(&self, v: i64) -> bool {
        if self.fat_type == 32 {
            v >= 0x0fff_fff8
        } else {
            v >= 0xfff8
        }
    }

    /// Follows a cluster chain, returning runs of contiguous clusters.
    fn chain(&mut self, first: i64) -> Result<Vec<Run>> {
        let mut runs: Vec<Run> = Vec::new();
        let mut c = first;
        let mut guard: i64 = 0;
        while c >= 2 && !self.is_end(c) && c < self.cluster_count + 2 {
            match runs.last_mut() {
                Some(last) if last.start + last.count == c => last.count += 1,
                _ => runs.push(Run { start: c, count: 1 }),
            }
            c = self.fat_entry(c)?;
            guard += 1;
            if guard > self.cluster_count {
                return Err(Error::new("FAT: cluster chain loop"));
            }
        }
        Ok(runs)
    }

    fn cluster_offset(&self, c: i64) -> i64 {
        self.data_start + (c - 2) * self.cluster_size()
    }

    fn read_chain(&mut self, first: i64, size: Option<i64>) -> Result<Vec<u8>> {
        let runs = self.chain(first)?;
        let mut out: Vec<u8> = Vec::new();
        // `size ?? Infinity`
        let mut remaining = size;
        for r in runs {
            if matches!(remaining, Some(left) if left <= 0) {
                break;
            }
            let all = r.count * self.cluster_size();
            let len = match remaining {
                Some(left) => all.min(left),
                None => all,
            };
            let part = self.reader.read(self.cluster_offset(r.start), len)?;
            out.extend_from_slice(&part);
            if let Some(left) = &mut remaining {
                *left -= len;
            }
        }
        if let Some(size) = size {
            if (out.len() as i64) < size {
                return Err(Error::new("FAT: file is shorter than its directory entry"));
            }
        }
        Ok(out)
    }

    fn read_dir_raw(&mut self, cluster: i64) -> Result<Vec<u8>> {
        if cluster == 0 && self.fat_type == 16 {
            return self.reader.read(self.root_dir_start, self.root_dir_entries * 32);
        }
        self.read_chain(if cluster == 0 { self.root_cluster } else { cluster }, None)
    }

    /// Lists a directory by path ("/" or "" for the root). Matching is case-insensitive.
    pub fn readdir(&mut self, dir_path: &str) -> Result<Vec<FatDirEntry>> {
        let key = normalize(dir_path).to_lowercase();
        if let Some(cached) = self.dir_cache.get(&key) {
            return Ok(cached.clone());
        }
        let entries = if key.is_empty() {
            parse_dir(&self.read_dir_raw(0)?)
        } else {
            match self.stat(dir_path)? {
                Some(e) if e.is_directory => parse_dir(&self.read_dir_raw(e.first_cluster as i64)?),
                _ => return Err(Error::new(format!("FAT: not a directory: {dir_path}"))),
            }
        };
        self.dir_cache.insert(key, entries.clone());
        Ok(entries)
    }

    /// The entry of a path, or `None`. (The original's is a promise that never rejects: a parent that cannot be
    /// read is "not there". The `Result` is kept for the callers' `?`.)
    pub fn stat(&mut self, path: &str) -> Result<Option<FatDirEntry>> {
        let normalized = normalize(path);
        let parts: Vec<&str> = normalized.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            return Ok(Some(FatDirEntry {
                name: String::new(),
                short_name: String::new(),
                is_directory: true,
                size: 0,
                first_cluster: 0,
            }));
        }
        let parent = parts[..parts.len() - 1].join("/");
        let Ok(list) = self.readdir(&parent) else {
            return Ok(None);
        };
        let want = parts[parts.len() - 1].to_lowercase();
        Ok(list.into_iter().find(|e| e.name.to_lowercase() == want || e.short_name.to_lowercase() == want))
    }

    pub fn exists(&mut self, path: &str) -> Result<bool> {
        Ok(self.stat(path)?.is_some())
    }

    /// Every file of the image (not empty) with where its bytes are on the image: runs of `(offset, length)`, in the
    /// file's order. A file whose cluster chain is shorter than the file, or has clusters another file has, is left
    /// out. Folders are walked by their clusters (each once).
    pub fn files(&mut self) -> Result<Vec<FatFileRuns>> {
        let mut out: Vec<FatFileRuns> = Vec::new();
        let mut used = alloc_zeroed((self.cluster_count + 2) as usize)?;
        let mut seen: HashSet<u32> = HashSet::from([0]);
        let mut dirs: Vec<u32> = vec![0];
        let cs = self.cluster_size();
        while let Some(dir) = dirs.pop() {
            for e in parse_dir(&self.read_dir_raw(dir as i64)?) {
                if e.is_directory {
                    if e.first_cluster >= 2 && !seen.contains(&e.first_cluster) {
                        seen.insert(e.first_cluster);
                        dirs.push(e.first_cluster);
                    }
                    continue;
                }
                if e.size == 0 {
                    continue;
                }
                let size = e.size as i64;
                let need = (size + cs - 1) / cs;
                let mut runs: Vec<(i64, i64)> = Vec::new();
                let mut have: i64 = 0;
                let mut clash = false;
                for r in self.chain(e.first_cluster as i64)? {
                    let count = r.count.min(need - have);
                    for c in r.start..r.start + count {
                        clash = clash || used.get(c as usize) == Some(&1);
                    }
                    runs.push((self.cluster_offset(r.start), count * cs));
                    have += count;
                    if have == need {
                        break;
                    }
                }
                if have < need || clash {
                    continue;
                }
                for &(offset, length) in &runs {
                    let first = ((offset - self.data_start) / cs + 2) as usize;
                    let end = (first + (length / cs) as usize).min(used.len());
                    if first < end {
                        used[first..end].fill(1);
                    }
                }
                if let Some(last) = runs.last_mut() {
                    last.1 -= need * cs - size;
                }
                out.push(FatFileRuns { size: e.size, runs });
            }
        }
        Ok(out)
    }

    /// A file's first `length` bytes (all of it when it is shorter), without reading the rest. A folder is "no such
    /// file", as a missing path is. (A negative `length` gives no bytes, as the original's `subarray(0, n)` does.)
    pub fn read_file_head(&mut self, path: &str, length: i64) -> Result<Vec<u8>> {
        let e = match self.stat(path)? {
            Some(e) if !e.is_directory => e,
            _ => return Err(Error::new(format!("FAT: no such file: {path}"))),
        };
        let n = length.min(e.size as i64);
        if n == 0 {
            return Ok(Vec::new());
        }
        let mut out = self.read_chain(e.first_cluster as i64, Some(n))?;
        out.truncate(n.max(0) as usize);
        Ok(out)
    }

    pub fn read_file(&mut self, path: &str) -> Result<Vec<u8>> {
        let Some(e) = self.stat(path)? else {
            return Err(Error::new(format!("FAT: no such file: {path}")));
        };
        if e.is_directory {
            return Err(Error::new(format!("FAT: is a directory: {path}")));
        }
        if e.size == 0 {
            return Ok(Vec::new());
        }
        self.read_chain(e.first_cluster as i64, Some(e.size as i64))
    }
}

fn normalize(p: &str) -> String {
    p.replace('\\', "/").trim_matches('/').to_string()
}

fn looks_like_bpb(s: &[u8]) -> Result<bool> {
    if s.first() != Some(&0xeb) && s.first() != Some(&0xe9) {
        return Ok(false);
    }
    let bps = read_u16le(s, 11)?;
    let spc = s[13];
    Ok([512, 1024, 2048, 4096].contains(&bps) && spc > 0 && (spc & (spc - 1)) == 0 && s[16] >= 1 && s[16] <= 2)
}

pub(crate) fn lfn_checksum(short11: &[u8]) -> u8 {
    let mut sum: u32 = 0;
    for b in &short11[..11] {
        sum = ((((sum & 1) << 7) | (sum >> 1)) + *b as u32) & 0xff;
    }
    sum as u8
}

fn parse_dir(raw: &[u8]) -> Vec<FatDirEntry> {
    let mut out: Vec<FatDirEntry> = Vec::new();
    // The parts of a long name by their place in it, in UTF-16 units (a pair of surrogates may lie across two).
    let mut lfn_parts: Vec<Option<Vec<u16>>> = Vec::new();
    let mut lfn_sum: i32 = -1;
    let u16_at = |o: usize| u16::from_le_bytes([raw[o], raw[o + 1]]);
    for off in (0..raw.len() / 32).map(|i| i * 32) {
        let first = raw[off];
        if first == 0x00 {
            break;
        }
        if first == 0xe5 {
            lfn_parts.clear();
            continue;
        }
        let attr = raw[off + 11];
        if attr == 0x0f {
            let seq = (first & 0x3f) as usize;
            if first & 0x40 != 0 {
                lfn_parts.clear();
            }
            let mut s: Vec<u16> = Vec::new();
            for (o, n) in [(1usize, 5usize), (14, 6), (28, 2)] {
                for i in 0..n {
                    let ch = u16_at(off + o + i * 2);
                    if ch == 0x0000 || ch == 0xffff {
                        break;
                    }
                    s.push(ch);
                }
            }
            // `lfnParts[seq - 1] = s`: a sequence number of 0 sets no element of the array.
            if seq >= 1 {
                if lfn_parts.len() < seq {
                    lfn_parts.resize(seq, None);
                }
                lfn_parts[seq - 1] = Some(s);
            }
            lfn_sum = raw[off + 13] as i32;
            continue;
        }
        if attr & 0x08 != 0 {
            lfn_parts.clear();
            continue; // volume label
        }
        let base_full = latin1(&raw[off..off + 8]);
        let base = trim_end(&base_full);
        let ext_full = latin1(&raw[off + 8..off + 11]);
        let ext = trim_end(&ext_full);
        let case_flags = raw[off + 12];
        let b = if case_flags & 0x08 != 0 { base.to_lowercase() } else { base.to_string() };
        let e = if case_flags & 0x10 != 0 { ext.to_lowercase() } else { ext.to_string() };
        let mut short_name = if !ext.is_empty() { format!("{b}.{e}") } else { b };
        if first == 0x05 {
            short_name = format!("\u{e5}{}", short_name.chars().skip(1).collect::<String>());
        }
        let mut name = short_name.clone();
        if !lfn_parts.is_empty() && lfn_sum == lfn_checksum(&raw[off..off + 11]) as i32 {
            let units: Vec<u16> = lfn_parts.iter().flatten().flatten().copied().collect();
            name = String::from_utf16_lossy(&units);
        }
        lfn_parts.clear();
        if short_name == "." || short_name == ".." {
            continue;
        }
        out.push(FatDirEntry {
            name,
            short_name,
            is_directory: (attr & 0x10) != 0,
            size: u32::from_le_bytes([raw[off + 28], raw[off + 29], raw[off + 30], raw[off + 31]]),
            first_cluster: ((u16_at(off + 20) as u32) << 16) | u16_at(off + 26) as u32,
        });
    }
    out
}
