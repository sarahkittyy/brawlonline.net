//! The Stages tab (docs/design/stages.md): ppo-stages with this launcher's Brawl builds.

use ppo_dolphin::manager::DolphinManager;
use ppo_skins::card_list::BuildCard;
use ppo_skins::library_setup::BuildsSource;
use ppo_stages::setup::{Stages, StagesSetup};
use std::path::PathBuf;
use std::sync::Arc;

pub fn stages(dolphin: &DolphinManager, user_data: PathBuf, assets: PathBuf, others: BuildsSource, website: String) -> Arc<Stages> {
    let d = dolphin.clone();
    let builds = Arc::new(move || {
        let pplus = BuildCard { id: ppo_skins::library::PPLUS.into(), name: "Project+".into(), card: d.plain_sd_card_image().into(), folder: "Project+".into() };
        [vec![pplus], others()].concat()
    });
    Stages::new(StagesSetup { user_data, assets, builds, website })
}
