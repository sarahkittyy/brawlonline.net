//! The Music tab (docs/design/music.md): ppo-music with this launcher's builds, disc and asset cache.

use ppo_dolphin::manager::DolphinManager;
use ppo_music::setup::{Build, Music, MusicSetup};
use ppo_skins::setup::SkinsDolphin;
use std::path::PathBuf;
use std::sync::Arc;

pub fn music(dolphin: &DolphinManager, user_data: PathBuf, assets: PathBuf) -> Arc<Music> {
    let (builds, disc) = (dolphin.clone(), dolphin.clone());
    let games = PathBuf::from(dolphin.games_folder());
    Music::new(MusicSetup {
        user_data,
        assets,
        builds: Arc::new(move || {
            let pplus = Build { id: ppo_skins::library::PPLUS.into(), name: "Project+".into(), card: builds.plain_sd_card_image().into(), folder: "Project+".into() };
            let mut out: Vec<Build> = Vec::from_iter(Some(pplus).filter(|b| ppo_common::fs_stat::is_file(&b.card)));
            for build in ppo_dolphin_mods::plus_family::plus_family_builds().iter().filter(|b| !b.retired()) {
                let Some(id) = build.catalog_id.clone() else { continue };
                let card = games.join(&id).join("sd.raw");
                if !out.iter().any(|b| b.id == id) && ppo_common::fs_stat::is_file(&card) {
                    out.push(Build { id, name: build.name.clone(), card, folder: build.folder.clone() });
                }
            }
            out
        }),
        disc: Arc::new(move |file| {
            let (disc, tool) = SkinsDolphin::disc(&disc)?;
            ppo_skins::pack::disc_reader(&disc, Some(&tool))(file)
        }),
    })
}
