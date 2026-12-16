//! Minimal TrueType (glyf-flavoured sfnt) writer: head, hhea, maxp, OS/2, name, cmap (format 4), post (3.0),
//! loca (long), glyf (simple glyphs, on-curve points only) and hmtx. Plus a small reader used by tests.
//!
//! Table layouts follow the OpenType specification (https://learn.microsoft.com/typography/opentype/spec/).
//!
//! Numbers are doubles, written through JavaScript's bit operations (32-bit conversions), so the files
//! keep their bytes.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::IndexMap;

use crate::js::{
    byte, latin1_slice, math_max, math_min, math_round, pad_end, put_u32be, read_i16be, read_u16be, read_u32be,
    subarray, to_int32, to_uint32, utf16_prefix, Error, Result,
};

/// A point of an outline: the same shape as the tracer's.
pub type TtfPoint = super::trace::Point;

#[derive(Debug, Clone, PartialEq)]
pub struct TtfGlyph {
    /// Closed polygons in font units (y up). Outer contours clockwise, holes counter-clockwise.
    pub contours: Vec<Vec<TtfPoint>>,
    pub advance_width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TtfFont {
    pub family_name: String,
    pub style_name: Option<String>,
    pub version: Option<String>,
    pub units_per_em: f64,
    pub ascender: f64,
    /// Negative.
    pub descender: f64,
    pub line_gap: f64,
    pub weight_class: Option<u32>,
    /// Glyph 0 must be .notdef.
    pub glyphs: Vec<TtfGlyph>,
    /// Unicode BMP code point -> glyph index.
    pub cmap: IndexMap<u32, u32>,
}

#[derive(Default)]
struct Writer {
    parts: Vec<u8>,
}

impl Writer {
    fn u8(&mut self, v: f64) -> &mut Self {
        self.parts.push((to_int32(v) & 0xff) as u8);
        self
    }
    fn u16(&mut self, v: f64) -> &mut Self {
        self.u8((to_int32(v) >> 8) as f64).u8(v)
    }
    fn i16(&mut self, v: f64) -> &mut Self {
        self.u16(if v < 0.0 { v + 65536.0 } else { v })
    }
    fn u32(&mut self, v: f64) -> &mut Self {
        self.u16((to_int32((v / 65536.0).floor()) & 0xffff) as f64).u16((to_int32(v) & 0xffff) as f64)
    }
    fn fixed(&mut self, v: f64) -> &mut Self {
        self.u32(to_uint32(math_round(v * 65536.0)) as f64)
    }
    fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.parts.extend_from_slice(b);
        self
    }
    fn tag(&mut self, s: &str) -> &mut Self {
        let padded = utf16_prefix(&pad_end(s, 4), 4);
        let b = crate::js::latin1_bytes(&padded);
        self.bytes(&b)
    }
    fn len(&self) -> usize {
        self.parts.len()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Bounds {
    x_min: f64,
    y_min: f64,
    x_max: f64,
    y_max: f64,
}

fn bounds_of(contours: &[Vec<TtfPoint>]) -> Option<Bounds> {
    let mut b: Option<Bounds> = None;
    for c in contours {
        for p in c {
            match &mut b {
                None => b = Some(Bounds { x_min: p.x, y_min: p.y, x_max: p.x, y_max: p.y }),
                Some(b) => {
                    b.x_min = math_min(b.x_min, p.x);
                    b.y_min = math_min(b.y_min, p.y);
                    b.x_max = math_max(b.x_max, p.x);
                    b.y_max = math_max(b.y_max, p.y);
                }
            }
        }
    }
    b
}

struct Encoded {
    data: Vec<u8>,
    bounds: Option<Bounds>,
    points: usize,
}

fn encode_glyph(g: &TtfGlyph) -> Encoded {
    let contours: Vec<Vec<TtfPoint>> = g
        .contours
        .iter()
        .filter(|c| c.len() >= 3)
        .map(|c| c.iter().map(|p| TtfPoint { x: math_round(p.x), y: math_round(p.y) }).collect())
        .collect();
    let Some(bounds) = bounds_of(&contours) else {
        return Encoded { data: Vec::new(), bounds: None, points: 0 };
    };
    let mut w = Writer::default();
    w.i16(contours.len() as f64).i16(bounds.x_min).i16(bounds.y_min).i16(bounds.x_max).i16(bounds.y_max);
    let mut end: f64 = -1.0;
    for c in &contours {
        end += c.len() as f64;
        w.u16(end);
    }
    w.u16(0.0); // instructionLength
    let mut flags: Vec<u8> = Vec::new();
    let mut xs = Writer::default();
    let mut ys = Writer::default();
    let mut px = 0.0;
    let mut py = 0.0;
    for c in &contours {
        for p in c {
            let mut f = 0x01u8; // on curve
            let dx = p.x - px;
            let dy = p.y - py;
            if dx == 0.0 {
                f |= 0x10;
            } else if dx.abs() < 256.0 {
                f |= 0x02 | if dx > 0.0 { 0x10 } else { 0 };
                xs.u8(dx.abs());
            } else {
                xs.i16(dx);
            }
            if dy == 0.0 {
                f |= 0x20;
            } else if dy.abs() < 256.0 {
                f |= 0x04 | if dy > 0.0 { 0x20 } else { 0 };
                ys.u8(dy.abs());
            } else {
                ys.i16(dy);
            }
            flags.push(f);
            px = p.x;
            py = p.y;
        }
    }
    w.bytes(&flags).bytes(&xs.parts).bytes(&ys.parts);
    while w.len() % 4 != 0 {
        w.u8(0.0);
    }
    Encoded { data: w.parts, bounds: Some(bounds), points: flags.len() }
}

fn checksum(buf: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in buf.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

fn name_table(records: &[(u32, &str)]) -> Vec<u8> {
    let mut w = Writer::default();
    w.u16(0.0).u16(records.len() as f64).u16((6 + records.len() * 12) as f64);
    let mut strings: Vec<u8> = Vec::new();
    let mut off = 0usize;
    for (id, s) in records {
        let b: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        w.u16(3.0).u16(1.0).u16(0x409 as f64).u16(*id as f64).u16(b.len() as f64).u16(off as f64);
        off += b.len();
        strings.extend(b);
    }
    let mut out = w.parts;
    out.extend(strings);
    out
}

fn cmap_table(cmap: &IndexMap<u32, u32>) -> Vec<u8> {
    let mut codes: Vec<u32> = cmap.keys().copied().filter(|c| *c < 0xffff).collect();
    codes.sort();
    // Segments: runs of consecutive codes whose glyph ids are also consecutive (idDelta only).
    struct Seg {
        start: i64,
        end: i64,
        delta: i64,
    }
    let mut segs: Vec<Seg> = Vec::new();
    for c in codes {
        let g = cmap[&c] as i64;
        let c = c as i64;
        match segs.last_mut() {
            Some(last) if last.end == c - 1 && (last.delta + c) % 0x10000 == g => last.end = c,
            _ => segs.push(Seg { start: c, end: c, delta: (g - c + 0x10000) % 0x10000 }),
        }
    }
    segs.push(Seg { start: 0xffff, end: 0xffff, delta: 1 });
    let seg_x2 = segs.len() * 2;
    let mut search_range = 2usize;
    let mut entry_selector = 0usize;
    while search_range * 2 <= seg_x2 {
        search_range *= 2;
        entry_selector += 1;
    }
    let mut sub = Writer::default();
    let length = 16 + segs.len() * 8;
    sub.u16(4.0)
        .u16(length as f64)
        .u16(0.0)
        .u16(seg_x2 as f64)
        .u16(search_range as f64)
        .u16(entry_selector as f64)
        .u16(seg_x2 as f64 - search_range as f64);
    for s in &segs {
        sub.u16(s.end as f64);
    }
    sub.u16(0.0);
    for s in &segs {
        sub.u16(s.start as f64);
    }
    for s in &segs {
        sub.u16(s.delta as f64);
    }
    for _ in &segs {
        sub.u16(0.0);
    }
    let mut w = Writer::default();
    w.u16(0.0).u16(2.0);
    w.u16(0.0).u16(3.0).u32((4 + 2 * 8) as f64); // Unicode BMP
    w.u16(3.0).u16(1.0).u32((4 + 2 * 8) as f64); // Windows Unicode BMP (same subtable)
    let mut out = w.parts;
    out.extend(sub.parts);
    out
}

/// Serialises a font to a TrueType (.ttf) buffer.
pub fn write_ttf(font: &TtfFont) -> Result<Vec<u8>> {
    if font.glyphs.is_empty() {
        return Err(Error::new("TTF: at least one glyph (.notdef) is required"));
    }
    let style = font.style_name.as_deref().unwrap_or("Regular");
    let version = font.version.as_deref().unwrap_or("Version 1.000");
    let encoded: Vec<Encoded> = font.glyphs.iter().map(encode_glyph).collect();
    let glyf: Vec<u8> = encoded.iter().flat_map(|e| e.data.iter().copied()).collect();
    let mut loca = Writer::default();
    let mut off = 0usize;
    for e in &encoded {
        loca.u32(off as f64);
        off += e.data.len();
    }
    loca.u32(off as f64);
    let (mut x_min, mut y_min, mut x_max, mut y_max) = (0.0, 0.0, 0.0, 0.0);
    let mut first = true;
    let mut max_points = 0usize;
    let mut max_contours = 0usize;
    let mut min_lsb = 0.0;
    let mut min_rsb = 0.0;
    let mut max_extent = 0.0;
    let mut adv_max = 0.0;
    let mut hmtx = Writer::default();
    for (i, g) in font.glyphs.iter().enumerate() {
        let b = encoded[i].bounds;
        let lsb = b.map(|b| b.x_min).unwrap_or(0.0);
        hmtx.u16(math_max(0.0, math_round(g.advance_width))).i16(lsb);
        adv_max = math_max(adv_max, math_round(g.advance_width));
        max_points = max_points.max(encoded[i].points);
        max_contours = max_contours.max(g.contours.len());
        if let Some(b) = b {
            if first {
                x_min = b.x_min;
                y_min = b.y_min;
                x_max = b.x_max;
                y_max = b.y_max;
                min_lsb = b.x_min;
                min_rsb = g.advance_width - b.x_max;
                first = false;
            }
            x_min = math_min(x_min, b.x_min);
            y_min = math_min(y_min, b.y_min);
            x_max = math_max(x_max, b.x_max);
            y_max = math_max(y_max, b.y_max);
            min_lsb = math_min(min_lsb, b.x_min);
            min_rsb = math_min(min_rsb, math_round(g.advance_width) - b.x_max);
            max_extent = math_max(max_extent, b.x_max);
        }
    }
    let num_glyphs = font.glyphs.len() as f64;
    let mut head = Writer::default();
    // LONGDATETIME: seconds since 1904-01-01; a fixed value keeps output deterministic.
    let created = 3786825600.0; // 2024-01-01T00:00:00Z
    head.fixed(1.0)
        .fixed(1.0)
        .u32(0.0) // checkSumAdjustment, patched below
        .u32(0x5f0f3cf5u32 as f64)
        .u16(0x000b as f64)
        .u16(font.units_per_em)
        .u32(0.0)
        .u32(created)
        .u32(0.0)
        .u32(created)
        .i16(x_min)
        .i16(y_min)
        .i16(x_max)
        .i16(y_max)
        .u16(0.0)
        .u16(8.0)
        .i16(2.0)
        .i16(1.0) // indexToLocFormat: long
        .i16(0.0);
    let mut hhea = Writer::default();
    hhea.fixed(1.0)
        .i16(font.ascender)
        .i16(font.descender)
        .i16(font.line_gap)
        .u16(adv_max)
        .i16(min_lsb)
        .i16(min_rsb)
        .i16(max_extent)
        .i16(1.0)
        .i16(0.0)
        .i16(0.0)
        .i16(0.0)
        .i16(0.0)
        .i16(0.0)
        .i16(0.0)
        .i16(0.0)
        .u16(num_glyphs);
    let mut maxp = Writer::default();
    maxp.fixed(1.0).u16(num_glyphs).u16(max_points as f64).u16(max_contours as f64).u16(0.0).u16(0.0).u16(2.0);
    // maxTwilightPoints, maxStorage, maxFunctionDefs, maxInstructionDefs, maxStackElements, maxSizeOfInstructions,
    // maxComponentElements, maxComponentDepth
    for _ in 0..8 {
        maxp.u16(0.0);
    }
    let mut codes: Vec<u32> = font.cmap.keys().copied().filter(|c| *c < 0xffff).collect();
    codes.sort();
    let avg = math_round(font.glyphs.iter().fold(0.0, |a, g| a + g.advance_width) / num_glyphs);
    // `encoded[glyph].bounds?.yMax ?? 0`: a glyph that is not there is a TypeError.
    let y_max_of = |glyph: Option<&u32>| -> Result<f64> {
        let Some(glyph) = glyph else {
            return Ok(0.0);
        };
        let Some(e) = encoded.get(*glyph as usize) else {
            return Err(Error::new("Cannot read properties of undefined (reading 'bounds')"));
        };
        Ok(e.bounds.map(|b| b.y_max).unwrap_or(0.0))
    };
    let x_height = y_max_of(font.cmap.get(&0x78))?;
    let cap_height = y_max_of(font.cmap.get(&0x48))?;
    let weight = font.weight_class.unwrap_or(400);
    let upm = font.units_per_em;
    let mut os2 = Writer::default();
    os2.u16(4.0)
        .i16(avg)
        .u16(weight as f64)
        .u16(5.0)
        .u16(0.0)
        .i16(math_round(upm * 0.65))
        .i16(math_round(upm * 0.6))
        .i16(0.0)
        .i16(math_round(upm * 0.075))
        .i16(math_round(upm * 0.65))
        .i16(math_round(upm * 0.6))
        .i16(0.0)
        .i16(math_round(upm * 0.35))
        .i16(math_round(upm * 0.05))
        .i16(math_round(upm * 0.26))
        .i16(0.0)
        .bytes(&[0u8; 10])
        .u32(1.0) // Basic Latin
        .u32(0.0)
        .u32(0.0)
        .u32(0.0)
        .tag("NONE")
        .u16(if weight >= 700 { 0x20 as f64 } else { 0x40 as f64 })
        .u16(codes.first().copied().unwrap_or(0x20) as f64)
        .u16(codes.last().copied().unwrap_or(0x20) as f64)
        .i16(font.ascender)
        .i16(font.descender)
        .i16(font.line_gap)
        .u16(math_max(font.ascender, y_max))
        .u16(math_max(-font.descender, -y_min))
        .u32(1.0) // Latin 1
        .u32(0.0)
        .i16(x_height)
        .i16(cap_height)
        .u16(0.0)
        .u16(0x20 as f64)
        .u16(1.0);
    let ps_name: String =
        format!("{}-{}", font.family_name, style).chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let full = format!("{} {}", font.family_name, style);
    let name = name_table(&[(1, &font.family_name), (2, style), (3, &full), (4, &full), (5, version), (6, &ps_name)]);
    let mut post = Writer::default();
    post.fixed(3.0)
        .fixed(0.0)
        .i16(math_round(-upm * 0.1))
        .i16(math_round(upm * 0.05))
        .u32(0.0)
        .u32(0.0)
        .u32(0.0)
        .u32(0.0)
        .u32(0.0);
    let mut tables: Vec<(&str, Vec<u8>)> = vec![
        ("OS/2", os2.parts),
        ("cmap", cmap_table(&font.cmap)),
        ("glyf", glyf),
        ("head", head.parts),
        ("hhea", hhea.parts),
        ("hmtx", hmtx.parts),
        ("loca", loca.parts),
        ("maxp", maxp.parts),
        ("name", name),
        ("post", post.parts),
    ];
    tables.sort_by(|a, b| a.0.cmp(b.0));
    let num_tables = tables.len();
    let mut search_range = 1usize;
    let mut entry_selector = 0usize;
    while search_range * 2 <= num_tables {
        search_range *= 2;
        entry_selector += 1;
    }
    search_range *= 16;
    let mut dir = Writer::default();
    dir.u32(0x00010000 as f64)
        .u16(num_tables as f64)
        .u16(search_range as f64)
        .u16(entry_selector as f64)
        .u16(num_tables as f64 * 16.0 - search_range as f64);
    let mut data_off = 12 + num_tables * 16;
    let mut bodies: Vec<u8> = Vec::new();
    let mut head_offset = 0usize;
    for (tag, body) in &tables {
        dir.tag(tag).u32(checksum(body) as f64).u32(data_off as f64).u32(body.len() as f64);
        if *tag == "head" {
            head_offset = data_off;
        }
        bodies.extend_from_slice(body);
        let padded = body.len().div_ceil(4) * 4;
        bodies.resize(bodies.len() + padded - body.len(), 0);
        data_off += padded;
    }
    let mut out = dir.parts;
    out.extend(bodies);
    let adjust = 0xb1b0afbau32.wrapping_sub(checksum(&out));
    put_u32be(&mut out, adjust, head_offset + 8);
    Ok(out)
}

// ---------------------------------------------------------------------------------------------------------------
// Reader (tests / verification).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TtfTable {
    pub offset: u32,
    pub length: u32,
    pub checksum: u32,
}

#[derive(Debug, Clone)]
pub struct ParsedTtf {
    buf: Vec<u8>,
    pub tables: IndexMap<String, TtfTable>,
    pub units_per_em: u32,
    pub num_glyphs: u32,
    pub family_name: String,
    long_loca: bool,
    num_h_metrics: i64,
    hmtx: i64,
    loca: i64,
    glyf: i64,
    sub: i64,
}

pub fn read_ttf(buf: &[u8]) -> Result<ParsedTtf> {
    let num_tables = read_u16be(buf, 4)? as i64;
    let mut tables: IndexMap<String, TtfTable> = IndexMap::new();
    for i in 0..num_tables {
        let o = 12 + i * 16;
        let tag = latin1_slice(buf, o, o + 4);
        let checksum = read_u32be(buf, o + 4)?;
        let offset = read_u32be(buf, o + 8)?;
        let length = read_u32be(buf, o + 12)?;
        tables.insert(tag, TtfTable { offset, length, checksum });
    }
    let t = |tag: &str| -> Result<TtfTable> {
        tables.get(tag).copied().ok_or_else(|| Error::new(format!("TTF: missing {tag}")))
    };
    let head = t("head")?.offset as i64;
    let units_per_em = read_u16be(buf, head + 18)? as u32;
    let long_loca = read_i16be(buf, head + 50)? == 1;
    let num_glyphs = read_u16be(buf, t("maxp")?.offset as i64 + 4)? as u32;
    let num_h_metrics = read_u16be(buf, t("hhea")?.offset as i64 + 34)? as i64;
    let hmtx = t("hmtx")?.offset as i64;
    let loca = t("loca")?.offset as i64;
    let glyf = t("glyf")?.offset as i64;
    let cmap = t("cmap")?.offset as i64;
    let n_sub = read_u16be(buf, cmap + 2)? as i64;
    let mut sub: i64 = -1;
    for i in 0..n_sub {
        let p = read_u16be(buf, cmap + 4 + i * 8)?;
        let e = read_u16be(buf, cmap + 6 + i * 8)?;
        if (p == 3 && e == 1) || p == 0 {
            sub = cmap + read_u32be(buf, cmap + 8 + i * 8)? as i64;
        }
    }
    let name_off = t("name")?.offset as i64;
    let mut family_name = String::new();
    let count = read_u16be(buf, name_off + 2)? as i64;
    let str_off = name_off + read_u16be(buf, name_off + 4)? as i64;
    for i in 0..count {
        let r = name_off + 6 + i * 12;
        if read_u16be(buf, r + 6)? == 1 && read_u16be(buf, r)? == 3 {
            let len = read_u16be(buf, r + 8)? as i64;
            let o = str_off + read_u16be(buf, r + 10)? as i64;
            let bytes = subarray(buf, o, o + len);
            if bytes.len() % 2 != 0 {
                // swap16 of an odd length.
                return Err(Error::range("Buffer size must be a multiple of 16-bits"));
            }
            let units: Vec<u16> = bytes.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            family_name = String::from_utf16_lossy(&units);
        }
    }
    Ok(ParsedTtf {
        buf: buf.to_vec(),
        tables,
        units_per_em,
        num_glyphs,
        family_name,
        long_loca,
        num_h_metrics,
        hmtx,
        loca,
        glyf,
        sub,
    })
}

impl ParsedTtf {
    pub fn advance(&self, g: u32) -> Result<u32> {
        Ok(read_u16be(&self.buf, self.hmtx + (g as i64).min(self.num_h_metrics - 1) * 4)? as u32)
    }

    pub fn glyph_for(&self, code: u32) -> Result<u32> {
        let buf = &self.buf;
        let sub = self.sub;
        if sub < 0 || read_u16be(buf, sub)? != 4 {
            return Ok(0);
        }
        let code = code as i64;
        let seg_x2 = read_u16be(buf, sub + 6)? as i64;
        let ends = sub + 14;
        let starts = ends + seg_x2 + 2;
        let deltas = starts + seg_x2;
        let ranges = deltas + seg_x2;
        let mut s = 0i64;
        // `s < segX2 / 2`, with an odd segX2 halved as a fraction.
        while s * 2 < seg_x2 {
            let end = read_u16be(buf, ends + s * 2)? as i64;
            if code > end {
                s += 1;
                continue;
            }
            let start = read_u16be(buf, starts + s * 2)? as i64;
            if code < start {
                return Ok(0);
            }
            let delta = read_u16be(buf, deltas + s * 2)? as i64;
            let ro = read_u16be(buf, ranges + s * 2)? as i64;
            if ro == 0 {
                return Ok(((code + delta) & 0xffff) as u32);
            }
            let g = read_u16be(buf, ranges + s * 2 + ro + (code - start) * 2)? as i64;
            return Ok(if g == 0 { 0 } else { ((g + delta) & 0xffff) as u32 });
        }
        Ok(0)
    }

    fn loca_at(&self, i: i64) -> Result<i64> {
        Ok(if self.long_loca {
            read_u32be(&self.buf, self.loca + i * 4)? as i64
        } else {
            read_u16be(&self.buf, self.loca + i * 2)? as i64 * 2
        })
    }

    pub fn contours(&self, g: u32) -> Result<Vec<Vec<TtfPoint>>> {
        let buf = &self.buf;
        let start = self.glyf + self.loca_at(g as i64)?;
        let end = self.glyf + self.loca_at(g as i64 + 1)?;
        if end <= start {
            return Ok(Vec::new());
        }
        let n = read_i16be(buf, start)? as i64;
        if n < 0 {
            return Err(Error::new("TTF reader: composite glyphs not supported"));
        }
        let mut end_pts: Vec<i64> = Vec::new();
        for i in 0..n {
            end_pts.push(read_u16be(buf, start + 10 + i * 2)? as i64);
        }
        let total = if n != 0 { end_pts[n as usize - 1] + 1 } else { 0 };
        let mut p = start + 10 + n * 2;
        p += 2 + read_u16be(buf, p)? as i64;
        // A flag past the end of the file is `undefined`: no bit of it is set.
        let mut flags: Vec<u8> = Vec::new();
        while (flags.len() as i64) < total {
            let f = byte(buf, p).unwrap_or(0);
            p += 1;
            flags.push(f);
            if f & 0x08 != 0 {
                let r = byte(buf, p).unwrap_or(0);
                p += 1;
                for _ in 0..r {
                    flags.push(f);
                }
            }
        }
        let mut read = |short_bit: u8, same_bit: u8| -> Result<Vec<f64>> {
            let mut out = Vec::new();
            let mut v = 0.0f64;
            for &f in &flags {
                if f & short_bit != 0 {
                    // A byte past the end is `undefined`: the coordinate is NaN from there on.
                    let d = byte(buf, p).map(|d| d as f64).unwrap_or(f64::NAN);
                    p += 1;
                    v += if f & same_bit != 0 { d } else { -d };
                } else if f & same_bit == 0 {
                    v += read_i16be(buf, p)? as f64;
                    p += 2;
                }
                out.push(v);
            }
            Ok(out)
        };
        let xs = read(0x02, 0x10)?;
        let ys = read(0x04, 0x20)?;
        let mut contours = Vec::new();
        let mut s = 0i64;
        for e in end_pts {
            let mut c = Vec::new();
            let mut i = s;
            while i <= e {
                // Past the flags there is no coordinate (`undefined`): NaN here.
                let at = |v: &Vec<f64>| v.get(i as usize).copied().unwrap_or(f64::NAN);
                c.push(TtfPoint { x: at(&xs), y: at(&ys) });
                i += 1;
            }
            contours.push(c);
            s = e + 1;
        }
        Ok(contours)
    }
}

pub fn ttf_checksum(buf: &[u8]) -> u32 {
    checksum(buf)
}
