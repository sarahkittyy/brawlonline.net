//! The extraction from the real game files on the development machine. Skipped when they are absent.
//! Override the locations with BRAWL_DISC_FOLDER, BRAWL_ISO, DOLPHIN_TOOL and PPLUS_SD_RAW.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use ppo_brawl_assets::extract::{
    extract_brawl_assets, keep_sd_files, AssetManifest, DiscInput, ExtractOptions, KeepSdFilesOptions,
};
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::font::ttf::read_ttf;
use ppo_brawl_assets::formats::brres::decode_tex0;
use ppo_brawl_assets::formats::container::{find_fonts, find_textures};
use ppo_brawl_assets::formats::rfnt::{parse_rfnt, CharWidth};
use ppo_brawl_assets::png::decode_png;
use ppo_brawl_assets::sources::{DiscFolderSource, DiscIsoOptions, DiscIsoSource, FileData, GameFileSource};

use crate::common::{path_text as text, TempDir};

fn env(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

fn disc() -> String {
    env("BRAWL_DISC_FOLDER", "D:/code/pm_rollback/game/rev1-extract/DATA/files")
}
fn iso() -> String {
    env("BRAWL_ISO", "D:/code/pm_rollback/game/SSBB_NTSC.iso")
}
fn tool() -> String {
    env("DOLPHIN_TOOL", "D:/code/pm_rollback/dolphin/build/release/x64/Binaries/DolphinTool.exe")
}
fn sd() -> String {
    env("PPLUS_SD_RAW", "D:/code/pm_rollback/run/template-user/Wii/sd.raw")
}

fn has_disc() -> bool {
    Path::new(&disc()).join("menu2").join("mu_menumain_en.pac").exists()
}
fn has_iso() -> bool {
    Path::new(&iso()).exists() && Path::new(&tool()).exists()
}
fn has_sd() -> bool {
    Path::new(&sd()).exists()
}

/// `describe.skipIf`: the case is left out, with a line saying so.
fn skipped(skip: bool, what: &str) -> bool {
    if skip {
        eprintln!("skipped: {what} (the game files are not on this machine)");
    }
    skip
}

fn disc_file(rel: &str) -> FileData {
    let mut src = DiscFolderSource::open(&disc()).unwrap();
    src.read(rel).unwrap().unwrap()
}

struct Stats {
    colours: usize,
    has_transparent: bool,
    has_opaque: bool,
}

fn stats(rgba: &[u8]) -> Stats {
    let mut alphas: HashSet<u8> = HashSet::new();
    let mut colours: HashSet<u32> = HashSet::new();
    for p in rgba.chunks_exact(4) {
        alphas.insert(p[3]);
        colours.insert(((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32);
    }
    Stats { colours: colours.len(), has_transparent: alphas.contains(&0), has_opaque: alphas.contains(&255) }
}

fn extract(sd_raw_path: Option<&str>, cache_dir: &Path) -> AssetManifest {
    extract_brawl_assets(ExtractOptions {
        disc: Some(DiscInput::Folder { path: disc() }),
        sd_raw_path: sd_raw_path.map(str::to_string),
        cache_dir: text(cache_dir),
        ..Default::default()
    })
    .unwrap()
}

fn keys(v: &serde_json::Value) -> Vec<String> {
    let mut keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    keys.sort();
    keys
}

// describe.skipIf(!hasDisc): "real disc files"

#[test]
fn decodes_every_texture_in_the_title_character_select_and_common_archives() {
    if skipped(!has_disc(), "real disc files") {
        return;
    }
    let mut counts: HashMap<String, u32> = HashMap::new();
    for rel in ["menu2/sc_title_en.pac", "menu2/sc_selcharacter_en.pac", "system/common3_en.pac"] {
        for t in find_textures(&disc_file(rel)).unwrap() {
            let img = decode_tex0(&t.tex, t.palette.as_ref()).unwrap();
            assert_eq!(img.rgba.len(), (t.tex.width * t.tex.height * 4) as usize);
            *counts.entry(t.tex.format_name.clone()).or_default() += 1;
        }
    }
    for f in ["I4", "I8", "IA4", "IA8", "RGB565", "RGB5A3", "RGBA8", "C4", "C8", "CMPR"] {
        assert!(counts.get(f).copied().unwrap_or(0) > 0, "{f}");
    }
}

#[test]
fn decodes_cmpr_and_rgb5a3_character_art_with_real_alpha_and_colour() {
    if skipped(!has_disc(), "real disc files") {
        return;
    }
    let tex = find_textures(&disc_file("menu2/sc_title_en.pac")).unwrap();
    for name in ["bil_mario", "bil_donkey"] {
        let t = tex.iter().find(|x| x.tex.name == name).unwrap();
        let s = stats(&decode_tex0(&t.tex, t.palette.as_ref()).unwrap().rgba);
        assert!(s.has_transparent && s.has_opaque, "{name}");
        assert!(s.colours > 500, "{name}");
    }
}

#[test]
fn parses_the_system_fonts() {
    if skipped(!has_disc(), "real disc files") {
        return;
    }
    let fonts = find_fonts(&disc_file("system/font/font_latin1.arc")).unwrap();
    let f = parse_rfnt(&fonts[0].1).unwrap();
    assert_eq!((f.cell_width, f.cell_height, f.baseline, f.sheet_format_name.as_str()), (34, 40, 35, "I4"));
    assert_eq!(f.code_to_glyph.get(&0x41), Some(&33));
    assert_eq!(f.widths.get(&33), Some(&CharWidth { left: 1, glyph_width: 25, char_width: 26 }));
}

// describe.skipIf(!hasSd): "real P+ SD card image"

#[test]
fn reads_the_project_tree_from_sd_raw() {
    if skipped(!has_sd(), "real P+ SD card image") {
        return;
    }
    let mut img = FatImage::open(&sd()).unwrap();
    assert_eq!(img.fat_type, 32);
    let pf: Vec<String> = img.readdir("/Project+/pf").unwrap().into_iter().map(|e| e.name).collect();
    for wanted in ["menu2", "system", "info2"] {
        assert!(pf.iter().any(|n| n == wanted), "{wanted}");
    }
    let stock = img.read_file("/Project+/pf/menu/common/StockFaceTex.brres").unwrap();
    assert_eq!(&stock[..4], b"bres");
    img.close().unwrap();
}

// describe.skipIf(!hasDisc || !hasSd): "full extraction (disc folder + sd.raw)"

#[test]
fn produces_every_role_and_the_p_roster() {
    if skipped(!has_disc() || !has_sd(), "full extraction (disc folder + sd.raw)") {
        return;
    }
    let tmp = TempDir::new("brawl-integration-");
    let cache_dir = tmp.join("full");
    let m = extract(Some(&sd()), &cache_dir);
    assert_eq!(m.missing(), Vec::<&str>::new());
    assert_eq!(keys(&m["textures"]), ["background", "backgroundTile", "button", "buttonSelected", "cursor", "panel"]);
    assert_eq!(keys(&m["fonts"]), ["menuFont", "smallFont", "titleFont"]);
    for key in ["mario", "roy", "mewtwo", "knuckles", "wario_man", "sonic"] {
        assert_eq!(m["stocks"][key]["origin"], "sd", "{key}");
    }
    assert!(m["stocks"].get("pokemon_trainer").is_none());
    // P+'s 53 ITEM SWITCH icons (ppo_common::items), 64x64 apart from one 56x56.
    assert_eq!(keys(&m["items"]).len(), 53);
    assert_eq!(m["items"]["36"]["name"], "Smoke Ball");
    let file = |rel: &serde_json::Value| {
        let mut p = cache_dir.clone();
        p.extend(rel.as_str().unwrap().split('/'));
        std::fs::read(p).unwrap()
    };
    let smash_ball = decode_png(&file(&m["items"]["0"]["file"])).unwrap();
    assert_eq!((smash_ball.width, smash_ball.height), (64, 64));
    let button = decode_png(&file(&m["textures"]["button"]["file"])).unwrap();
    assert_eq!((button.width, button.height), (48, 48));
    let ttf = read_ttf(&file(&m["fonts"]["menuFont"]["file"])).unwrap();
    assert_eq!(ttf.advance(ttf.glyph_for(0x41).unwrap()).unwrap(), 26 * 64);
    assert_eq!(ttf.contours(ttf.glyph_for(0x6f).unwrap()).unwrap().len(), 2); // "o" has a hole
}

// describe.skipIf(!hasDisc || !hasSd): "the look's files kept from the card (keepSdFiles)"

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn extracts_the_same_look_from_the_kept_files_as_from_the_card() {
    if skipped(!has_disc() || !has_sd(), "the look's files kept from the card (keepSdFiles)") {
        return;
    }
    let tmp = TempDir::new("brawl-integration-");
    let kept = tmp.join("kept-card");
    let r = keep_sd_files(&KeepSdFilesOptions {
        disc: Some(DiscInput::Folder { path: disc() }),
        sd_raw_path: sd(),
        dest_dir: text(&kept),
        tmp_dir: None,
    })
    .unwrap();
    assert!(r.files > 0);
    assert!(r.bytes < 200 * 1024 * 1024);
    let from_card = extract(Some(&sd()), &tmp.join("from-card"));
    let from_kept = extract(Some(&text(&kept)), &tmp.join("from-kept"));
    let look = |m: &AssetManifest| {
        let mut rest = m.0.clone();
        rest.shift_remove("extractedAt");
        rest.shift_remove("sources");
        rest
    };
    ppo_common::assert_json_eq!(look(&from_kept), look(&from_card));
    for t in from_card["textures"].as_object().unwrap().values() {
        let read = |folder: &str| {
            let mut p = tmp.join(folder);
            p.extend(t["file"].as_str().unwrap().split('/'));
            std::fs::read(p).unwrap()
        };
        assert_eq!(read("from-kept"), read("from-card"));
    }
}

#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn keeps_the_card_s_files_without_a_disc_too_all_but_the_sound_effects() {
    if skipped(!has_disc() || !has_sd(), "the look's files kept from the card (keepSdFiles)") {
        return;
    }
    let tmp = TempDir::new("brawl-integration-");
    let kept = tmp.join("kept-no-disc");
    let r = keep_sd_files(&KeepSdFilesOptions { disc: None, sd_raw_path: sd(), dest_dir: text(&kept), tmp_dir: None })
        .unwrap();
    assert!(r.files > 0);
    let from_kept = extract(Some(&text(&kept)), &tmp.join("no-disc-look"));
    assert_eq!(from_kept["textures"]["background"]["origin"], "sd");
    assert_eq!(from_kept["stocks"]["roy"]["origin"], "sd");
    assert!(!keys(&from_kept["stages"]).is_empty());
}

// describe.skipIf(!hasIso): "ISO through DolphinTool"

#[test]
fn extracts_a_single_file_from_the_disc_image() {
    if skipped(!has_iso(), "ISO through DolphinTool") {
        return;
    }
    let mut src =
        DiscIsoSource::open(DiscIsoOptions { iso_path: iso(), dolphin_tool_path: tool(), tmp_dir: None, exec: None })
            .unwrap();
    let font = src.read("system/font/font_hira.brfnt").unwrap().unwrap();
    assert_eq!(&font[..4], b"RFNT");
    assert_eq!(src.read("system/font/does_not_exist.brfnt").unwrap(), None);
    src.close().unwrap();
}
