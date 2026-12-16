//! `ppo-dolphin`'s `DolphinHost` and `DolphinIpcHost`: what the Dolphin manager asks of the app
//! (the environment, message boxes, the search game art, opening a path).

use crate::host::message_box::MessageBox;
use crate::host::services::HostServices;
use futures::future::BoxFuture;
use ppo_dolphin::manager::{DolphinHost, MessageBoxOptions};
use ppo_dolphin::setup::DolphinIpcHost;
use std::sync::Arc;

/// Given to `DolphinManager::new` and `ppo_dolphin::setup::setup` (install_modules.rs).
pub struct AppDolphinHost(pub Arc<HostServices>);

impl DolphinHost for AppDolphinHost {
    /// The process's environment variable.
    fn env(&self, name: &str) -> Option<String> {
        (self.0.env())(name)
    }

    /// A message box: the adopt-game-files question on the launcher's window, the replay's
    /// play-anyway question with no window, as the manager's `on_window` says.
    fn show_message_box(&self, options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        let on_window = options.on_window;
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

    /// The pictures' download and decoding (host/art.rs).
    fn search_game_art_host(&self) -> Option<Arc<dyn ppo_dolphin_base::search_game_art::SearchGameArtHost>> {
        Some(self.0.art_host())
    }
}

impl DolphinIpcHost for AppDolphinHost {
    /// The path opened (host/shell_ops.rs): "" when it opened, else the error text.
    fn open_path(&self, path: String) -> BoxFuture<'static, String> {
        let open = self.0.open_path();
        open(path)
    }
    // install_rosetta: the trait's own (ppo-dolphin-base's elevated installer).
}
