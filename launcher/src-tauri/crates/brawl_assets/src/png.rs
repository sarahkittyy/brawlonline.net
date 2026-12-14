//! Minimal PNG encoder/decoder for RGBA8 images (Node's zlib deflate + CRC32, see deflate.rs).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Read;
use std::sync::OnceLock;

use crate::deflate::deflate_sync_level9;
use crate::js::{byte, latin1_slice, put_u32be, read_u32be, subarray, Error, Result};

fn crc_table() -> &'static [u32; 256] {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, slot) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb88320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    })
}

pub fn crc32(data: &[u8], crc: u32) -> u32 {
    let table = crc_table();
    let mut c = crc ^ 0xffffffff;
    for &b in data {
        c = table[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
    }
    c ^ 0xffffffff
}

fn chunk(kind: &str, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 12 + body.len()];
    put_u32be(&mut out, body.len() as u32, 0);
    out[4..8].copy_from_slice(kind.as_bytes());
    out[8..8 + body.len()].copy_from_slice(body);
    let crc = crc32(&out[4..8 + body.len()], 0);
    put_u32be(&mut out, crc, 8 + body.len());
    out
}

pub const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/// Encodes a non-premultiplied RGBA8 image as a PNG (colour type 6, 8 bits per channel).
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = width as u64 * height as u64 * 4;
    if rgba.len() as u64 != expected {
        return Err(Error::new(format!("encodePng: expected {} bytes, got {}", expected, rgba.len())));
    }
    let mut ihdr = [0u8; 13];
    put_u32be(&mut ihdr, width, 0);
    put_u32be(&mut ihdr, height, 4);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    let stride = width as usize * 4;
    let mut raw = vec![0u8; (stride + 1) * height as usize];
    for y in 0..height as usize {
        // filter: none
        raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)].copy_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }
    let idat = deflate_sync_level9(&raw);
    let mut out = PNG_SIGNATURE.to_vec();
    out.extend(chunk("IHDR", &ihdr));
    out.extend(chunk("IDAT", &idat));
    out.extend(chunk("IEND", &[]));
    Ok(out)
}

pub struct DecodedPng {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decodes PNGs written by encode_png (8-bit RGBA, non-interlaced, any filter). Used by tests and by tooling that
/// re-reads cached assets; not a general-purpose decoder.
pub fn decode_png(png: &[u8]) -> Result<DecodedPng> {
    if subarray(png, 0, 8) != PNG_SIGNATURE {
        return Err(Error::new("Not a PNG"));
    }
    let mut off: i64 = 8;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut idat: Vec<u8> = Vec::new();
    while off < png.len() as i64 {
        let len = read_u32be(png, off)? as i64;
        let kind = latin1_slice(png, off + 4, off + 8);
        let body = subarray(png, off + 8, off + 8 + len);
        let crc = read_u32be(png, off + 8 + len)?;
        if crc32(subarray(png, off + 4, off + 8 + len), 0) != crc {
            return Err(Error::new(format!("PNG: bad CRC in {kind}")));
        }
        if kind == "IHDR" {
            width = read_u32be(body, 0)?;
            height = read_u32be(body, 4)?;
            if byte(body, 8) != Some(8) || byte(body, 9) != Some(6) || byte(body, 12) != Some(0) {
                return Err(Error::new("PNG: only 8-bit non-interlaced RGBA is supported"));
            }
        } else if kind == "IDAT" {
            idat.extend_from_slice(body);
        } else if kind == "IEND" {
            break;
        }
        off += 12 + len;
    }
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&idat[..])
        .read_to_end(&mut raw)
        .map_err(|e| Error::new(e.to_string()))?;
    let stride = width as usize * 4;
    // A size past what there is memory for is an error (a `RangeError` in the original), not the end of the process.
    let size = stride.checked_mul(height as usize).ok_or_else(|| Error::range("Array buffer allocation failed"))?;
    let mut out = crate::js::alloc_zeroed(size)?;
    for y in 0..height as usize {
        let f = raw.get(y * (stride + 1)).copied();
        for x in 0..stride {
            let a = if x >= 4 { out[y * stride + x - 4] as i32 } else { 0 };
            let b = if y > 0 { out[(y - 1) * stride + x] as i32 } else { 0 };
            let c = if x >= 4 && y > 0 { out[(y - 1) * stride + x - 4] as i32 } else { 0 };
            // A byte past the end of the data is `undefined`: with or without a filter the pixel is 0.
            let Some(v) = raw.get(y * (stride + 1) + 1 + x).copied() else {
                continue;
            };
            let mut v = v as i32;
            match f {
                Some(1) => v += a,
                Some(2) => v += b,
                Some(3) => v += (a + b) >> 1,
                Some(4) => {
                    let p = a + b - c;
                    let pa = (p - a).abs();
                    let pb = (p - b).abs();
                    let pc = (p - c).abs();
                    v += if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    };
                }
                _ => {}
            }
            out[y * stride + x] = (v & 0xff) as u8;
        }
    }
    Ok(DecodedPng { width, height, rgba: out })
}
