//! formats/lz77, gx, arc, u8, brres and container against tests/golden/formats.json.

use ppo_brawl_assets::formats::arc::{parse_arc, ArcArchive};
use ppo_brawl_assets::formats::brres::{
    decode_tex0, list_brres_textures, parse_brres, Brres, Plt0Info, Tex0Info,
};
use ppo_brawl_assets::formats::container::{find_fonts, find_textures, kind_of, walk, walk_from, ContainerNode};
use ppo_brawl_assets::formats::gx::{decode_gx, decode_palette, gx_image_size, is_paletted};
use ppo_brawl_assets::formats::lz77::{decompress, detect_compression};
use ppo_brawl_assets::formats::u8::parse_u8;
use ppo_brawl_assets::Result;
use serde_json::{json, Value};

use crate::common::{self, digest, Fixtures};

pub fn arc_json(a: &ArcArchive) -> Value {
    json!({
        "name": a.name,
        "entries": a.entries.iter().map(|e| json!({
            "name": e.name,
            "type": e.r#type,
            "typeName": e.type_name,
            "fileIndex": e.file_index,
            "groupIndex": e.group_index,
            "redirectIndex": e.redirect_index,
            "data": digest(&e.data),
        })).collect::<Vec<_>>(),
    })
}

pub fn brres_json(b: &Brres) -> Value {
    json!({
        "files": b.files.iter().map(|f| json!({
            "folder": f.folder,
            "name": f.name,
            "tag": f.tag,
            "data": digest(&f.data),
        })).collect::<Vec<_>>(),
    })
}

pub fn tex_json(t: &Tex0Info) -> Value {
    json!({
        "name": t.name,
        "width": t.width,
        "height": t.height,
        "format": t.format,
        "formatName": t.format_name,
        "mipCount": t.mip_count,
        "hasPalette": t.has_palette,
        "pixels": digest(&t.pixels),
    })
}

pub fn plt_json(p: &Plt0Info) -> Value {
    json!({ "name": p.name, "format": p.format, "count": p.count, "data": digest(&p.data) })
}

/// A texture and, when it has one, its palette: an absent palette is an absent key.
fn with_palette(mut v: Value, palette: Option<&Plt0Info>) -> Value {
    if let Some(p) = palette {
        v["palette"] = plt_json(p);
    }
    v
}

fn node_json(n: &ContainerNode) -> Value {
    json!({ "path": n.path, "kind": n.kind.name(), "data": digest(&n.data), "compressed": n.compressed })
}

fn attempt(r: Result<Value>) -> Value {
    match r {
        Ok(v) => json!({ "ok": v }),
        Err(e) => json!({ "error": e.message }),
    }
}

fn textures(b: &[u8]) -> Result<Value> {
    let list = list_brres_textures(&parse_brres(b)?)?;
    Ok(Value::Array(
        list.iter()
            .map(|t| {
                let decoded = attempt(decode_tex0(&t.tex, t.palette.as_ref()).map(|d| {
                    json!({ "width": d.width, "height": d.height, "rgba": digest(&d.rgba) })
                }));
                with_palette(json!({ "tex": tex_json(&t.tex), "decoded": decoded }), t.palette.as_ref())
            })
            .collect(),
    ))
}

fn walked(b: &[u8]) -> Result<Value> {
    let kind = kind_of(b).name();
    let nodes = walk(b).collect::<Result<Vec<_>>>()?;
    let based = walk_from(b, "base").collect::<Result<Vec<_>>>()?;
    let textures = find_textures(b)?;
    let fonts = find_fonts(b)?;
    Ok(json!({
        "kind": kind,
        "nodes": nodes.iter().map(node_json).collect::<Vec<_>>(),
        "based": based.iter().map(|n| n.path.clone()).collect::<Vec<_>>(),
        "textures": textures.iter().map(|t| with_palette(
            json!({ "path": t.path, "brresPath": t.brres_path, "tex": tex_json(&t.tex) }),
            t.palette.as_ref(),
        )).collect::<Vec<_>>(),
        "fonts": fonts.iter().map(|(path, data)| json!({ "path": path, "data": digest(data) })).collect::<Vec<_>>(),
    }))
}

fn run(fx: &Fixtures, case: &Value) -> Option<String> {
    let int = |key: &str| case[key].as_i64().unwrap();
    let input = || fx.build(&case["in"]);
    let built = |b: &[u8]| -> Option<String> {
        match case.get("built") {
            Some(d) if *d != digest(b) => Some(format!("built {}, expected {}", digest(b), d)),
            _ => None,
        }
    };
    let kind_differs = |b: &[u8]| -> Option<String> {
        let kind = case.get("kind")?;
        let got = detect_compression(b).map(|k| k.name());
        (kind.as_str() != got).then(|| format!("detectCompression gave {got:?}, expected {kind}"))
    };
    match case["fn"].as_str().unwrap() {
        "compress" => {
            let c = input();
            if digest(&c) != case["out"] {
                return Some(format!("compressed to {}, expected {}", digest(&c), case["out"]));
            }
            if let Some(why) = kind_differs(&c) {
                return Some(why);
            }
            let back = decompress(&c).map(|b| digest(&b));
            (back.as_ref().ok() != Some(&case["back"])).then(|| format!("decompressed to {back:?}"))
        }
        "decompress" => {
            let b = input();
            kind_differs(&b).or_else(|| common::differs(&case["out"], decompress(&b).map(|d| digest(&d))))
        }
        "gxImageSize" => {
            let format = int("format") as u32;
            if is_paletted(format) != case["paletted"].as_bool().unwrap() {
                return Some("isPaletted differs".to_string());
            }
            let dims = [(0, 0), (1, 1), (4, 4), (5, 3), (8, 8), (9, 8), (13, 21), (64, 32), (100, 37)];
            let outs = case["out"].as_array().unwrap();
            dims.iter()
                .zip(outs)
                .find_map(|((w, h), out)| common::differs(out, gx_image_size(format, *w, *h).map(|n| json!(n))))
        }
        "decodePalette" => common::differs(
            &case["out"],
            decode_palette(&input(), int("format") as u32, int("count") as usize).map(|p| digest(&p)),
        ),
        "decodeGx" => {
            let palette = match &case["palette"] {
                Value::Null => None,
                p => Some(
                    decode_palette(&fx.build(&p["in"]), p["format"].as_i64().unwrap() as u32, p["count"].as_i64().unwrap() as usize)
                        .unwrap(),
                ),
            };
            common::differs(
                &case["out"],
                decode_gx(int("format") as u32, &input(), int("w") as usize, int("h") as usize, palette.as_deref())
                    .map(|p| digest(&p)),
            )
        }
        "parseArc" => {
            let b = input();
            built(&b).or_else(|| common::differs(&case["out"], parse_arc(&b).map(|a| arc_json(&a))))
        }
        "parseU8" => {
            let b = input();
            built(&b).or_else(|| {
                common::differs(
                    &case["out"],
                    parse_u8(&b).map(|files| {
                        Value::Array(files.iter().map(|f| json!({ "path": f.path, "data": digest(&f.data) })).collect())
                    }),
                )
            })
        }
        "parseBrres" => {
            let b = input();
            built(&b).or_else(|| common::differs(&case["out"], parse_brres(&b).map(|r| brres_json(&r))))
        }
        "textures" => common::differs(&case["out"], textures(&input())),
        "walk" => {
            let b = input();
            built(&b).or_else(|| common::differs(&case["out"], walked(&b)))
        }
        other => Some(format!("no such function here: {other}")),
    }
}

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn formats_give_what_was_recorded() {
    common::run_cases("formats.json", run);
}
