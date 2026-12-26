//! The extraction of the launcher's look from a disc and an SD card, and the files kept from the card.

use ppo_brawl_assets::catalog::{stock_texture_name, Origin};
use ppo_brawl_assets::extract::{
    extract_brawl_assets, read_manifest, run_extraction, DiscInput, ExtractOptions, RunOptions,
};
use ppo_brawl_assets::font::ttf::read_ttf;
use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
use ppo_brawl_assets::formats::brres::{build_brres, build_plt0, build_tex0};
use ppo_brawl_assets::formats::gx::{gx_format, palette_format};
use ppo_brawl_assets::formats::lz77::compress_lz77;
use ppo_brawl_assets::formats::rfnt::{build_rfnt, CharWidth, RfntBuildInput, RfntBuildMap};
use ppo_brawl_assets::node_path;
use ppo_brawl_assets::png::decode_png;
use ppo_brawl_assets::sources::{DiscFolderSource, GameFileSource};
use serde_json::json;

use crate::common::{path_text as text, write_under, FakeSource, TempDir};

/// A synthetic "disc" with just enough structure for the catalog: no Nintendo data involved.
pub fn make_synthetic_disc(root: &std::path::Path) -> String {
    let files = root.join("DATA").join("files");
    let ia4 = vec![0xf8u8; (48 / 8) * (48 / 4) * 32];
    let button = build_brres(&[("MenCmn00", build_tex0(gx_format::IA4, 48, 48, &ia4))], &[]);
    let menumain = build_arc(
        "mu_menumain",
        &[
            ArcBuildFile { r#type: 1, file_index: 0, data: b"misc" },
            ArcBuildFile { r#type: 1, file_index: 4, data: &compress_lz77(&button, false) },
        ],
    );
    write_under(&files.join("menu2").join("mu_menumain_en.pac"), &compress_lz77(&menumain, false));
    let sheet = vec![0xffu8; 192];
    let font = build_rfnt(&RfntBuildInput {
        cell_width: 6,
        cell_height: 8,
        baseline: 7,
        ascent: 7,
        line_feed: 9,
        sheet_format: gx_format::I4 as u16,
        sheet_row: 2,
        sheet_line: 2,
        sheet_width: 16,
        sheet_height: 24,
        sheets: vec![sheet[..192].to_vec()],
        widths: vec![
            CharWidth { left: 0, glyph_width: 6, char_width: 7 },
            CharWidth { left: 0, glyph_width: 0, char_width: 3 },
        ],
        maps: vec![RfntBuildMap::Direct { begin: 0x41, end: 0x41, base: 0 }],
        encoding: None,
    });
    write_under(&files.join("system").join("font").join("font_latin1.arc"), &compress_lz77(&font, false));
    let c4 = vec![0x11u8; 32 * 16];
    let mario = stock_texture_name(Origin::Disc, 0, 1);
    let snake = stock_texture_name(Origin::Disc, 45, 1);
    let stocks = build_brres(
        &[
            (mario.as_str(), build_tex0(gx_format::C4, 32, 32, &c4)),
            (snake.as_str(), build_tex0(gx_format::C4, 32, 32, &c4)),
        ],
        &[
            (mario.as_str(), build_plt0(palette_format::RGB5A3, &[0, 0xfc00])),
            (snake.as_str(), build_plt0(palette_format::RGB5A3, &[0, 0x83e0])),
        ],
    );
    write_under(&files.join("menu").join("common").join("StockFaceTex_en.brres"), &stocks);
    text(root)
}

fn read(cache_dir: &str, rel: &str) -> Vec<u8> {
    let mut all = vec![cache_dir];
    all.extend(rel.split('/'));
    std::fs::read(node_path::join(&all)).unwrap()
}

// describe: "extractBrawlAssets (synthetic disc)"

#[test]
fn extracts_what_exists_records_what_is_missing_and_writes_a_manifest() {
    let tmp = TempDir::new("brawl-extract-test-");
    let disc = make_synthetic_disc(&tmp.join("disc"));
    let cache_dir = text(&tmp.join("cache"));
    let mut progress: Vec<f64> = Vec::new();
    let mut on_progress = |done: u32, total: u32, _label: &str| progress.push(done as f64 / total as f64);
    let manifest = extract_brawl_assets(ExtractOptions {
        disc: Some(DiscInput::Folder { path: disc }),
        cache_dir: cache_dir.clone(),
        on_progress: Some(&mut on_progress),
        ..Default::default()
    })
    .unwrap();
    assert_eq!(progress.last(), Some(&1.0));
    assert_eq!(manifest["schemaVersion"], 1);
    ppo_common::assert_json_eq!(
        manifest["textures"]["button"],
        json!({
            "file": "textures/button.png",
            "width": 48,
            "height": 48,
            "origin": "disc",
            "archive": "menu2/mu_menumain_en.pac",
            "entry": "MiscData[4]",
            "texture": "MenCmn00",
            "format": "IA4",
            "greyscale": true,
            "slice": { "top": 16, "right": 16, "bottom": 16, "left": 16 },
        })
    );
    let png = decode_png(&read(&cache_dir, "textures/button.png")).unwrap();
    assert_eq!(png.rgba[..4], [0x88, 0x88, 0x88, 0xff]);

    let menu_font = &manifest["fonts"]["menuFont"];
    assert_eq!(
        (&menu_font["family"], &menu_font["origin"], &menu_font["glyphCount"]),
        (&json!("BrawlMenu"), &json!("disc"), &json!(2))
    );
    let ttf = read_ttf(&read(&cache_dir, menu_font["file"].as_str().unwrap())).unwrap();
    assert_eq!(ttf.advance(ttf.glyph_for(0x41).unwrap()).unwrap(), 7 * 64);
    let exists = |rel: &str| {
        let mut all = vec![cache_dir.as_str()];
        all.extend(rel.split('/'));
        std::path::Path::new(&node_path::join(&all)).exists()
    };
    assert!(exists(menu_font["metrics"].as_str().unwrap()));
    assert!(menu_font["sheets"].as_array().unwrap().iter().all(|s| exists(s.as_str().unwrap())));

    let mut stocks: Vec<&String> = manifest["stocks"].as_object().unwrap().keys().collect();
    stocks.sort();
    assert_eq!(stocks, ["mario", "snake"]);
    let mario = decode_png(&read(&cache_dir, manifest["stocks"]["mario"]["file"].as_str().unwrap())).unwrap();
    assert_eq!(mario.rgba[..4], [255, 0, 0, 255]);

    for wanted in ["texture:background", "texture:panel", "font:titleFont", "stock:luigi"] {
        assert!(manifest.missing().contains(&wanted), "{wanted}");
    }
    // P+-only characters are not expected without an SD card
    assert!(!manifest.missing().contains(&"stock:roy"));
    assert_eq!(read_manifest(&cache_dir), Some(manifest));
}

#[test]
fn prefers_the_sd_copy_of_a_file_when_it_contains_the_texture() {
    let tmp = TempDir::new("brawl-extract-test-");
    let mut disc = DiscFolderSource::open(&make_synthetic_disc(&tmp.join("disc2"))).unwrap();
    let ia4 = vec![0xf3u8; (48 / 8) * (48 / 4) * 32];
    let sd_brres = build_brres(&[("MenCmn00", build_tex0(gx_format::IA4, 48, 48, &ia4))], &[]);
    // P+ reorders archives: the texture lives in a different entry on the SD.
    let sd_arc = build_arc("mu_menumain", &[ArcBuildFile { r#type: 1, file_index: 7, data: &sd_brres }]);
    let mut sd = FakeSource::sd("fake-sd", &[("menu2/mu_menumain.pac", sd_arc)]);
    let cache_dir = text(&tmp.join("cache2"));
    let manifest =
        run_extraction(&mut disc, Some(&mut sd as &mut dyn GameFileSource), RunOptions::new(&cache_dir)).unwrap();
    assert_eq!(manifest["sources"]["sd"], "fake-sd");
    let button = &manifest["textures"]["button"];
    assert_eq!(
        (&button["origin"], &button["archive"], &button["entry"]),
        (&json!("sd"), &json!("menu2/mu_menumain.pac"), &json!("MiscData[7]"))
    );
    let png = decode_png(&read(&cache_dir, "textures/button.png")).unwrap();
    assert_eq!(png.rgba[..4], [0x33, 0x33, 0x33, 0xff]);
    // Fonts are not on this fake SD, so they come from the disc.
    assert_eq!(manifest["fonts"]["menuFont"]["origin"], "disc");
    assert!(manifest.missing().contains(&"stock:roy"));
}

/// A card's own StockFaceTex (bug report #1056): one icon that can't be read left every character after it without one.
#[test]
fn a_stock_icon_that_cannot_be_read_costs_only_itself() {
    let tmp = TempDir::new("brawl-extract-test-");
    let mut disc = DiscFolderSource::open(&make_synthetic_disc(&tmp.join("disc"))).unwrap();
    let c4 = vec![0x11u8; 32 * 16];
    let name = |id, costume| stock_texture_name(Origin::Sd, id, costume);
    let (mario, luigi, roy, roy2, sonic) = (name(0, 1), name(8, 1), name(39, 1), name(39, 2), name(46, 1));
    let tex = || build_tex0(gx_format::C4, 32, 32, &c4);
    let plt = || build_plt0(palette_format::RGB5A3, &[0, 0x801f]);
    // Mario's, Luigi's and Roy's first have no palette: Mario has the disc's, Roy a second costume, Luigi nothing.
    let stocks = build_brres(
        &[(&mario, tex()), (&luigi, tex()), (&roy, tex()), (&roy2, tex()), (&sonic, tex())],
        &[(&roy2, plt()), (&sonic, plt())],
    );
    let mut sd = FakeSource::sd("fake-sd", &[("menu/common/StockFaceTex.brres", stocks)]);
    let cache_dir = text(&tmp.join("cache"));
    let manifest =
        run_extraction(&mut disc, Some(&mut sd as &mut dyn GameFileSource), RunOptions::new(&cache_dir)).unwrap();
    let origin = |key: &str| manifest["stocks"][key]["origin"].as_str();
    assert_eq!(
        ["mario", "luigi", "roy", "snake", "sonic"].map(origin),
        [Some("disc"), None, Some("sd"), Some("disc"), Some("sd")]
    );
    let roy = decode_png(&read(&cache_dir, manifest["stocks"]["roy"]["file"].as_str().unwrap())).unwrap();
    assert_eq!(roy.rgba[..4], [0, 0, 255, 255]);
    assert!(manifest.missing().contains(&"stock:luigi"));
    assert!(!manifest.missing().contains(&"stocks"));
    let warnings = manifest["warnings"].to_string();
    assert!(warnings.contains("stock luigi: sd:InfStc.0401: TEX0 InfStc.0401: palette required for C4"), "{warnings}");
}

/// Textures that share pixels, the first's section ending with its header: the game reads the pixels all the same.
#[test]
fn a_texture_s_pixels_are_read_past_the_end_of_its_section() {
    use ppo_brawl_assets::formats::brres::{decode_tex0, list_brres_textures, parse_brres};
    let i4 = vec![0xf0u8; 32 * 16];
    let mut header = build_tex0(gx_format::I4, 32, 32, &i4);
    header.truncate(0x40);
    header[4..8].copy_from_slice(&0x40u32.to_be_bytes());
    header[0x10..0x14].copy_from_slice(&0x80u32.to_be_bytes());
    let file = build_brres(&[("shared", header), ("whole", build_tex0(gx_format::I4, 32, 32, &i4))], &[]);
    let textures = list_brres_textures(&parse_brres(&file).unwrap()).unwrap();
    let pixels = |n: usize| decode_tex0(&textures[n].tex, None).unwrap().rgba;
    assert_eq!(pixels(0), pixels(1));
}

/// keepSdFiles replaces `dest_dir` with `rm(destDir, { recursive: true, force: true })`, libuv's calls
/// (ppo-common's `node_fs::rm_blocking`): a file of the old folder another program holds open shared
/// for delete is left pending, so the folder's rmdir fails with ENOTEMPTY and keepSdFiles with it
/// (Rust's own delete would free the name at once and the folder would be replaced). Closed, it is
/// replaced.
#[cfg(windows)]
#[test]
fn does_not_replace_the_kept_files_while_another_program_holds_one_open() {
    use ppo_brawl_assets::extract::{keep_sd_files, KeepSdFilesOptions};
    use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = TempDir::new("brawl-keep-held-");
    let card = text(&tmp.join("sd.raw"));
    make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
    let dest_dir = tmp.join("kept");
    let old = dest_dir.join("old").join("file.bin");
    write_under(&old, b"old");
    let options = KeepSdFilesOptions { disc: None, sd_raw_path: card, dest_dir: text(&dest_dir), tmp_dir: Some(text(&tmp.join("scratch"))) };
    std::fs::create_dir_all(tmp.join("scratch")).unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&old).unwrap();
    let err = keep_sd_files(&options).unwrap_err();
    assert!(err.message.starts_with("ENOTEMPTY: directory not empty, rmdir '"), "{}", err.message);
    drop(held);
    keep_sd_files(&options).unwrap();
    assert!(!old.exists());
    assert!(dest_dir.is_dir());
}