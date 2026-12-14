//! Methods of parts B and C that part A's code names. Each one is `todo!` until its part ports
//! it (and moves it to its own file); nothing part A's tests reach calls them.

use super::{DolphinManager, ManagerResult};
use ppo_dolphin_base::render_queue::{RenderDolphin, RenderKey};
use std::sync::Arc;

impl DolphinManager {
    /// manager.ts:985 `launchRenderDolphin` (part B): the render Dolphin for one key, started by its
    /// first `play`. The render queue ([`DolphinManager::renders`]) calls it.
    pub fn launch_render_dolphin(&self, key: RenderKey) -> ManagerResult<Arc<dyn RenderDolphin>> {
        let _ = key;
        todo!("part B: launchRenderDolphin")
    }
}
