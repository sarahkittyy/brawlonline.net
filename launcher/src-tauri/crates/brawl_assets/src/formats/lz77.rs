//! Nintendo LZ77 (type 0x10) / extended LZ77 (type 0x11) and run-length (type 0x30) codecs.
//!
//! Decompression logic ported from BrawlLib (BrawlCrate, GPL-3.0):
//!   BrawlLib/Wii/Compression/LZ77.cs, RunLength.cs, CompressionHeader.cs
//!   https://github.com/soopercool101/BrawlCrate
//! The compressors here are simple greedy encoders used for tests and tooling; they produce
//! streams any standard decoder accepts.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js::{alloc_zeroed, byte0, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompressionKind {
    Lz77,
    Lz77Ext,
    Rle,
}

impl CompressionKind {
    /// The kind's name: "lz77", "lz77ext" or "rle".
    pub fn name(self) -> &'static str {
        match self {
            CompressionKind::Lz77 => "lz77",
            CompressionKind::Lz77Ext => "lz77ext",
            CompressionKind::Rle => "rle",
        }
    }
}

struct Header {
    kind: CompressionKind,
    size: u32,
    data_offset: usize,
}

fn read_header(src: &[u8]) -> Option<Header> {
    if src.len() < 4 {
        return None;
    }
    let kind = match src[0] {
        0x10 => CompressionKind::Lz77,
        0x11 => CompressionKind::Lz77Ext,
        0x30 => CompressionKind::Rle,
        _ => return None,
    };
    let mut size = src[1] as u32 | (src[2] as u32) << 8 | (src[3] as u32) << 16;
    let mut data_offset = 4;
    if size == 0 {
        if src.len() < 8 {
            return None;
        }
        size = u32::from_le_bytes([src[4], src[5], src[6], src[7]]);
        data_offset = 8;
    }
    Some(Header { kind, size, data_offset })
}

/// Returns the compression type if the buffer starts with a plausible Nintendo compression header.
pub fn detect_compression(src: &[u8]) -> Option<CompressionKind> {
    let h = read_header(src)?;
    // Sanity: compressed payloads are never larger than ~9/8 of the output plus header,
    // and outputs are bounded. Reject absurd sizes to avoid false positives on raw data.
    if h.size == 0 || h.size > 512 * 1024 * 1024 {
        return None;
    }
    if h.kind == CompressionKind::Rle {
        return if src.len() - h.data_offset >= 2 { Some(h.kind) } else { None };
    }
    if src.len() - h.data_offset < 2 {
        return None;
    }
    // The first flag byte's top bit must be 0 (nothing to copy back from yet).
    if src[h.data_offset] & 0x80 != 0 {
        return None;
    }
    Some(h.kind)
}

/// Decompresses a Nintendo LZ77/LZ77ext/RLE stream (with its 4 or 8 byte header).
pub fn decompress(src: &[u8]) -> Result<Vec<u8>> {
    let Some(h) = read_header(src) else {
        return Err(Error::new("Not a supported Nintendo compressed stream"));
    };
    if h.kind == CompressionKind::Rle {
        return expand_rle(src, h.data_offset, h.size as usize);
    }
    expand_lz(src, h.data_offset, h.size as usize, h.kind == CompressionKind::Lz77Ext)
}

fn expand_lz(src: &[u8], start: usize, size: usize, ext: bool) -> Result<Vec<u8>> {
    let mut dst = alloc_zeroed(size)?;
    let mut s = start;
    let mut d = 0usize;
    let eof = || Error::new("LZ77: unexpected end of input");
    // A byte read past the end inside a bit operation is `undefined`, which is 0 there.
    let at = |i: usize| byte0(src, i as i64);
    while d < size {
        if s >= src.len() {
            return Err(eof());
        }
        let flags = src[s];
        s += 1;
        let mut bit = 7i32;
        while bit >= 0 && d < size {
            if flags & (1 << bit) == 0 {
                if s >= src.len() {
                    return Err(eof());
                }
                dst[d] = src[s];
                d += 1;
                s += 1;
                bit -= 1;
                continue;
            }
            if s + 1 >= src.len() {
                return Err(eof());
            }
            let len: usize;
            let b0 = src[s] as u32;
            if !ext {
                len = (b0 >> 4) as usize + 3;
            } else {
                let ind = b0 >> 4;
                if ind == 0 {
                    len = ((((at(s) & 0x0f) << 4) | (at(s + 1) >> 4)) + 0x11) as usize;
                    s += 1;
                } else if ind == 1 {
                    len = ((((at(s) & 0x0f) << 12) | (at(s + 1) << 4) | (at(s + 2) >> 4)) + 0x111) as usize;
                    s += 2;
                } else {
                    len = ind as usize + 1;
                }
            }
            let disp = ((((at(s) & 0x0f) << 8) | at(s + 1)) + 1) as usize;
            s += 2;
            if disp > d {
                return Err(Error::new("LZ77: back-reference before start of output"));
            }
            let mut i = 0;
            while i < len && d < size {
                dst[d] = dst[d - disp];
                i += 1;
                d += 1;
            }
            bit -= 1;
        }
    }
    Ok(dst)
}

fn expand_rle(src: &[u8], start: usize, size: usize) -> Result<Vec<u8>> {
    let mut dst = alloc_zeroed(size)?;
    let mut s = start;
    let mut d = 0usize;
    // Past the end of the input every read is `undefined`: a flag of 0 and bytes of 0.
    let at = |i: usize| byte0(src, i as i64);
    while d < size {
        let flag = at(s);
        s += 1;
        if flag & 0x80 != 0 {
            let len = (flag & 0x7f) as usize + 3;
            let v = at(s) as u8;
            s += 1;
            let mut i = 0;
            while i < len && d < size {
                dst[d] = v;
                d += 1;
                i += 1;
            }
        } else {
            let len = (flag & 0x7f) as usize + 1;
            let mut i = 0;
            while i < len && d < size {
                dst[d] = at(s) as u8;
                d += 1;
                s += 1;
                i += 1;
            }
        }
    }
    Ok(dst)
}

/// How far back a match may start.
const WINDOW: usize = 0x1000;
const NONE: u32 = u32::MAX;

/// The places of the window whose next three bytes are alike (by a hash), the nearest first.
struct Places {
    /// By hash: the last place.
    last: Vec<u32>,
    /// By place in the window: the one before it of the same hash.
    before: Vec<u32>,
}

impl Places {
    fn new() -> Places {
        Places { last: vec![NONE; 1 << 15], before: vec![NONE; WINDOW] }
    }

    fn hash(data: &[u8], at: usize) -> usize {
        let v = u32::from(data[at]) | u32::from(data[at + 1]) << 8 | u32::from(data[at + 2]) << 16;
        (v.wrapping_mul(0x9E37_79B1) >> 17) as usize
    }

    fn add(&mut self, data: &[u8], at: usize) {
        if at + 3 <= data.len() {
            let h = Places::hash(data, at);
            self.before[at % WINDOW] = self.last[h];
            self.last[h] = at as u32;
        }
    }

    /// The longest match of three bytes or more for `pos` (of those, the nearest): its length and distance.
    fn longest(&self, data: &[u8], pos: usize, max_len: usize) -> Option<(usize, usize)> {
        let max_len = max_len.min(data.len() - pos);
        if max_len < 3 {
            return None;
        }
        let here = &data[pos..pos + max_len];
        let mut best: Option<(usize, usize)> = None;
        let mut len = 2;
        let mut cand = self.last[Places::hash(data, pos)];
        while cand != NONE && pos - cand as usize <= WINDOW {
            let c = cand as usize;
            // (Longer than the best only if it has the byte after it too.)
            if data[c + len] == here[len] {
                let l = here.iter().zip(&data[c..]).take_while(|(a, b)| a == b).count();
                if l > len {
                    len = l;
                    best = Some((l, pos - c));
                    if l == max_len {
                        break;
                    }
                }
            }
            let next = self.before[c % WINDOW];
            // (A place that left the window was written over by a later one.)
            if next == NONE || next >= cand {
                break;
            }
            cand = next;
        }
        best
    }
}

/// Greedy LZ77 compressor (type 0x10, or 0x11 when `extended`).
pub fn compress_lz77(data: &[u8], extended: bool) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let size = data.len();
    let tag = if extended { 0x11 } else { 0x10 };
    if size <= 0xffffff && size > 0 {
        out.extend_from_slice(&[tag, size as u8, (size >> 8) as u8, (size >> 16) as u8]);
    } else {
        // `size >> 8` and `size >> 16` work on the low 32 bits; `size >>> 24` too.
        let s32 = size as u32;
        out.extend_from_slice(&[tag, 0, 0, 0, s32 as u8, (s32 >> 8) as u8, (s32 >> 16) as u8, (s32 >> 24) as u8]);
    }
    let max_len = if extended { 0x10110 } else { 18 };
    let mut places = Places::new();
    let mut pos = 0usize;
    while pos < size {
        let flag_index = out.len();
        out.push(0);
        let mut flags = 0u8;
        let mut bit = 7i32;
        while bit >= 0 && pos < size {
            let from = pos;
            if let Some((best_len, best_disp)) = places.longest(data, pos, max_len) {
                flags |= 1 << bit;
                let disp = best_disp - 1;
                if !extended {
                    out.extend_from_slice(&[(((best_len - 3) << 4) | (disp >> 8)) as u8, disp as u8]);
                } else if best_len <= 0x10 {
                    out.extend_from_slice(&[(((best_len - 1) << 4) | (disp >> 8)) as u8, disp as u8]);
                } else if best_len <= 0x110 {
                    let l = best_len - 0x11;
                    out.extend_from_slice(&[(l >> 4) as u8, (((l & 0x0f) << 4) | (disp >> 8)) as u8, disp as u8]);
                } else {
                    let l = best_len - 0x111;
                    out.extend_from_slice(&[
                        (0x10 | (l >> 12)) as u8,
                        (l >> 4) as u8,
                        (((l & 0x0f) << 4) | (disp >> 8)) as u8,
                        disp as u8,
                    ]);
                }
                pos += best_len;
            } else {
                out.push(data[pos]);
                pos += 1;
            }
            (from..pos).for_each(|at| places.add(data, at));
            bit -= 1;
        }
        out[flag_index] = flags;
    }
    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}
