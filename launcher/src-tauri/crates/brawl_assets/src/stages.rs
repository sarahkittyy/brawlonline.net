//! The stage select's icons: P+'s `menu2/sc_selmap.pac` holds one 128x112 C8 texture per stage, `MenSelmapIcon.<icon>`
//! (src/common/stages.ts lists each stage's icon). Only P+'s copy: the disc's are vanilla Brawl's stages under other
//! numbers. A mod's are in its own card's copy, for its own stages (src/common/game_stages.ts).
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;

use ppo_common::stages::{stage_icon_texture, StageInfo, PPLUS_STAGES};

use crate::formats::brres::decode_tex0;
use crate::formats::container::find_textures;
pub use crate::items::{IconEntry, Icons, WriteFile};
use crate::js::Result;
use crate::png::encode_png;
use crate::sources::GameFileSource;

pub const STAGE_ICON_ARCHIVE: &str = "menu2/sc_selmap.pac";

/// What `extractStageIcons` returns: the manifest entries (keyed by stage id) and what was missing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageIcons {
    pub stages: Icons,
    pub missing: Vec<String>,
}

/// `extractStageIcons(sd, writeFile)`: P+'s stages into `stages/`.
pub fn extract_stage_icons(sd: Option<&mut dyn GameFileSource>, write_file: &mut WriteFile) -> Result<StageIcons> {
    extract_stage_icons_of(sd, write_file, &PPLUS_STAGES, "stages")
}

/// Writes <dir>/<id>.png for every stage of `list` (P+'s by default) from the SD card's archive (a mod's card: its
/// root, `/<folder>/pf/`). Returns the manifest entries (keyed by stage id) and what was missing.
pub fn extract_stage_icons_of(
    sd: Option<&mut dyn GameFileSource>,
    write_file: &mut WriteFile,
    list: &[StageInfo],
    dir: &str,
) -> Result<StageIcons> {
    let mut stages = Icons::new();
    let buf = match sd {
        Some(sd) => sd.read(STAGE_ICON_ARCHIVE)?,
        None => None,
    };
    let Some(buf) = buf else {
        return Ok(StageIcons { stages, missing: vec!["stages".to_string()] });
    };
    // The archive also has 4x4 placeholders under some of the names.
    let found = find_textures(&buf)?;
    let textures: HashMap<&str, _> = found.iter().filter(|t| t.tex.width > 4).map(|t| (t.tex.name.as_str(), t)).collect();
    let mut missing: Vec<String> = Vec::new();
    for s in list {
        let Some(t) = textures.get(stage_icon_texture(s.icon).as_str()) else {
            missing.push(format!("stage:{}", s.id));
            continue;
        };
        let img = decode_tex0(&t.tex, t.palette.as_ref())?;
        let file = format!("{dir}/{}.png", s.id);
        write_file(&file, &encode_png(img.width, img.height, &img.rgba)?)?;
        stages.insert(s.id, IconEntry { file, name: s.name.to_string() });
    }
    Ok(StageIcons { stages, missing })
}
