//! The stage icons from P+'s SD card.

use std::collections::HashMap;

use ppo_brawl_assets::formats::arc::{build_arc, ArcBuildFile};
use ppo_brawl_assets::formats::brres::{build_brres, build_tex0};
use ppo_brawl_assets::formats::gx::gx_format;
use ppo_brawl_assets::items::IconEntry;
use ppo_brawl_assets::png::decode_png;
use ppo_brawl_assets::sources::GameFileSource;
use ppo_brawl_assets::stages::{extract_stage_icons, STAGE_ICON_ARCHIVE};
use ppo_common::stages::{stage_icon_texture, PPLUS_STAGES};

use crate::common::FakeSource;

fn icon(file: &str, name: &str) -> IconEntry {
    IconEntry { file: file.to_string(), name: name.to_string() }
}

// describe: "stage select icons"

#[test]
fn names_the_textures_after_the_icon() {
    assert_eq!(stage_icon_texture(1), "MenSelmapIcon.01");
    assert_eq!(stage_icon_texture(98), "MenSelmapIcon.98");
}

#[test]
fn writes_one_png_per_stage_found_in_p_s_sc_selmap_pac_keyed_by_stage_id() {
    let tex = |w: u16, h: u16, v: u8| build_tex0(gx_format::I8, w, h, &vec![v; w as usize * h as usize]);
    let brres = build_brres(
        &[
            ("MenSelmapIcon.00", tex(4, 4, 1)),
            ("MenSelmapIcon.01", tex(8, 8, 0x40)),
            // Yoshi's Story (stage id 0x2a) has icon 51.
            ("MenSelmapIcon.51", tex(8, 8, 0x80)),
        ],
        &[],
    );
    let mut written: HashMap<String, Vec<u8>> = HashMap::new();
    let arc = build_arc("sc_selmap", &[ArcBuildFile { r#type: 1, file_index: 80, data: &brres }]);
    let mut sd = FakeSource::sd("fake-sd", &[(STAGE_ICON_ARCHIVE, arc)]);
    let r = extract_stage_icons(Some(&mut sd as &mut dyn GameFileSource), &mut |rel, data| {
        written.insert(rel.to_string(), data.to_vec());
        Ok(())
    })
    .unwrap();
    assert_eq!(
        r.stages.into_iter().collect::<Vec<_>>(),
        [(1, icon("stages/1.png", "Battlefield")), (42, icon("stages/42.png", "Yoshi's Story"))]
    );
    assert_eq!(r.missing.len(), PPLUS_STAGES.len() - 2);
    assert!(r.missing.iter().any(|m| m == "stage:2"));
    let png = decode_png(&written["stages/42.png"]).unwrap();
    assert_eq!((png.width, png.height, png.rgba[0]), (8, 8, 0x80));
}

#[test]
fn reports_the_icons_missing_without_an_sd_card() {
    let r = extract_stage_icons(None, &mut |_, _| Ok(())).unwrap();
    assert!(r.stages.is_empty());
    assert_eq!(r.missing, ["stages"]);
    let mut sd = FakeSource::sd("fake-sd", &[]);
    let r = extract_stage_icons(Some(&mut sd as &mut dyn GameFileSource), &mut |_, _| Ok(())).unwrap();
    assert!(r.stages.is_empty());
    assert_eq!(r.missing, ["stages"]);
}
