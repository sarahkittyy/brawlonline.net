//! Converts an NW4R bitmap font (RFNT) into a TrueType font plus glyph-sheet PNGs and a metrics JSON.
//!
//! Glyph outlines are the 50% coverage iso-contours of the game's own glyph bitmaps (no drawing involved); advance
//! widths, left bearings and the baseline come from the font's CWDH / TGLP / FINF blocks.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use indexmap::{IndexMap, IndexSet};

use super::trace::{signed_area, simplify, trace_contours};
use super::ttf::{write_ttf, TtfFont, TtfGlyph, TtfPoint};
use crate::formats::rfnt::{code_to_unicode, decode_sheet, glyph_cell, glyph_width, CharWidth, RfntFont};
use crate::js::{math_round, number_to_string, Result};
use crate::png::encode_png;

/// Font units per source pixel.
pub const UNITS_PER_PIXEL: u32 = 64;

#[derive(Debug, Clone, PartialEq)]
pub struct GlyphMetrics {
    /// Unicode code point. The metrics' JSON `char` is this code as a string (see [`FontMetrics::to_json`]).
    pub code: u32,
    /// Glyph index in the RFNT.
    pub index: u32,
    pub sheet: f64,
    /// Cell origin (top-left) within the sheet, in pixels.
    pub x: f64,
    pub y: f64,
    pub left: i32,
    pub glyph_width: i32,
    pub char_width: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FontMetrics {
    pub family: String,
    pub encoding: u32,
    pub cell_width: u32,
    pub cell_height: u32,
    /// Baseline distance from the top of a cell.
    pub baseline: i32,
    pub ascent: i64,
    pub height: u32,
    pub line_feed: i32,
    pub sheet_format: String,
    pub sheet_row: u32,
    pub sheet_line: u32,
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub sheet_files: Vec<String>,
    pub default_width: CharWidth,
    /// TTF metrics: units per em and units per source pixel (render at `height * k` CSS px for pixel-exact size).
    pub units_per_em: u32,
    pub units_per_pixel: u32,
    pub glyphs: Vec<GlyphMetrics>,
}

/// A number as `JSON.stringify` writes it: `null` when it is not finite.
fn json_number(v: f64) -> String {
    if v.is_finite() {
        number_to_string(v)
    } else {
        "null".to_string()
    }
}

fn json_string(s: &str) -> String {
    serde_json::to_string(s).expect("a string is JSON")
}

/// `JSON.stringify(String.fromCodePoint(code))`: half of a surrogate pair on its own is written as an escape.
fn json_char(code: u32) -> String {
    match char::from_u32(code) {
        Some(c) => json_string(c.encode_utf8(&mut [0u8; 4])),
        None => format!("\"\\u{code:04x}\""),
    }
}

impl FontMetrics {
    /// `JSON.stringify(metrics)`: the text of the font's `.metrics.json`.
    pub fn to_json(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("{{\"family\":{}", json_string(&self.family)));
        s.push_str(&format!(",\"encoding\":{}", self.encoding));
        s.push_str(&format!(",\"cellWidth\":{}", self.cell_width));
        s.push_str(&format!(",\"cellHeight\":{}", self.cell_height));
        s.push_str(&format!(",\"baseline\":{}", self.baseline));
        s.push_str(&format!(",\"ascent\":{}", self.ascent));
        s.push_str(&format!(",\"height\":{}", self.height));
        s.push_str(&format!(",\"lineFeed\":{}", self.line_feed));
        s.push_str(&format!(",\"sheetFormat\":{}", json_string(&self.sheet_format)));
        s.push_str(&format!(",\"sheetRow\":{}", self.sheet_row));
        s.push_str(&format!(",\"sheetLine\":{}", self.sheet_line));
        s.push_str(&format!(",\"sheetWidth\":{}", self.sheet_width));
        s.push_str(&format!(",\"sheetHeight\":{}", self.sheet_height));
        let files: Vec<String> = self.sheet_files.iter().map(|f| json_string(f)).collect();
        s.push_str(&format!(",\"sheetFiles\":[{}]", files.join(",")));
        let d = &self.default_width;
        s.push_str(&format!(
            ",\"defaultWidth\":{{\"left\":{},\"glyphWidth\":{},\"charWidth\":{}}}",
            d.left, d.glyph_width, d.char_width
        ));
        s.push_str(&format!(",\"unitsPerEm\":{}", self.units_per_em));
        s.push_str(&format!(",\"unitsPerPixel\":{}", self.units_per_pixel));
        s.push_str(",\"glyphs\":[");
        for (i, g) in self.glyphs.iter().enumerate() {
            if i != 0 {
                s.push(',');
            }
            s.push_str(&format!(
                "{{\"code\":{},\"char\":{},\"index\":{},\"sheet\":{},\"x\":{},\"y\":{},\"left\":{},\"glyphWidth\":{},\"charWidth\":{}}}",
                g.code,
                json_char(g.code),
                g.index,
                json_number(g.sheet),
                json_number(g.x),
                json_number(g.y),
                g.left,
                g.glyph_width,
                g.char_width
            ));
        }
        s.push_str("]}");
        s
    }
}

#[derive(Debug, Clone)]
pub struct ConvertedFont {
    pub ttf: Vec<u8>,
    pub sheets: Vec<Vec<u8>>,
    pub metrics: FontMetrics,
    pub glyph_count: usize,
}

pub struct ConvertOptions<'a> {
    pub family: String,
    /// Coverage threshold for the outline (0..1). Default 0.5.
    pub threshold: Option<f64>,
    pub weight_class: Option<u32>,
    /// File names to record in metrics.sheet_files (defaults to sheet_<n>.png).
    pub sheet_file_name: Option<&'a dyn Fn(usize) -> String>,
}

impl ConvertOptions<'_> {
    pub fn new(family: impl Into<String>) -> Self {
        ConvertOptions { family: family.into(), threshold: None, weight_class: None, sheet_file_name: None }
    }
}

pub fn convert_rfnt(font: &RfntFont, opts: &ConvertOptions) -> Result<ConvertedFont> {
    let threshold = opts.threshold.unwrap_or(0.5);
    let u = UNITS_PER_PIXEL as f64;
    let em_px: u32 = if font.height != 0 { font.height } else { font.cell_height };
    let ascent_px: i64 = if font.ascent != 0 { font.ascent as i64 } else { font.baseline as i64 };
    let mut sheets_rgba: Vec<Vec<u8>> = Vec::new();
    for i in 0..font.sheets.len() {
        sheets_rgba.push(decode_sheet(font, i)?);
    }
    let default_name = |i: usize| format!("sheet_{i}.png");
    let sheet_name: &dyn Fn(usize) -> String = opts.sheet_file_name.unwrap_or(&default_name);

    let outline = |glyph: u32| -> Vec<Vec<TtfPoint>> {
        let w = glyph_width(font, glyph);
        let cell = glyph_cell(font, glyph);
        // `sheetsRgba[cell.sheet]`: only a whole number below the count names a sheet.
        let rgba = if cell.sheet >= 0.0 && cell.sheet.fract() == 0.0 && cell.sheet < sheets_rgba.len() as f64 {
            Some(&sheets_rgba[cell.sheet as usize])
        } else {
            None
        };
        let Some(rgba) = rgba else {
            return Vec::new();
        };
        if w.glyph_width == 0 {
            return Vec::new();
        }
        let gw = (w.glyph_width.max(0) as usize).min(font.cell_width as usize);
        let gh = font.cell_height as usize;
        let mut cov = vec![0f32; gw * gh];
        let sheet_width = font.sheet_width as f64;
        let sheet_height = font.sheet_height as f64;
        for y in 0..gh {
            for x in 0..gw {
                let sx = cell.x + x as f64;
                let sy = cell.y + y as f64;
                if sx < sheet_width && sy < sheet_height {
                    // A byte the sheet does not have is `undefined`: NaN in the coverage.
                    let at = (sy * sheet_width + sx) * 4.0 + 3.0;
                    cov[y * gw + x] = match rgba.get(at as usize) {
                        Some(&a) if at >= 0.0 => (a as f64 / 255.0) as f32,
                        _ => f32::NAN,
                    };
                }
            }
        }
        let mut contours: Vec<Vec<TtfPoint>> = trace_contours(&cov, gw, gh, threshold)
            .iter()
            .map(|c| simplify(c, 0.06))
            .filter(|c| c.len() >= 3)
            .map(|c| {
                c.iter()
                    .map(|p| TtfPoint {
                        x: math_round((w.left as f64 + p.x) * u),
                        y: math_round((font.baseline as f64 - p.y) * u),
                    })
                    .collect()
            })
            .collect();
        if contours.is_empty() {
            return Vec::new();
        }
        // TrueType wants outer contours clockwise (negative area, y up). The tracer is consistent, so check the
        // largest contour (always an outer one) and flip everything if needed.
        let mut largest = &contours[0];
        for c in &contours[1..] {
            if signed_area(c).abs() > signed_area(largest).abs() {
                largest = c;
            }
        }
        if signed_area(largest) > 0.0 {
            for c in &mut contours {
                c.reverse();
            }
        }
        contours
    };

    struct Entry {
        code: u32,
        index: u32,
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen: IndexSet<u32> = IndexSet::new();
    for (&code, &index) in &font.code_to_glyph {
        let Some(uni) = code_to_unicode(font, code) else {
            continue;
        };
        if uni < 0x20 || uni >= 0xffff || seen.contains(&uni) {
            continue;
        }
        seen.insert(uni);
        entries.push(Entry { code: uni, index });
    }
    entries.sort_by_key(|e| e.code);

    let mut outline_cache: IndexMap<u32, Vec<Vec<TtfPoint>>> = IndexMap::new();
    let mut outline_of = |idx: u32| -> Vec<Vec<TtfPoint>> {
        outline_cache.entry(idx).or_insert_with(|| outline(idx)).clone()
    };
    let mut glyphs: Vec<TtfGlyph> = vec![TtfGlyph {
        contours: outline_of(font.alter_char_index),
        advance_width: glyph_width(font, font.alter_char_index).char_width as f64 * u,
    }];
    let mut cmap: IndexMap<u32, u32> = IndexMap::new();
    let mut metrics_glyphs: Vec<GlyphMetrics> = Vec::new();
    for e in &entries {
        let w = glyph_width(font, e.index);
        let cell = glyph_cell(font, e.index);
        cmap.insert(e.code, glyphs.len() as u32);
        glyphs.push(TtfGlyph { contours: outline_of(e.index), advance_width: w.char_width.max(0) as f64 * u });
        metrics_glyphs.push(GlyphMetrics {
            code: e.code,
            index: e.index,
            sheet: cell.sheet,
            x: cell.x,
            y: cell.y,
            left: w.left,
            glyph_width: w.glyph_width,
            char_width: w.char_width,
        });
    }
    let glyph_count = glyphs.len();
    let em = em_px as f64;
    let ascent = ascent_px as f64;
    let ttf = write_ttf(&TtfFont {
        family_name: opts.family.clone(),
        style_name: None,
        version: None,
        units_per_em: em * u,
        ascender: ascent * u,
        descender: -(em - ascent) * u,
        line_gap: (font.line_feed as f64 - em).max(0.0) * u,
        weight_class: opts.weight_class,
        glyphs,
        cmap,
    })?;
    let mut sheets: Vec<Vec<u8>> = Vec::new();
    for rgba in &sheets_rgba {
        sheets.push(encode_png(font.sheet_width, font.sheet_height, rgba)?);
    }
    let metrics = FontMetrics {
        family: opts.family.clone(),
        encoding: font.encoding,
        cell_width: font.cell_width,
        cell_height: font.cell_height,
        baseline: font.baseline,
        ascent: ascent_px,
        height: em_px,
        line_feed: font.line_feed,
        sheet_format: font.sheet_format_name.clone(),
        sheet_row: font.sheet_row,
        sheet_line: font.sheet_line,
        sheet_width: font.sheet_width,
        sheet_height: font.sheet_height,
        sheet_files: (0..sheets.len()).map(sheet_name).collect(),
        default_width: font.default_width,
        units_per_em: em_px * UNITS_PER_PIXEL,
        units_per_pixel: UNITS_PER_PIXEL,
        glyphs: metrics_glyphs,
    };
    Ok(ConvertedFont { ttf, sheets, metrics, glyph_count })
}
