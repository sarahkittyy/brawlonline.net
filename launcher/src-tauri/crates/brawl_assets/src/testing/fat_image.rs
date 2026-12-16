//! Synthetic FAT images for tests: an independent builder of populated FAT16/FAT32 images
//! (used to test the reader and the writer against each other) and an empty FAT32 "mkfs".
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::OpenOptions;
use std::path::Path;

use crate::fat32::write_at;
use crate::js::{copy_into, put_u16le, put_u32le, write_latin1, Error, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Node {
    pub name: String,
    pub children: Option<Vec<Node>>,
    pub data: Option<Vec<u8>>,
    pub fragment: bool,
    pub lower_case: bool,
    pub deleted: bool,
}

impl Node {
    /// `{ name, data }`.
    pub fn file(name: &str, data: Vec<u8>) -> Node {
        Node { name: name.to_string(), data: Some(data), ..Node::default() }
    }

    /// `{ name, children }`.
    pub fn dir(name: &str, children: Vec<Node>) -> Node {
        Node { name: name.to_string(), children: Some(children), ..Node::default() }
    }

    pub fn fragment(mut self) -> Node {
        self.fragment = true;
        self
    }

    pub fn lower_case(mut self) -> Node {
        self.lower_case = true;
        self
    }

    pub fn deleted(mut self) -> Node {
        self.deleted = true;
        self
    }
}

const BPS: usize = 512;

/// `buildFat`'s options.
#[derive(Debug, Clone)]
pub struct BuildFat {
    /// 16 or 32.
    pub fat: u8,
    pub partitioned: bool,
    pub tree: Vec<Node>,
}

struct ShortName {
    raw: [u8; 11],
    needs_lfn: bool,
    case_flags: u8,
}

/// Where a directory's entries go: a cluster chain, or the fixed root directory of FAT16.
enum Place {
    Chain(Vec<u32>),
    Root,
}

struct Builder {
    fat32: bool,
    img: Vec<u8>,
    fat_off: usize,
    root_off: usize,
    data_off: usize,
    eoc: u32,
    next_cluster: u32,
    tilde: u32,
}

impl Builder {
    fn fat_set(&mut self, c: u32, v: u32) {
        if self.fat32 {
            put_u32le(&mut self.img, v, self.fat_off + c as usize * 4);
        } else {
            put_u16le(&mut self.img, (v & 0xffff) as u16, self.fat_off + c as usize * 2);
        }
    }

    fn alloc(&mut self, bytes: usize, fragment: bool) -> Vec<u32> {
        let n = bytes.div_ceil(BPS).max(1);
        let list: Vec<u32> = (0..n)
            .map(|_| {
                let c = self.next_cluster;
                self.next_cluster += 1;
                c
            })
            .collect();
        let order: Vec<u32> = if fragment && n > 2 {
            let mut order = vec![list[n - 1]];
            order.extend_from_slice(&list[..n - 1]);
            order
        } else {
            list
        };
        for i in 0..order.len() {
            let v = if i + 1 < order.len() { order[i + 1] } else { self.eoc };
            self.fat_set(order[i], v);
        }
        order
    }

    fn write_chain(&mut self, chain: &[u32], data: &[u8]) {
        for (i, &c) in chain.iter().enumerate() {
            let start = (i * BPS).min(data.len());
            let end = ((i + 1) * BPS).min(data.len());
            copy_into(&mut self.img, &data[start..end], self.data_off + (c as usize - 2) * BPS);
        }
    }

    fn short_name(&mut self, n: &Node) -> ShortName {
        let upper = n.name.to_uppercase();
        let mut raw = [0x20u8; 11];
        let ok = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
        // /^([A-Z0-9_]{1,8})(?:\.([A-Z0-9_]{1,3}))?$/
        let matched: Option<(&str, &str)> = {
            let (b, e) = match upper.split_once('.') {
                Some((b, e)) => (b, Some(e)),
                None => (upper.as_str(), None),
            };
            let base_ok = (1..=8).contains(&b.len()) && b.chars().all(ok);
            let ext_ok = e.is_none_or(|e| (1..=3).contains(&e.len()) && e.chars().all(ok));
            (base_ok && ext_ok).then_some((b, e.unwrap_or("")))
        };
        if let Some((b, e)) = matched {
            if n.name == upper || n.lower_case {
                write_latin1(&mut raw, b, 0);
                write_latin1(&mut raw, e, 8);
                return ShortName { raw, needs_lfn: false, case_flags: if n.lower_case { 0x18 } else { 0 } };
            }
        }
        let kept: String = upper.chars().filter(|&c| ok(c) || c == '.').collect();
        // `.split(/\.(?=[^.]*$)/)`: at the last dot.
        let (b, e) = match kept.rfind('.') {
            Some(dot) => (&kept[..dot], &kept[dot + 1..]),
            None => (kept.as_str(), ""),
        };
        let stem: String = b.chars().filter(|&c| c != '.').take(6).collect();
        write_latin1(&mut raw, &format!("{stem}~{}", self.tilde), 0);
        self.tilde += 1;
        write_latin1(&mut raw, &e.chars().take(3).collect::<String>(), 8);
        ShortName { raw, needs_lfn: true, case_flags: 0 }
    }

    /// The directory's 32-byte entries, and for each node which of them is its own (`_entry`).
    fn dir_entries(&mut self, nodes: &[Node], self_cluster: i64, parent: i64) -> (Vec<[u8; 32]>, Vec<usize>) {
        let mut out: Vec<[u8; 32]> = Vec::new();
        let mut own: Vec<usize> = Vec::new();
        if self_cluster >= 0 {
            for (nm, cl) in [(".", self_cluster), ("..", parent)] {
                let mut e = [0u8; 32];
                e[..11].fill(0x20);
                write_latin1(&mut e, nm, 0);
                e[11] = 0x10;
                put_u16le(&mut e, (cl >> 16) as u16, 20);
                put_u16le(&mut e, (cl & 0xffff) as u16, 26);
                out.push(e);
            }
        }
        for n in nodes {
            let sn = self.short_name(n);
            if sn.needs_lfn {
                let units: Vec<u16> = n.name.encode_utf16().collect();
                let count = (units.len() + 1).div_ceil(13);
                let mut padded: Vec<u16> = units;
                padded.push(0);
                padded.resize(count * 13, 0xffff);
                for k in (1..=count).rev() {
                    let mut e = [0u8; 32];
                    e[0] = (k | if k == count { 0x40 } else { 0 }) as u8;
                    e[11] = 0x0f;
                    e[13] = crate::fat32::lfn_checksum(&sn.raw);
                    let part = &padded[(k - 1) * 13..k * 13];
                    for (i, &u) in part[..5].iter().enumerate() {
                        put_u16le(&mut e, u, 1 + i * 2);
                    }
                    for (i, &u) in part[5..11].iter().enumerate() {
                        put_u16le(&mut e, u, 14 + i * 2);
                    }
                    for (i, &u) in part[11..13].iter().enumerate() {
                        put_u16le(&mut e, u, 28 + i * 2);
                    }
                    out.push(e);
                }
            }
            let mut e = [0u8; 32];
            e[..11].copy_from_slice(&sn.raw);
            if n.deleted {
                e[0] = 0xe5;
            }
            e[11] = if n.children.is_some() { 0x10 } else { 0x20 };
            e[12] = sn.case_flags;
            own.push(out.len());
            out.push(e);
        }
        (out, own)
    }

    fn write_dir(&mut self, nodes: &[Node], self_cluster: i64, parent: i64, mut place: Place) {
        // Children first (so their clusters are known), then this directory's entries.
        let (mut entries, own) = self.dir_entries(nodes, self_cluster, parent);
        for (n, &at) in nodes.iter().zip(&own) {
            if let Some(children) = &n.children {
                let child_entries = children.len() * 3 + 2;
                let chain = self.alloc(child_entries * 32, false);
                put_u16le(&mut entries[at], (chain[0] >> 16) as u16, 20);
                put_u16le(&mut entries[at], (chain[0] & 0xffff) as u16, 26);
                let first = chain[0] as i64;
                self.write_dir(children, first, if self_cluster < 0 { 0 } else { self_cluster }, Place::Chain(chain));
            } else if let Some(data) = &n.data {
                let chain = if !data.is_empty() { self.alloc(data.len(), n.fragment) } else { vec![0] };
                if !data.is_empty() {
                    self.write_chain(&chain, data);
                }
                put_u16le(&mut entries[at], (chain[0] >> 16) as u16, 20);
                put_u16le(&mut entries[at], (chain[0] & 0xffff) as u16, 26);
                put_u32le(&mut entries[at], data.len() as u32, 28);
            }
        }
        let buf: Vec<u8> = entries.concat();
        match &mut place {
            Place::Root => {
                let at = self.root_off;
                copy_into(&mut self.img, &buf, at);
            }
            Place::Chain(chain) => {
                let needed = buf.len().div_ceil(BPS);
                if needed > chain.len() {
                    // Extend the chain for large directories.
                    let extra = self.alloc((needed - chain.len()) * BPS, false);
                    self.fat_set(chain[chain.len() - 1], extra[0]);
                    chain.extend(extra);
                }
                self.write_chain(chain, &buf);
            }
        }
    }
}

/// Builds a small FAT16/FAT32 image (1 sector per cluster) for tests.
pub fn build_fat(opts: &BuildFat) -> Vec<u8> {
    let fat32 = opts.fat == 32;
    let reserved: usize = if fat32 { 32 } else { 1 };
    let clusters: usize = if fat32 { 66000 } else { 5000 };
    let ent_bytes: usize = if fat32 { 4 } else { 2 };
    let fat_sz = ((clusters + 2) * ent_bytes).div_ceil(BPS);
    let root_entries: usize = if fat32 { 0 } else { 512 };
    let root_dir_sectors = (root_entries * 32) / BPS;
    let tot_sec = reserved + 2 * fat_sz + root_dir_sectors + clusters;
    let part_start: usize = if opts.partitioned { 8 } else { 0 };
    let base = part_start * BPS;
    let fat_off = base + reserved * BPS;
    let root_off = fat_off + 2 * fat_sz * BPS;
    let data_off = root_off + root_dir_sectors * BPS;
    let eoc: u32 = if fat32 { 0x0fff_ffff } else { 0xffff };
    let mut b = Builder {
        fat32,
        img: vec![0u8; (part_start + tot_sec) * BPS],
        fat_off,
        root_off,
        data_off,
        eoc,
        next_cluster: 2,
        tilde: 1,
    };
    b.fat_set(0, if fat32 { 0x0fff_fff8 } else { 0xfff8 });
    b.fat_set(1, eoc);
    if fat32 {
        let root_chain = b.alloc(BPS, false);
        b.write_dir(&opts.tree, -1, 0, Place::Chain(root_chain));
    } else {
        b.write_dir(&opts.tree, -1, 0, Place::Root);
    }
    // Boot sector.
    let mut img = b.img;
    let bs = &mut img[base..base + BPS];
    bs[0] = 0xeb;
    bs[1] = 0x58;
    bs[2] = 0x90;
    write_latin1(bs, "MSWIN4.1", 3);
    put_u16le(bs, BPS as u16, 11);
    bs[13] = 1;
    put_u16le(bs, reserved as u16, 14);
    bs[16] = 2;
    put_u16le(bs, root_entries as u16, 17);
    put_u16le(bs, if tot_sec < 0x10000 { tot_sec as u16 } else { 0 }, 19);
    bs[21] = 0xf8;
    put_u16le(bs, if fat32 { 0 } else { fat_sz as u16 }, 22);
    put_u32le(bs, part_start as u32, 28);
    put_u32le(bs, if tot_sec >= 0x10000 { tot_sec as u32 } else { 0 }, 32);
    if fat32 {
        put_u32le(bs, fat_sz as u32, 36);
        put_u32le(bs, 2, 44);
    }
    bs[510] = 0x55;
    bs[511] = 0xaa;
    if opts.partitioned {
        let e = 0x1be;
        img[e + 4] = if fat32 { 0x0c } else { 0x06 };
        put_u32le(&mut img, part_start as u32, e + 8);
        put_u32le(&mut img, tot_sec as u32, e + 12);
        img[510] = 0x55;
        img[511] = 0xaa;
    }
    img
}

pub fn pattern(n: usize, seed: u32) -> Vec<u8> {
    let mut b = vec![0u8; n];
    let mut s = seed;
    for slot in b.iter_mut() {
        // Below 2^53 in JavaScript, so the 32 bits kept are these.
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        *slot = (s >> 24) as u8;
    }
    b
}

/// `makeEmptyFat32Image`'s options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmptyFat32 {
    pub partitioned: bool,
    pub clusters: u32,
    pub sectors_per_cluster: u8,
}

impl Default for EmptyFat32 {
    fn default() -> Self {
        EmptyFat32 { partitioned: false, clusters: 66000, sectors_per_cluster: 1 }
    }
}

/// Creates an empty FAT32 volume file, like Dolphin's own sd.raw (partitionless) or an MBR
/// image with one FAT32 partition: 512-byte sectors, `sectors_per_cluster`, two FATs and FSInfo.
/// The file is extended with truncate, so only the metadata is actually written.
pub fn make_empty_fat32_image(file: impl AsRef<Path>, opts: EmptyFat32) -> Result<()> {
    let file = file.as_ref();
    let clusters = opts.clusters as u64;
    let spc = opts.sectors_per_cluster;
    let reserved: u64 = 32;
    let bps = BPS as u64;
    let fat_sz = ((clusters + 2) * 4).div_ceil(bps);
    let tot_sec = reserved + 2 * fat_sz + clusters * spc as u64;
    let part_start: u64 = if opts.partitioned { 2048 } else { 0 };
    let base = part_start * bps;
    let fh = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(file)
        .map_err(|e| Error::io_path(&e, "open", file))?;
    let write = |buf: &[u8], position: u64| -> Result<()> {
        let mut done = 0;
        while done < buf.len() {
            done += write_at(&fh, &buf[done..], position + done as u64).map_err(|e| Error::io_call(&e, "write"))?;
        }
        Ok(())
    };
    fh.set_len((part_start + tot_sec) * bps).map_err(|e| Error::io_call(&e, "ftruncate"))?;
    let mut bs = vec![0u8; BPS];
    bs[0] = 0xeb;
    bs[1] = 0x58;
    bs[2] = 0x90;
    write_latin1(&mut bs, "MSWIN4.1", 3);
    put_u16le(&mut bs, BPS as u16, 11);
    bs[13] = spc;
    put_u16le(&mut bs, reserved as u16, 14);
    bs[16] = 2;
    bs[21] = 0xf8;
    put_u32le(&mut bs, part_start as u32, 28);
    put_u32le(&mut bs, tot_sec as u32, 32);
    put_u32le(&mut bs, fat_sz as u32, 36);
    put_u32le(&mut bs, 2, 44); // root cluster
    put_u16le(&mut bs, 1, 48); // FSInfo sector
    put_u16le(&mut bs, 6, 50); // backup boot sector
    bs[66] = 0x29;
    write_latin1(&mut bs, "NO NAME    FAT32   ", 71);
    bs[510] = 0x55;
    bs[511] = 0xaa;
    write(&bs, base)?;
    write(&bs, base + 6 * bps)?;
    let mut info = vec![0u8; BPS];
    write_latin1(&mut info, "RRaA", 0);
    write_latin1(&mut info, "rrAa", 0x1e4);
    put_u32le(&mut info, (clusters as u32).wrapping_sub(1), 0x1e8); // the root directory uses one cluster
    put_u32le(&mut info, 3, 0x1ec);
    info[510] = 0x55;
    info[511] = 0xaa;
    write(&info, base + bps)?;
    let mut fat = [0u8; 12];
    put_u32le(&mut fat, 0x0fff_fff8, 0);
    put_u32le(&mut fat, 0x0fff_ffff, 4);
    put_u32le(&mut fat, 0x0fff_ffff, 8); // root directory
    for k in 0..2 {
        write(&fat, base + (reserved + k * fat_sz) * bps)?;
    }
    if opts.partitioned {
        let mut mbr = vec![0u8; BPS];
        mbr[0x1be + 4] = 0x0c;
        put_u32le(&mut mbr, part_start as u32, 0x1be + 8);
        put_u32le(&mut mbr, tot_sec as u32, 0x1be + 12);
        mbr[510] = 0x55;
        mbr[511] = 0xaa;
        write(&mbr, 0)?;
    }
    Ok(())
}
