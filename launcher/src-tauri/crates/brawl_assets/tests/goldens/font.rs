//! formats/rfnt, font/trace, font/ttf, font/convert and png against tests/golden/font.json.

use ppo_brawl_assets::font::convert::{convert_rfnt, ConvertOptions};
use ppo_brawl_assets::font::trace::{signed_area, simplify, trace_contours, Point};
use ppo_brawl_assets::font::ttf::{read_ttf, ttf_checksum, write_ttf};
use ppo_brawl_assets::formats::rfnt::{
    code_to_unicode, decode_sheet, glyph_cell, glyph_width, parse_rfnt, CharWidth, RfntFont,
};
use ppo_brawl_assets::png::{crc32, decode_png, encode_png};
use ppo_brawl_assets::Result;
use serde_json::{json, Value};

use crate::common::{self, digest, f64s, num, sha256, Fixtures};

fn attempt(r: Result<Value>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e.message }),
    }
}

fn width_json(w: &CharWidth) -> Value {
    json!({ "left": w.left, "glyphWidth": w.glyph_width, "charWidth": w.char_width })
}

pub fn font_json(f: &RfntFont) -> Value {
    json!({
        "magic": f.magic,
        "version": f.version,
        "fontType": f.font_type,
        "lineFeed": f.line_feed,
        "alterCharIndex": f.alter_char_index,
        "defaultWidth": width_json(&f.default_width),
        "encoding": f.encoding,
        "height": f.height,
        "width": f.width,
        "ascent": f.ascent,
        "cellWidth": f.cell_width,
        "cellHeight": f.cell_height,
        "baseline": f.baseline,
        "maxCharWidth": f.max_char_width,
        "sheetFormat": f.sheet_format,
        "sheetFormatName": f.sheet_format_name,
        "sheetCount": f.sheet_count,
        "sheetRow": f.sheet_row,
        "sheetLine": f.sheet_line,
        "sheetWidth": f.sheet_width,
        "sheetHeight": f.sheet_height,
        "sheets": f.sheets.iter().map(|s| digest(s)).collect::<Vec<_>>(),
        "widths": f.widths.iter().map(|(k, w)| json!([k, width_json(w)])).collect::<Vec<_>>(),
        "codeToGlyph": f.code_to_glyph.iter().map(|(k, g)| json!([k, g])).collect::<Vec<_>>(),
    })
}

fn parsed(b: &[u8]) -> Result<Value> {
    let f = parse_rfnt(b)?;
    let cells: Vec<Value> = [0u32, 1, 2, 5, 17, 1000]
        .iter()
        .map(|&g| {
            let c = glyph_cell(&f, g);
            json!([{ "sheet": num(c.sheet), "x": num(c.x), "y": num(c.y) }, width_json(&glyph_width(&f, g))])
        })
        .collect();
    let sheets: Vec<Value> =
        (0..f.sheets.len()).map(|i| attempt(decode_sheet(&f, i).map(|s| digest(&s)))).collect();
    let codes: Vec<Value> = f.code_to_glyph.keys().map(|&c| json!(code_to_unicode(&f, c))).collect();
    Ok(json!({ "font": font_json(&f), "cells": cells, "sheets": sheets, "codes": codes }))
}

fn flat(contours: &[Vec<Point>]) -> Vec<f64> {
    contours.iter().flatten().flat_map(|p| [p.x, p.y]).collect()
}

fn lengths(contours: &[Vec<Point>]) -> Value {
    json!(contours.iter().map(|c| c.len()).collect::<Vec<_>>())
}

fn read(b: &[u8], glyphs: u32, codes: &[u32]) -> Result<Value> {
    let t = read_ttf(b)?;
    let per_glyph: Vec<Value> = (0..glyphs)
        .map(|g| {
            attempt((|| {
                let contours = t.contours(g)?;
                Ok(json!({
                    "advance": t.advance(g)?,
                    "lengths": lengths(&contours),
                    "points": digest(&f64s(&flat(&contours))),
                }))
            })())
        })
        .collect();
    let per_code: Vec<Value> = codes.iter().map(|&c| attempt(t.glyph_for(c).map(|g| json!(g)))).collect();
    Ok(json!({
        "tables": t.tables.iter().map(|(tag, t)| json!([tag, {
            "offset": t.offset,
            "length": t.length,
            "checksum": t.checksum,
        }])).collect::<Vec<_>>(),
        "unitsPerEm": t.units_per_em,
        "numGlyphs": t.num_glyphs,
        "familyName": t.family_name,
        "checksum": ttf_checksum(b),
        "glyphs": per_glyph,
        "codes": per_code,
    }))
}

fn run(fx: &Fixtures, case: &Value) -> Option<String> {
    let int = |key: &str| case[key].as_i64().unwrap();
    let input = || fx.build(&case["in"]);
    let built = |b: &[u8]| -> Option<String> {
        match case.get("built") {
            Some(d) if *d != digest(b) => Some(format!("built {}, the original {}", digest(b), d)),
            _ => None,
        }
    };
    let out = &case["out"];
    match case["fn"].as_str().unwrap() {
        "rfnt" => {
            let b = input();
            built(&b).or_else(|| common::differs(out, parsed(&b)))
        }
        "codeToUnicode" => {
            let b = fx.build(&json!({ "fx": 0 }));
            let mut font = parse_rfnt(&b).unwrap();
            font.encoding = int("encoding") as u32;
            let mut table = Vec::with_capacity(0x40000);
            let mut mapped = 0;
            for code in 0..0x10000u32 {
                let u = code_to_unicode(&font, code);
                mapped += u.is_some() as i64;
                table.extend(u.unwrap_or(0xffff_ffff).to_le_bytes());
            }
            (mapped != int("mapped") || sha256(&table) != case["sha256"].as_str().unwrap())
                .then(|| format!("{mapped} codes have a Unicode, the original {}, or other ones", case["mapped"]))
        }
        "trace" => {
            let (w, h) = (int("w") as usize, int("h") as usize);
            let binary = case["binary"].as_bool().unwrap();
            let coverage: Vec<f32> = input()
                .iter()
                .map(|&v| if binary { (v > 127) as u8 as f32 } else { (v as f64 / 255.0) as f32 })
                .collect();
            let contours = trace_contours(&coverage, w, h, case["threshold"].as_f64().unwrap());
            let areas: Vec<f64> = contours.iter().map(|c| signed_area(c)).collect();
            let simplified: Vec<Value> = [0.06, 0.5, 0.0, 2.0]
                .iter()
                .map(|&tolerance| {
                    let s: Vec<Vec<Point>> = contours.iter().map(|c| simplify(c, tolerance)).collect();
                    json!({ "lengths": lengths(&s), "points": digest(&f64s(&flat(&s))) })
                })
                .collect();
            let got = json!({
                "lengths": lengths(&contours),
                "points": digest(&f64s(&flat(&contours))),
                "areas": digest(&f64s(&areas)),
                "simplified": simplified,
            });
            let want = json!({
                "lengths": case["lengths"],
                "points": case["points"],
                "areas": case["areas"],
                "simplified": case["simplified"],
            });
            (got != want).then(|| format!("gave {got}, the original {want}"))
        }
        "writeTtf" => common::differs(out, write_ttf(&common::ttf_font(&case["font"])).map(|b| digest(&b))),
        "ttf" => {
            let b = input();
            let codes: Vec<u32> = case["codes"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap() as u32).collect();
            built(&b).or_else(|| common::differs(out, read(&b, int("glyphs") as u32, &codes)))
        }
        "convert" => {
            let font = parse_rfnt(&input()).unwrap();
            let prefix = case.get("name").and_then(Value::as_str).map(str::to_string);
            let name = |n: usize| format!("{}{n}.png", prefix.clone().unwrap_or_default());
            let opts = ConvertOptions {
                family: case["family"].as_str().unwrap().to_string(),
                threshold: case.get("threshold").and_then(Value::as_f64),
                weight_class: case.get("weightClass").map(|v| v.as_i64().unwrap() as u32),
                sheet_file_name: if case["named"].as_bool().unwrap() { Some(&name) } else { None },
            };
            // The metrics as their text when the golden file holds it (one made with GOLDEN_FULL=1).
            let full = out["ok"]["metrics"].is_string();
            common::differs(
                out,
                convert_rfnt(&font, &opts).map(|c| {
                    let metrics = c.metrics.to_json();
                    json!({
                        "ttf": digest(&c.ttf),
                        "sheets": c.sheets.iter().map(|s| digest(s)).collect::<Vec<_>>(),
                        "metrics": if full { json!(metrics) } else { digest(metrics.as_bytes()) },
                        "glyphCount": c.glyph_count,
                    })
                }),
            )
        }
        "crc32" => {
            let got = crc32(&input(), int("start") as u32);
            (got as i64 != int("out")).then(|| format!("gave {got}, the original {}", case["out"]))
        }
        "encodePng" => {
            let data = input();
            let (w, h) = (int("w") as u32, int("h") as u32);
            let png = encode_png(w, h, &data);
            if let (Ok(png), Some(back)) = (&png, case.get("back")) {
                let d = decode_png(png).unwrap();
                if json!([d.width, d.height, digest(&d.rgba)]) != *back || d.rgba != data {
                    return Some("decodePng of it differs".to_string());
                }
            }
            common::differs(out, png.map(|b| digest(&b)))
        }
        other => Some(format!("no such function here: {other}")),
    }
}

#[test]
fn fonts_and_pictures_are_what_the_original_gives() {
    common::run_cases("font.json", run);
}
