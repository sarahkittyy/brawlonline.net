//! GameCube/Wii GX texture decoding to RGBA8 (non-premultiplied, row-major, top-left origin).
//!
//! Block layouts and colour expansion ported from BrawlLib (BrawlCrate, GPL-3.0):
//!   BrawlLib/Wii/Textures/{I4,I8,IA4,IA8,RGB565,RGB5A3,RGBA8,CI4,CI8,CMPR,TextureConverter}.cs
//!   https://github.com/soopercool101/BrawlCrate
//! Cross-checked against Dolphin's TextureDecoder (GPL-2.0-or-later) and
//! https://wiki.tockdom.com/wiki/Image_Formats.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::js::{Error, Result};

/// `GxFormat`'s members.
pub mod gx_format {
    pub const I4: u32 = 0;
    pub const I8: u32 = 1;
    pub const IA4: u32 = 2;
    pub const IA8: u32 = 3;
    pub const RGB565: u32 = 4;
    pub const RGB5A3: u32 = 5;
    pub const RGBA8: u32 = 6;
    pub const C4: u32 = 8;
    pub const C8: u32 = 9;
    pub const C14X2: u32 = 10;
    pub const CMPR: u32 = 14;
}

/// `PaletteFormat`'s members.
pub mod palette_format {
    pub const IA8: u32 = 0;
    pub const RGB565: u32 = 1;
    pub const RGB5A3: u32 = 2;
}

/// `GX_FORMAT_NAMES[format]`.
pub fn gx_format_name(format: u32) -> Option<&'static str> {
    Some(match format {
        0 => "I4",
        1 => "I8",
        2 => "IA4",
        3 => "IA8",
        4 => "RGB565",
        5 => "RGB5A3",
        6 => "RGBA8",
        8 => "C4",
        9 => "C8",
        10 => "C14X2",
        14 => "CMPR",
        _ => return None,
    })
}

/// `GX_FORMAT_NAMES[format] ?? `fmt${format}``.
pub fn gx_format_name_or_fmt(format: u32) -> String {
    match gx_format_name(format) {
        Some(n) => n.to_string(),
        None => format!("fmt{format}"),
    }
}

struct BlockInfo {
    bw: usize,
    bh: usize,
    bytes: usize,
}

fn block_info(format: u32) -> Option<BlockInfo> {
    let (bw, bh, bytes) = match format {
        gx_format::I4 => (8, 8, 32),
        gx_format::I8 => (8, 4, 32),
        gx_format::IA4 => (8, 4, 32),
        gx_format::IA8 => (4, 4, 32),
        gx_format::RGB565 => (4, 4, 32),
        gx_format::RGB5A3 => (4, 4, 32),
        gx_format::RGBA8 => (4, 4, 64),
        gx_format::C4 => (8, 8, 32),
        gx_format::C8 => (8, 4, 32),
        gx_format::C14X2 => (4, 4, 32),
        gx_format::CMPR => (8, 8, 32),
        _ => return None,
    };
    Some(BlockInfo { bw, bh, bytes })
}

pub fn is_paletted(format: u32) -> bool {
    format == gx_format::C4 || format == gx_format::C8 || format == gx_format::C14X2
}

/// Byte size of one mip level of the given format.
pub fn gx_image_size(format: u32, width: usize, height: usize) -> Result<usize> {
    let Some(b) = block_info(format) else {
        return Err(Error::new(format!("Unsupported GX texture format {format}")));
    };
    Ok(width.div_ceil(b.bw) * height.div_ceil(b.bh) * b.bytes)
}

// The results go into a Uint8Array, which keeps the low byte.
fn c3(v: u32) -> u8 {
    ((v << 5) | (v << 2) | (v >> 1)) as u8
}
fn c4(v: u32) -> u8 {
    ((v << 4) | v) as u8
}
fn c5(v: u32) -> u8 {
    ((v << 3) | (v >> 2)) as u8
}
fn c6(v: u32) -> u8 {
    ((v << 2) | (v >> 4)) as u8
}

fn put(out: &mut [u8], i: usize, r: u8, g: u8, b: u8, a: u8) {
    out[i] = r;
    out[i + 1] = g;
    out[i + 2] = b;
    out[i + 3] = a;
}

fn rgb565(out: &mut [u8], i: usize, v: u32) {
    put(out, i, c5((v >> 11) & 0x1f), c6((v >> 5) & 0x3f), c5(v & 0x1f), 255);
}

fn rgb5a3(out: &mut [u8], i: usize, v: u32) {
    if v & 0x8000 != 0 {
        put(out, i, c5((v >> 10) & 0x1f), c5((v >> 5) & 0x1f), c5(v & 0x1f), 255);
    } else {
        put(out, i, c4((v >> 8) & 0x0f), c4((v >> 4) & 0x0f), c4(v & 0x0f), c3((v >> 12) & 0x07));
    }
}

fn ia8(out: &mut [u8], i: usize, v: u32) {
    let a = (v >> 8) as u8;
    let l = (v & 0xff) as u8;
    put(out, i, l, l, l, a);
}

/// Decodes a palette (PLT0 data) into RGBA8 entries.
pub fn decode_palette(data: &[u8], format: u32, count: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; count * 4];
    // Entries past the end of the data read `undefined`, which is 0 in `(a << 8) | b`.
    let at = |i: usize| data.get(i).copied().unwrap_or(0) as u32;
    for n in 0..count {
        let v = (at(n * 2) << 8) | at(n * 2 + 1);
        if format == palette_format::IA8 {
            ia8(&mut out, n * 4, v);
        } else if format == palette_format::RGB565 {
            rgb565(&mut out, n * 4, v);
        } else if format == palette_format::RGB5A3 {
            rgb5a3(&mut out, n * 4, v);
        } else {
            return Err(Error::new(format!("Unsupported palette format {format}")));
        }
    }
    Ok(out)
}

/// Decodes one GX image (a single mip level) to RGBA8. `palette` (RGBA8 entries from decode_palette) is required
/// for C4/C8/C14X2.
pub fn decode_gx(format: u32, data: &[u8], width: usize, height: usize, palette: Option<&[u8]>) -> Result<Vec<u8>> {
    let Some(info) = block_info(format) else {
        return Err(Error::new(format!("Unsupported GX texture format {format}")));
    };
    let need = gx_image_size(format, width, height)?;
    let name = gx_format_name(format).unwrap_or("undefined");
    if data.len() < need {
        return Err(Error::new(format!("GX {name} {width}x{height}: need {need} bytes, have {}", data.len())));
    }
    if is_paletted(format) && palette.is_none() {
        return Err(Error::new(format!("GX {name} requires a palette")));
    }
    let mut out = vec![0u8; width * height * 4];
    let bx = width.div_ceil(info.bw);
    let by = height.div_ceil(info.bh);
    let mut px = vec![0u8; info.bw * info.bh * 4]; // decoded block, row-major
    let mut src = 0usize;
    for y0 in 0..by {
        for x0 in 0..bx {
            decode_block(format, data, src, &mut px, palette);
            src += info.bytes;
            for y in 0..info.bh {
                let iy = y0 * info.bh + y;
                if iy >= height {
                    break;
                }
                for x in 0..info.bw {
                    let ix = x0 * info.bw + x;
                    if ix >= width {
                        break;
                    }
                    let s = (y * info.bw + x) * 4;
                    let d = (iy * width + ix) * 4;
                    out[d..d + 4].copy_from_slice(&px[s..s + 4]);
                }
            }
        }
    }
    Ok(out)
}

fn pal_lookup(px: &mut [u8], i: usize, palette: &[u8], idx: usize) {
    let p = idx * 4;
    if p + 3 >= palette.len() {
        put(px, i, 0, 0, 0, 0);
        return;
    }
    put(px, i, palette[p], palette[p + 1], palette[p + 2], palette[p + 3]);
}

fn decode_block(format: u32, d: &[u8], s: usize, px: &mut [u8], palette: Option<&[u8]>) {
    let be16 = |n: usize| ((d[s + n * 2] as u32) << 8) | d[s + n * 2 + 1] as u32;
    match format {
        gx_format::I4 => {
            for n in 0..32 {
                let b = d[s + n] as u32;
                let hi = c4(b >> 4);
                let lo = c4(b & 0x0f);
                put(px, n * 8, hi, hi, hi, hi);
                put(px, n * 8 + 4, lo, lo, lo, lo);
            }
        }
        gx_format::I8 => {
            for n in 0..32 {
                let v = d[s + n];
                put(px, n * 4, v, v, v, v);
            }
        }
        gx_format::IA4 => {
            for n in 0..32 {
                let b = d[s + n] as u32;
                let l = c4(b & 0x0f);
                put(px, n * 4, l, l, l, c4(b >> 4));
            }
        }
        gx_format::IA8 => {
            for n in 0..16 {
                ia8(px, n * 4, be16(n));
            }
        }
        gx_format::RGB565 => {
            for n in 0..16 {
                rgb565(px, n * 4, be16(n));
            }
        }
        gx_format::RGB5A3 => {
            for n in 0..16 {
                rgb5a3(px, n * 4, be16(n));
            }
        }
        gx_format::RGBA8 => {
            // 32 bytes of AR pairs followed by 32 bytes of GB pairs.
            for n in 0..16 {
                put(px, n * 4, d[s + n * 2 + 1], d[s + 32 + n * 2], d[s + 32 + n * 2 + 1], d[s + n * 2]);
            }
        }
        gx_format::C4 => {
            let palette = palette.expect("checked by decode_gx");
            for n in 0..32 {
                let b = d[s + n] as usize;
                pal_lookup(px, n * 8, palette, b >> 4);
                pal_lookup(px, n * 8 + 4, palette, b & 0x0f);
            }
        }
        gx_format::C8 => {
            let palette = palette.expect("checked by decode_gx");
            for n in 0..32 {
                pal_lookup(px, n * 4, palette, d[s + n] as usize);
            }
        }
        gx_format::C14X2 => {
            let palette = palette.expect("checked by decode_gx");
            for n in 0..16 {
                pal_lookup(px, n * 4, palette, (be16(n) & 0x3fff) as usize);
            }
        }
        gx_format::CMPR => {
            // Four DXT1 sub-blocks (top-left, top-right, bottom-left, bottom-right) with big-endian colours and
            // 2-bit indices packed MSB-first per row.
            for sub in 0..4 {
                decode_dxt1(d, s + sub * 8, px, (sub & 1) * 4, (sub >> 1) * 4);
            }
        }
        _ => unreachable!("decode_gx checked the format"),
    }
}

fn decode_dxt1(d: &[u8], s: usize, px: &mut [u8], ox: usize, oy: usize) {
    let mut pal = [0u8; 16];
    let v0 = ((d[s] as u32) << 8) | d[s + 1] as u32;
    let v1 = ((d[s + 2] as u32) << 8) | d[s + 3] as u32;
    rgb565(&mut pal, 0, v0);
    rgb565(&mut pal, 4, v1);
    if v0 > v1 {
        for ch in 0..3 {
            pal[8 + ch] = ((2 * pal[ch] as u32 + pal[4 + ch] as u32) / 3) as u8;
            pal[12 + ch] = ((pal[ch] as u32 + 2 * pal[4 + ch] as u32) / 3) as u8;
        }
        pal[11] = 255;
        pal[15] = 255;
    } else {
        for ch in 0..3 {
            pal[8 + ch] = ((pal[ch] as u32 + pal[4 + ch] as u32) >> 1) as u8;
            pal[12 + ch] = 0;
        }
        pal[11] = 255;
        pal[15] = 0;
    }
    for y in 0..4 {
        let row = d[s + 4 + y] as usize;
        for x in 0..4 {
            let idx = (row >> (6 - x * 2)) & 3;
            let o = ((oy + y) * 8 + ox + x) * 4;
            px[o..o + 4].copy_from_slice(&pal[idx * 4..idx * 4 + 4]);
        }
    }
}
