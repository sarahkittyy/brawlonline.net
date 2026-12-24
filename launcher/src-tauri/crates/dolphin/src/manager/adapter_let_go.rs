//! A netplay Dolphin open without a game (stopped with its Stop hotkey, or opened for its settings) lets go of the
//! GameCube adapter while another program is in front, and says so in `adapter-let-go.json` of its online folder
//! (`{version, pid}`, there only meanwhile: DolphinQt/MainWindow.cpp `LetGoOfAdapterWithoutGame`). Controller mode
//! then counts it as closed; it stayed paused ("game open") until that window was closed too (bug report #1006).
//!
//! The file is read only while controller mode is on and the launcher's window is in front.

use crate::instance::DolphinInstance;
use futures::FutureExt;
use ppo_common::controller_gate::CONTROLLERS;
use ppo_dolphin_base::node_path;
use serde_json::Value;
use std::time::Duration;

const FILE: &str = "adapter-let-go.json";
const POLL: Duration = Duration::from_millis(500);

/// Whether the Dolphin of process `pid` has let go. A file another one left behind (it crashed) says nothing.
async fn has_let_go(online_dir: &str, pid: Option<u32>) -> bool {
    let Ok(bytes) = tokio::fs::read(node_path::join(&[online_dir, FILE])).await else { return false };
    let state: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    pid.is_some() && state.get("pid").and_then(Value::as_f64) == pid.map(f64::from)
}

/// Follows a started Dolphin until it closes.
pub(super) fn follow(instance: &DolphinInstance, online_dir: String) {
    let dolphin = instance.clone();
    let following = tokio::spawn(async move {
        loop {
            CONTROLLERS.until_wanted(true).await;
            let look = async {
                while dolphin.set_has_game(!has_let_go(&online_dir, dolphin.pid()).await) {
                    tokio::time::sleep(POLL).await;
                }
            };
            tokio::select! {
                () = look => return,
                () = CONTROLLERS.until_wanted(false) => {}
            }
            // Nobody looks now, and it may start a game: open, until the next look says otherwise.
            if !dolphin.set_has_game(true) {
                return;
            }
        }
    });
    instance.on_close(move |_, _| {
        following.abort();
        async {}.boxed()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::SpawnOptions;

    #[tokio::test]
    async fn only_the_file_of_this_dolphin_counts() {
        let dir = std::env::temp_dir().join(format!("ppo-let-go-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let online = dir.to_string_lossy().into_owned();
        assert!(!has_let_go(&online, Some(12)).await);
        std::fs::write(dir.join(FILE), r#"{"pid":12,"version":1}"#).unwrap();
        assert!(has_let_go(&online, Some(12)).await);
        assert!(!has_let_go(&online, Some(13)).await);
        assert!(!has_let_go(&online, None).await);
        std::fs::write(dir.join(FILE), "").unwrap();
        assert!(!has_let_go(&online, Some(12)).await);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    async fn until_open(open: bool) {
        let change = tokio::time::timeout(Duration::from_secs(10), CONTROLLERS.until_game_open(open)).await;
        assert!(change.is_ok(), "still {}", if open { "closed" } else { "open" });
    }

    #[tokio::test]
    async fn a_dolphin_that_let_go_counts_as_closed_while_the_launcher_looks() {
        let dir = std::env::temp_dir().join(format!("ppo-let-go-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // (Any program that stays open.)
        let (program, params) = if cfg!(windows) {
            let root = std::env::var("SystemRoot").unwrap();
            (format!("{root}\\System32\\ping.exe"), ["-n", "60", "127.0.0.1"].as_slice())
        } else {
            ("/bin/sleep".to_owned(), ["60"].as_slice())
        };
        let params = params.iter().map(|&param| param.to_owned()).collect();
        let dolphin = DolphinInstance::new(&program, params, SpawnOptions::default());
        assert!(dolphin.start(None).await.is_ok());
        follow(&dolphin, dir.to_string_lossy().into_owned());
        assert!(CONTROLLERS.game_open());

        std::fs::write(dir.join(FILE), format!(r#"{{"pid":{},"version":1}}"#, dolphin.pid().unwrap())).unwrap();
        CONTROLLERS.set_wanted(true);
        until_open(false).await;
        // The launcher's window is left: open again, whatever the file says.
        CONTROLLERS.set_wanted(false);
        until_open(true).await;
        CONTROLLERS.set_wanted(true);
        until_open(false).await;
        // It has a game again.
        std::fs::remove_file(dir.join(FILE)).unwrap();
        until_open(true).await;
        dolphin.stop();
        until_open(false).await;
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
