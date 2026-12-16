//! The item icons from P+'s SD card.

use std::collections::HashMap;

use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use ppo_brawl_assets::items::{extract_item_icons, item_icon_texture, IconEntry, ITEM_ICON_ARCHIVE};
use ppo_brawl_assets::png::decode_png;
use ppo_brawl_assets::sources::GameFileSource;

use crate::common::FakeSource;

fn icon(file: &str, name: &str) -> IconEntry {
    IconEntry { file: file.to_string(), name: name.to_string() }
}

// describe: "item switch icons"

#[test]
fn names_the_textures_after_the_cell() {
    assert_eq!(item_icon_texture(0), "MenMainItem.01");
    assert_eq!(item_icon_texture(52), "MenMainItem.53");
}

#[test]
fn writes_one_png_per_cell_found_in_p_s_mu_menumain_pac() {
    let tex = |v: u8| build_tex0(gx_format::I8, 8, 4, &[v; 8 * 4]);
    let brres = build_brres(
        &[("MenMainItem.00", tex(1)), ("MenMainItem.01", tex(0x40)), ("MenMainItem.50", tex(0x80))],
        &[],
    );
    let mut written: HashMap<String, Vec<u8>> = HashMap::new();
    let arc = build_arc("mu_menumain", &[ArcBuildFile { r#type: 1, file_index: 14, data: &brres }]);
    let mut sd = FakeSource::sd("fake-sd", &[(ITEM_ICON_ARCHIVE, arc)]);
    let r = extract_item_icons(Some(&mut sd as &mut dyn GameFileSource), &mut |rel, data| {
        written.insert(rel.to_string(), data.to_vec());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        r.items.into_iter().collect::<Vec<_>>(),
        [(0, icon("items/0.png", "Smash Ball")), (49, icon("items/49.png", "Stage Items"))]
    );
    assert_eq!(r.missing.len(), 51);
    assert!(r.missing.iter().any(|m| m == "item:1"));
    let png = decode_png(&written["items/49.png"]).unwrap();
    assert_eq!((png.width, png.height, png.rgba[0]), (8, 4, 0x80));
}

#[test]
fn reports_the_icons_missing_without_an_sd_card() {
    let r = extract_item_icons(None, &mut |_, _| Ok(())).unwrap();
    assert!(r.items.is_empty());
    assert_eq!(r.missing, ["items"]);
    let mut sd = FakeSource::sd("fake-sd", &[]);
    let r = extract_item_icons(Some(&mut sd as &mut dyn GameFileSource), &mut |_, _| Ok(())).unwrap();
    assert!(r.items.is_empty());
    assert_eq!(r.missing, ["items"]);
}
