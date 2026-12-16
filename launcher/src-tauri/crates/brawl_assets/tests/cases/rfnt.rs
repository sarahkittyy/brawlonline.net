//! RFNT fonts parsed and converted to TrueType.

use ppo_brawl_assets::font::convert::{convert_rfnt, ConvertOptions, UNITS_PER_PIXEL};
use ppo_brawl_assets::font::trace::signed_area;
use ppo_brawl_assets::font::ttf::{read_ttf, ttf_checksum};
use ppo_brawl_assets::formats::gx::gx_format;
use ppo_brawl_assets::formats::rfnt::{
    build_rfnt, code_to_unicode, decode_sheet, font_encoding, glyph_cell, parse_rfnt, CharWidth, GlyphCell,
    RfntBuildInput, RfntBuildMap,
};
use ppo_brawl_assets::png::decode_png;

/// Packs 4-bit intensities (row-major, w x h) into GX I4 8x8 blocks.
pub fn encode_i4(pix: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w.div_ceil(8) * h.div_ceil(8) * 32];
    let mut o = 0;
    for by in (0..h).step_by(8) {
        for bx in (0..w).step_by(8) {
            for y in 0..8 {
                for x in (0..8).step_by(2) {
                    let get = |xx: usize, yy: usize| if xx < w && yy < h { pix[yy * w + xx] } else { 0 };
                    out[o] = (get(bx + x, by + y) << 4) | get(bx + x + 1, by + y);
                    o += 1;
                }
            }
        }
    }
    out
}

const CELL_W: usize = 6;
const CELL_H: usize = 8;
const SHEET_W: usize = 16;
const SHEET_H: usize = 24;

fn make_sheets() -> Vec<Vec<u8>> {
    let mut s0 = vec![0u8; SHEET_W * SHEET_H];
    let mut s1 = vec![0u8; SHEET_W * SHEET_H];
    let fill = |s: &mut Vec<u8>, x0: usize, y0: usize, w: usize, h: usize, v: u8| {
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                s[y * SHEET_W + x] = v;
            }
        }
    };
    // Glyph 0 (cell 0,0): solid 4x6 block at (1,1).
    fill(&mut s0, 1, 1, 4, 6, 15);
    // Glyph 1 (cell 1,0 => x 7): 5x6 ring with a 1x2 hole... use a 3x2 hole for a clear contour.
    fill(&mut s0, 7, 1, 5, 6, 15);
    fill(&mut s0, 8, 3, 3, 2, 0);
    // Glyph 2 (cell 0,1): empty (space).
    // Glyph 3 (cell 1,1 => x 7, y 9): single row bar.
    fill(&mut s0, 7, 12, 6, 2, 15);
    // Glyph 4 (sheet 1, cell 0): vertical bar.
    fill(&mut s1, 2, 0, 2, 8, 15);
    vec![encode_i4(&s0, SHEET_W, SHEET_H), encode_i4(&s1, SHEET_W, SHEET_H)]
}

pub fn make_font() -> Vec<u8> {
    build_rfnt(&RfntBuildInput {
        cell_width: CELL_W as u8,
        cell_height: CELL_H as u8,
        baseline: 7,
        ascent: 7,
        line_feed: 10,
        sheet_format: gx_format::I4 as u16,
        sheet_row: 2,
        sheet_line: 2,
        sheet_width: SHEET_W as u16,
        sheet_height: SHEET_H as u16,
        sheets: make_sheets(),
        widths: vec![
            CharWidth { left: 0, glyph_width: 6, char_width: 6 },
            CharWidth { left: 0, glyph_width: 6, char_width: 7 },
            CharWidth { left: 0, glyph_width: 0, char_width: 3 },
            CharWidth { left: -1, glyph_width: 6, char_width: 5 },
            CharWidth { left: 1, glyph_width: 6, char_width: 4 },
        ],
        maps: vec![
            RfntBuildMap::Direct { begin: 0x41, end: 0x42, base: 0 },
            RfntBuildMap::Table { begin: 0x20, end: 0x21, table: vec![2, 0xffff] },
            RfntBuildMap::Scan { pairs: vec![(0x43, 4), (0x5f, 3)] },
        ],
        encoding: None,
    })
}

// RFNT

#[test]
fn parses_finf_tglp_cwdh_and_all_three_cmap_methods() {
    let f = parse_rfnt(&make_font()).unwrap();
    assert_eq!(f.magic, "RFNT");
    assert_eq!(f.version, 0x0104);
    assert_eq!((f.cell_width, f.cell_height, f.baseline, f.line_feed, f.ascent), (6, 8, 7, 10, 7));
    assert_eq!(f.sheet_format_name, "I4");
    assert_eq!(f.sheets.len(), 2);
    // `Object.fromEntries` compared with an object: the same pairs, in any order.
    let mut pairs: Vec<(u32, u32)> = f.code_to_glyph.iter().map(|(c, g)| (*c, *g)).collect();
    pairs.sort();
    assert_eq!(pairs, [(0x20, 2), (0x41, 0), (0x42, 1), (0x43, 4), (0x5f, 3)]);
    assert_eq!(f.widths.get(&3), Some(&CharWidth { left: -1, glyph_width: 6, char_width: 5 }));
    assert_eq!(code_to_unicode(&f, 0x41), Some(0x41));
}

#[test]
fn locates_glyph_cells_with_the_1_pixel_gutter_and_across_sheets() {
    let f = parse_rfnt(&make_font()).unwrap();
    assert_eq!(glyph_cell(&f, 0), GlyphCell { sheet: 0.0, x: 0.0, y: 0.0 });
    assert_eq!(glyph_cell(&f, 1), GlyphCell { sheet: 0.0, x: 7.0, y: 0.0 });
    assert_eq!(glyph_cell(&f, 3), GlyphCell { sheet: 0.0, x: 7.0, y: 9.0 });
    assert_eq!(glyph_cell(&f, 4), GlyphCell { sheet: 1.0, x: 0.0, y: 0.0 });
    let sheet = decode_sheet(&f, 0).unwrap();
    assert_eq!(sheet[(SHEET_W + 1) * 4 + 3], 255);
    assert_eq!(sheet[3], 0);
}

#[test]
fn maps_cp1252_codes_to_unicode() {
    let mut f = parse_rfnt(&make_font()).unwrap();
    f.encoding = font_encoding::CP1252;
    assert_eq!(code_to_unicode(&f, 0x80), Some(0x20ac));
    assert_eq!(code_to_unicode(&f, 0xe9), Some(0xe9));
}

// RFNT -> TrueType

fn min(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::INFINITY, f64::min)
}

fn max(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::NEG_INFINITY, f64::max)
}

#[test]
fn writes_a_ttf_with_correct_cmap_advances_and_outline_winding() {
    let upp = UNITS_PER_PIXEL;
    let f = parse_rfnt(&make_font()).unwrap();
    let conv = convert_rfnt(&f, &ConvertOptions::new("Test Font")).unwrap();
    let ttf = read_ttf(&conv.ttf).unwrap();
    assert_eq!(ttf.family_name, "Test Font");
    assert_eq!(ttf.units_per_em, CELL_H as u32 * upp);
    // Whole-font checksum must be 0xB1B0AFBA once checkSumAdjustment is applied.
    assert_eq!(ttf_checksum(&conv.ttf), 0xb1b0afba);
    for (tag, t) in &ttf.tables {
        if tag != "head" {
            assert_eq!(ttf_checksum(&conv.ttf[t.offset as usize..(t.offset + t.length) as usize]), t.checksum);
        }
    }
    let g_a = ttf.glyph_for(0x41).unwrap();
    let g_b = ttf.glyph_for(0x42).unwrap();
    let g_space = ttf.glyph_for(0x20).unwrap();
    let g_c = ttf.glyph_for(0x43).unwrap();
    assert!([g_a, g_b, g_space, g_c].iter().all(|g| *g > 0));
    assert_eq!(ttf.glyph_for(0x21).unwrap(), 0);
    assert_eq!(ttf.advance(g_a).unwrap(), 6 * upp);
    assert_eq!(ttf.advance(g_b).unwrap(), 7 * upp);
    assert_eq!(ttf.advance(g_space).unwrap(), 3 * upp);
    assert!(ttf.contours(g_space).unwrap().is_empty());

    let a = ttf.contours(g_a).unwrap();
    assert_eq!(a.len(), 1);
    assert!(signed_area(&a[0]) < 0.0); // clockwise outer contour (y up)
    // 4x6 block at x 1..5, rows 1..7 of the cell, baseline 7 => y from 0 to 6 pixels; edges at the 50% iso-line.
    assert_eq!(min(a[0].iter().map(|p| p.x)), (upp) as f64);
    assert_eq!(max(a[0].iter().map(|p| p.x)), (5 * upp) as f64);
    assert_eq!(min(a[0].iter().map(|p| p.y)), 0.0);
    assert_eq!(max(a[0].iter().map(|p| p.y)), (6 * upp) as f64);

    let b = ttf.contours(g_b).unwrap();
    assert_eq!(b.len(), 2);
    let mut areas: Vec<f64> = b.iter().map(|c| signed_area(c)).collect();
    areas.sort_by(|p, q| q.abs().partial_cmp(&p.abs()).unwrap());
    assert!(areas[0] < 0.0);
    assert!(areas[1] > 0.0); // hole runs the other way

    // Glyph from the second sheet, with a left bearing of +1 pixel: bar at x 2..4 => 3..5.
    let c = ttf.contours(g_c).unwrap();
    assert_eq!(min(c[0].iter().map(|p| p.x)), (3 * upp) as f64);
}

#[test]
fn exports_glyph_sheets_and_metrics() {
    let f = parse_rfnt(&make_font()).unwrap();
    let conv = convert_rfnt(&f, &ConvertOptions::new("T")).unwrap();
    assert_eq!(conv.sheets.len(), 2);
    let png = decode_png(&conv.sheets[1]).unwrap();
    assert_eq!((png.width as usize, png.height as usize), (SHEET_W, SHEET_H));
    assert_eq!(conv.metrics.sheet_files, ["sheet_0.png", "sheet_1.png"]);
    let c = conv.metrics.glyphs.iter().find(|g| g.code == 'C' as u32).unwrap();
    assert_eq!((c.index, c.sheet, c.x, c.y, c.left, c.char_width), (4, 1.0, 0.0, 0.0, 1, 4));
    assert_eq!(conv.glyph_count, 1 + 5);
}
