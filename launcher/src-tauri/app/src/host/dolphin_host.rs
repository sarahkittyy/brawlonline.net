//! `ppo-dolphin`'s `DolphinHost`: what the Dolphin manager took from Electron besides `app`'s
//! values. Kept to this one file: the dolphin crate is still being finished (PORT_NOTES.md, "Host
//! services (22a)").

use crate::host::message_box::MessageBox;
use crate::host::services::HostServices;
use futures::future::BoxFuture;
use ppo_dolphin::manager::{DolphinHost, MessageBoxOptions};
use ppo_dolphin::setup::DolphinIpcHost;
use std::sync::Arc;

/// Given to `DolphinManager::new` and `ppo_dolphin::setup::setup` in 22b.
#[allow(dead_code)]
pub struct AppDolphinHost(pub Arc<HostServices>);

impl DolphinHost for AppDolphinHost {
    /// `process.env[name]`.
    fn env(&self, name: &str) -> Option<String> {
        (self.0.env())(name)
    }

    /// `dialog.showMessageBox`. The original shows `confirmAdoptGameFiles`' box on the launcher's
    /// window and the replay's play-anyway question with no window; `MessageBoxOptions` does not
    /// say which (PORT_NOTES.md, "Needs from others"): the replay question is the one with a title.
    fn show_message_box(&self, options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        let on_window = options.title.is_none();
        let options = MessageBox {
            kind: options.kind,
            buttons: options.buttons,
            default_id: options.default_id,
            cancel_id: options.cancel_id,
            title: options.title,
            message: options.message,
            detail: options.detail,
        };
        self.0.show_message_box(options, on_window)
    }

    /// Electron's `net.fetch` and `nativeImage` (host/art.rs).
    fn search_game_art_host(&self) -> Option<Arc<dyn ppo_dolphin_base::search_game_art::SearchGameArtHost>> {
        Some(self.0.art_host())
    }
}

impl DolphinIpcHost for AppDolphinHost {
    /// `shell.openPath(path)` (host/shell_ops.rs): "" when it opened, else Electron's error text.
    fn open_path(&self, path: String) -> BoxFuture<'static, String> {
        let open = self.0.open_path();
        open(path)
    }
    // install_rosetta: the trait's own (ppo-dolphin-base's elevated installer).
}
