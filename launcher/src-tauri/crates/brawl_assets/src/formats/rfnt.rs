//! NW4R bitmap fonts (RFNT / .brfnt): FINF, TGLP (glyph sheets), CWDH (widths), CMAP (character map).
//!
//! BrawlLib only stubs this format, so the layout follows the NintendoWare for Revolution font format as documented
//! on https://wiki.tockdom.com/wiki/BRFNT_(File_Format) and implemented in BrawlLib's sibling projects; the block
//! walk below does not depend on the FINF pointers, which point 8 bytes into each block.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::IndexMap;

use super::gx::{decode_gx, gx_format_name_or_fmt};
use crate::js::{
    align, byte, copy_into, latin1_slice, put_u16be, put_u32be, read_i8, read_u16be, read_u32be, write_latin1, Error,
    Result,
};

/// `FontEncoding`'s members.
pub mod font_encoding {
    pub const UTF8: u32 = 0;
    pub const UTF16: u32 = 1;
    pub const SJIS: u32 = 2;
    pub const CP1252: u32 = 3;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CharWidth {
    pub left: i32,
    pub glyph_width: i32,
    pub char_width: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RfntFont {
    pub magic: String,
    pub version: u32,
    pub font_type: u32,
    pub line_feed: i32,
    pub alter_char_index: u32,
    pub default_width: CharWidth,
    pub encoding: u32,
    /// FINF height/width/ascent (0 when the file predates version 1.04).
    pub height: u32,
    pub width: u32,
    pub ascent: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    pub baseline: i32,
    pub max_char_width: u32,
    pub sheet_format: u32,
    pub sheet_format_name: String,
    pub sheet_count: u32,
    /// Cells per row / rows per sheet.
    pub sheet_row: u32,
    pub sheet_line: u32,
    pub sheet_width: u32,
    pub sheet_height: u32,
    /// Raw GX data of each sheet.
    pub sheets: Vec<Vec<u8>>,
    /// Glyph index -> widths.
    pub widths: IndexMap<u32, CharWidth>,
    /// Character code (in the font's encoding) -> glyph index.
    pub code_to_glyph: IndexMap<u32, u32>,
}

pub fn is_rfnt(buf: &[u8]) -> bool {
    if buf.len() < 0x10 {
        return false;
    }
    let m = &buf[0..4];
    (m == b"RFNT" || m == b"RFNA" || m == b"RFNU") && buf[4] == 0xfe && buf[5] == 0xff
}

/// `buf[off]` where a read right after it throws when `off` is past the end; past the end by itself
/// (a FINF cut short as the file's last bytes) it was `undefined`, here 0.
fn b(buf: &[u8], off: i64) -> u32 {
    byte(buf, off).unwrap_or(0) as u32
}

pub fn parse_rfnt(buf: &[u8]) -> Result<RfntFont> {
    if !is_rfnt(buf) {
        return Err(Error::new("Not an RFNT font"));
    }
    let magic = latin1_slice(buf, 0, 4);
    let version = read_u16be(buf, 6)? as u32;
    let header_size = read_u16be(buf, 0x0c)? as i64;
    let num_blocks = read_u16be(buf, 0x0e)?;
    let mut off = header_size;
    let mut finf: i64 = -1;
    let mut tglp: i64 = -1;
    let mut cwdhs: Vec<i64> = Vec::new();
    let mut cmaps: Vec<i64> = Vec::new();
    let mut i = 0;
    while i < num_blocks && off + 8 <= buf.len() as i64 {
        let tag = latin1_slice(buf, off, off + 4);
        let size = read_u32be(buf, off + 4)? as i64;
        match tag.as_str() {
            "FINF" => finf = off,
            "TGLP" => tglp = off,
            "CWDH" => cwdhs.push(off),
            "CMAP" => cmaps.push(off),
            _ => {}
        }
        if size <= 0 {
            break;
        }
        off += size;
        i += 1;
    }
    if finf < 0 || tglp < 0 {
        return Err(Error::new("RFNT: missing FINF or TGLP block"));
    }
    let finf_size = read_u32be(buf, finf + 4)?;
    let font_type = b(buf, finf + 8);
    let line_feed = read_i8(buf, finf + 9)? as i32;
    let alter_char_index = read_u16be(buf, finf + 0x0a)? as u32;
    let default_width = CharWidth {
        left: read_i8(buf, finf + 0x0c)? as i32,
        glyph_width: b(buf, finf + 0x0d) as i32,
        char_width: read_i8(buf, finf + 0x0e)? as i32,
    };
    let encoding = b(buf, finf + 0x0f);
    let height = if finf_size >= 0x20 { b(buf, finf + 0x1c) } else { 0 };
    let width = if finf_size >= 0x20 { b(buf, finf + 0x1d) } else { 0 };
    let ascent = if finf_size >= 0x20 { b(buf, finf + 0x1e) } else { 0 };
    let cell_width = b(buf, tglp + 8);
    let cell_height = b(buf, tglp + 9);
    let baseline = read_i8(buf, tglp + 0x0a)? as i32;
    let max_char_width = b(buf, tglp + 0x0b);
    let sheet_format = (read_u16be(buf, tglp + 0x12)? & 0x7fff) as u32;
    let sheet_count = read_u16be(buf, tglp + 0x10)? as u32;
    let sheet_row = read_u16be(buf, tglp + 0x14)? as u32;
    let sheet_line = read_u16be(buf, tglp + 0x16)? as u32;
    let sheet_width = read_u16be(buf, tglp + 0x18)? as u32;
    let sheet_height = read_u16be(buf, tglp + 0x1a)? as u32;
    let mut font = RfntFont {
        magic,
        version,
        font_type,
        line_feed,
        alter_char_index,
        default_width,
        encoding,
        height,
        width,
        ascent,
        cell_width,
        cell_height,
        baseline,
        max_char_width,
        sheet_format,
        sheet_format_name: gx_format_name_or_fmt(sheet_format),
        sheet_count,
        sheet_row,
        sheet_line,
        sheet_width,
        sheet_height,
        sheets: Vec::new(),
        widths: IndexMap::new(),
        code_to_glyph: IndexMap::new(),
    };
    let sheet_size = read_u32be(buf, tglp + 0x0c)? as i64;
    let sheet_off = read_u32be(buf, tglp + 0x1c)? as i64;
    for i in 0..font.sheet_count as i64 {
        let s = sheet_off + i * sheet_size;
        if s + sheet_size > buf.len() as i64 {
            return Err(Error::new(format!("RFNT: glyph sheet {i} out of range")));
        }
        font.sheets.push(buf[s as usize..(s + sheet_size) as usize].to_vec());
    }
    for &c in &cwdhs {
        let begin = read_u16be(buf, c + 8)? as u32;
        let end = read_u16be(buf, c + 0x0a)? as u32;
        let mut p = c + 0x10;
        for idx in begin..=end {
            let left = read_i8(buf, p)? as i32;
            let glyph_width = b(buf, p + 1) as i32;
            let char_width = read_i8(buf, p + 2)? as i32;
            font.widths.insert(idx, CharWidth { left, glyph_width, char_width });
            p += 3;
        }
    }
    for &c in &cmaps {
        let begin = read_u16be(buf, c + 8)? as u32;
        let end = read_u16be(buf, c + 0x0a)? as u32;
        let method = read_u16be(buf, c + 0x0c)?;
        let info = c + 0x14;
        if method == 0 {
            let base = read_u16be(buf, info)? as u32;
            for code in begin..=end {
                font.code_to_glyph.insert(code, base + (code - begin));
            }
        } else if method == 1 {
            let mut p = info;
            for code in begin..=end {
                let idx = read_u16be(buf, p)? as u32;
                if idx != 0xffff {
                    font.code_to_glyph.insert(code, idx);
                }
                p += 2;
            }
        } else if method == 2 {
            let n = read_u16be(buf, info)? as i64;
            let mut p = info + 2;
            for _ in 0..n {
                let code = read_u16be(buf, p)? as u32;
                let glyph = read_u16be(buf, p + 2)? as u32;
                font.code_to_glyph.insert(code, glyph);
                p += 4;
            }
        } else {
            return Err(Error::new(format!("RFNT: unknown CMAP mapping method {method}")));
        }
    }
    Ok(font)
}

pub fn glyph_width(font: &RfntFont, glyph: u32) -> CharWidth {
    font.widths.get(&glyph).copied().unwrap_or(font.default_width)
}

/// Where a glyph's cell is. Numbers as JavaScript's: a font with no cells per sheet gives NaN and Infinity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphCell {
    pub sheet: f64,
    pub x: f64,
    pub y: f64,
}

/// Cell origin of a glyph within its sheet. NW4R sheets pack cells with a 1-pixel gutter
/// (`sheetRow * (cellWidth + 1) <= sheetWidth`); fall back to no gutter when that does not fit.
pub fn glyph_cell(font: &RfntFont, glyph: u32) -> GlyphCell {
    let per_sheet = (font.sheet_row * font.sheet_line) as f64;
    let sheet_row = font.sheet_row as f64;
    let glyph = glyph as f64;
    let sheet = (glyph / per_sheet).floor();
    let cell = glyph % per_sheet;
    let col = cell % sheet_row;
    let row = (cell / sheet_row).floor();
    let gx = if font.sheet_row * (font.cell_width + 1) <= font.sheet_width { 1 } else { 0 };
    let gy = if font.sheet_line * (font.cell_height + 1) <= font.sheet_height { 1 } else { 0 };
    GlyphCell { sheet, x: col * (font.cell_width + gx) as f64, y: row * (font.cell_height + gy) as f64 }
}

pub fn decode_sheet(font: &RfntFont, index: usize) -> Result<Vec<u8>> {
    decode_gx(font.sheet_format, &font.sheets[index], font.sheet_width as usize, font.sheet_height as usize, None)
}

/// Converts a character code in the font's encoding to a Unicode code point (or None when unmappable).
pub fn code_to_unicode(font: &RfntFont, code: u32) -> Option<u32> {
    match font.encoding {
        // UTF-8 fonts store code points in CMAP as well.
        font_encoding::UTF16 | font_encoding::UTF8 => Some(code),
        font_encoding::CP1252 => {
            if (0x80..0xa0).contains(&code) {
                let u = CP1252_HIGH[(code - 0x80) as usize];
                return if u == 0 { None } else { Some(u) };
            }
            Some(code)
        }
        font_encoding::SJIS => {
            if code < 0x80 {
                return Some(code);
            }
            sjis_to_unicode(code)
        }
        _ => Some(code),
    }
}

/// `new TextDecoder("shift_jis", { fatal: true }).decode(bytes)`'s first code point, for the one or two
/// bytes of a code (tests/golden/font.json has the SHA-256 of the launcher's Electron's answers for every code).
fn sjis_to_unicode(code: u32) -> Option<u32> {
    // The decoder of the launcher's Electron (ICU 74) has no character under the lead byte 0xF9, where the
    // WHATWG table encoding_rs follows has the private use characters U+E69C..U+E757. Every other code agrees.
    if code >> 8 == 0xf9 {
        return None;
    }
    let two = [(code >> 8) as u8, code as u8];
    let bytes: &[u8] = if code > 0xff { &two } else { &two[1..] };
    let s = encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)?;
    s.chars().next().map(|c| c as u32)
}

// Windows-1252 0x80-0x9F.
const CP1252_HIGH: [u32; 32] = [
    0x20ac, 0, 0x201a, 0x0192, 0x201e, 0x2026, 0x2020, 0x2021, 0x02c6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017d, 0, 0,
    0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x02dc, 0x2122, 0x0161, 0x203a, 0x0153, 0, 0x017e, 0x0178,
];

// ---------------------------------------------------------------------------------------------------------------
// Builder used by tests to create synthetic fonts.

#[derive(Debug, Clone)]
pub enum RfntBuildMap {
    Direct { begin: u16, end: u16, base: u16 },
    Table { begin: u16, end: u16, table: Vec<u16> },
    Scan { pairs: Vec<(u16, u16)> },
}

#[derive(Debug, Clone)]
pub struct RfntBuildInput {
    pub cell_width: u8,
    pub cell_height: u8,
    pub baseline: i8,
    pub ascent: u8,
    pub line_feed: i8,
    pub sheet_format: u16,
    pub sheet_row: u16,
    pub sheet_line: u16,
    pub sheet_width: u16,
    pub sheet_height: u16,
    pub sheets: Vec<Vec<u8>>,
    pub widths: Vec<CharWidth>,
    /// CMAP blocks.
    pub maps: Vec<RfntBuildMap>,
    pub encoding: Option<u8>,
}

pub fn build_rfnt(input: &RfntBuildInput) -> Vec<u8> {
    let block = |tag: &str, body: &[u8]| {
        let mut b = vec![0u8; 8];
        b.extend_from_slice(body);
        if b.len() % 4 != 0 {
            b.resize(align(b.len(), 4), 0);
        }
        write_latin1(&mut b, tag, 0);
        let len = b.len() as u32;
        put_u32be(&mut b, len, 4);
        b
    };
    let mut finf_body = [0u8; 0x18];
    finf_body[0] = 1;
    finf_body[1] = input.line_feed as u8;
    finf_body[5] = input.cell_width;
    finf_body[6] = input.cell_width;
    finf_body[7] = input.encoding.unwrap_or(font_encoding::UTF16 as u8);
    finf_body[0x14] = input.cell_height;
    finf_body[0x15] = input.cell_width;
    finf_body[0x16] = input.ascent;
    let finf = block("FINF", &finf_body);
    let sheet_size = input.sheets[0].len();
    let mut tglp_body = [0u8; 0x18];
    tglp_body[0] = input.cell_width;
    tglp_body[1] = input.cell_height;
    tglp_body[2] = input.baseline as u8;
    tglp_body[3] = input.cell_width;
    put_u32be(&mut tglp_body, sheet_size as u32, 4);
    put_u16be(&mut tglp_body, input.sheets.len() as u16, 8);
    put_u16be(&mut tglp_body, input.sheet_format, 0x0a);
    put_u16be(&mut tglp_body, input.sheet_row, 0x0c);
    put_u16be(&mut tglp_body, input.sheet_line, 0x0e);
    put_u16be(&mut tglp_body, input.sheet_width, 0x10);
    put_u16be(&mut tglp_body, input.sheet_height, 0x12);
    let header_size = 0x10usize;
    let tglp_start = header_size + finf.len();
    let tglp_header_len = 8 + tglp_body.len();
    let sheet_start = align(tglp_start + tglp_header_len, 0x20);
    put_u32be(&mut tglp_body, sheet_start as u32, 0x14);
    let mut tglp_raw = vec![0u8; sheet_start - tglp_start + sheet_size * input.sheets.len()];
    write_latin1(&mut tglp_raw, "TGLP", 0);
    let len = tglp_raw.len() as u32;
    put_u32be(&mut tglp_raw, len, 4);
    copy_into(&mut tglp_raw, &tglp_body, 8);
    for (i, s) in input.sheets.iter().enumerate() {
        copy_into(&mut tglp_raw, s, sheet_start - tglp_start + i * sheet_size);
    }
    let mut cwdh_body = vec![0u8; 8 + input.widths.len() * 3];
    put_u16be(&mut cwdh_body, 0, 0);
    put_u16be(&mut cwdh_body, (input.widths.len() as u16).wrapping_sub(1), 2);
    for (i, w) in input.widths.iter().enumerate() {
        cwdh_body[8 + i * 3] = w.left as u8;
        cwdh_body[9 + i * 3] = w.glyph_width as u8;
        cwdh_body[10 + i * 3] = w.char_width as u8;
    }
    let cwdh = block("CWDH", &cwdh_body);
    let cmaps: Vec<Vec<u8>> = input
        .maps
        .iter()
        .map(|m| {
            let (method, begin, end, info) = match m {
                RfntBuildMap::Direct { begin, end, base } => (0u16, *begin, *end, base.to_be_bytes().to_vec()),
                RfntBuildMap::Table { begin, end, table } => {
                    (1, *begin, *end, table.iter().flat_map(|v| v.to_be_bytes()).collect())
                }
                RfntBuildMap::Scan { pairs } => {
                    let mut info = (pairs.len() as u16).to_be_bytes().to_vec();
                    for (c, g) in pairs {
                        info.extend_from_slice(&c.to_be_bytes());
                        info.extend_from_slice(&g.to_be_bytes());
                    }
                    (2, 0, 0xffff, info)
                }
            };
            let mut body = vec![0u8; 0x0c];
            put_u16be(&mut body, begin, 0);
            put_u16be(&mut body, end, 2);
            put_u16be(&mut body, method, 4);
            body.extend_from_slice(&info);
            block("CMAP", &body)
        })
        .collect();
    let mut blocks: Vec<&[u8]> = vec![&finf, &tglp_raw, &cwdh];
    blocks.extend(cmaps.iter().map(|c| c.as_slice()));
    let total = header_size + blocks.iter().map(|b| b.len()).sum::<usize>();
    let mut out = vec![0u8; header_size];
    write_latin1(&mut out, "RFNT", 0);
    put_u16be(&mut out, 0xfeff, 4);
    put_u16be(&mut out, 0x0104, 6);
    put_u32be(&mut out, total as u32, 8);
    put_u16be(&mut out, header_size as u16, 0x0c);
    put_u16be(&mut out, blocks.len() as u16, 0x0e);
    for b in &blocks {
        out.extend_from_slice(b);
    }
    // FINF pointers (to block data, i.e. block start + 8)
    let cwdh_off = header_size + finf.len() + tglp_raw.len();
    put_u32be(&mut out, (tglp_start + 8) as u32, header_size + 0x10);
    put_u32be(&mut out, (cwdh_off + 8) as u32, header_size + 0x14);
    put_u32be(&mut out, (cwdh_off + cwdh.len() + 8) as u32, header_size + 0x18);
    out
}
