//! The Music tab (docs/design/music.md): ppo-music with this launcher's builds, disc and asset cache.

use ppo_dolphin::manager::DolphinManager;
use ppo_music::setup::{Build, Music, MusicSetup};
use ppo_skins::library_setup::BuildsSource;
use ppo_skins::setup::SkinsDolphin;
use std::path::PathBuf;
use std::sync::Arc;

pub fn music(dolphin: &DolphinManager, user_data: PathBuf, assets: PathBuf, others: BuildsSource) -> Arc<Music> {
    let (builds, disc) = (dolphin.clone(), dolphin.clone());
    Music::new(MusicSetup {
        user_data,
        assets,
        builds: Arc::new(move || {
            let pplus = Build { id: ppo_skins::library::PPLUS.into(), name: "Project+".into(), card: builds.plain_sd_card_image().into(), folder: "Project+".into() };
            let mut out: Vec<Build> = Vec::from_iter(Some(pplus).filter(|b| ppo_common::fs_stat::is_file(&b.card)));
            out.extend(others().into_iter().map(|b| Build { id: b.id, name: b.name, card: b.card, folder: b.folder }));
            out
        }),
        disc: Arc::new(move |file| {
            let (disc, tool) = SkinsDolphin::disc(&disc)?;
            ppo_skins::pack::disc_reader(&disc, Some(&tool))(file)
        }),
    })
}
