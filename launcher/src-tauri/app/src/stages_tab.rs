//! The Stages tab (docs/design/stages.md): ppo-stages with this launcher's Project+.

use ppo_dolphin::manager::DolphinManager;
use ppo_stages::setup::{Stages, StagesSetup};
use std::path::PathBuf;
use std::sync::Arc;

pub fn stages(dolphin: &DolphinManager, user_data: PathBuf, website: String) -> Arc<Stages> {
    let d = dolphin.clone();
    Stages::new(StagesSetup { user_data, card: Arc::new(move || d.plain_sd_card_image().into()), website })
}
