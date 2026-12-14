//! A run from the checkout can show the window-level host services by themselves, to compare them
//! with Electron's by hand (PORT_NOTES.md, "Host services (22a)", how each was checked):
//! `PPO_TRY_HOST_SERVICES=message-box,hand-over,open-path`. Never in an installed launcher. What
//! each answered goes to stderr. `open-path` opens a path that does not exist (Windows shows its
//! error box, as for Electron's `shell.openPath`); `PPO_TRY_OPEN_PATH` names it.

use crate::host::message_box::MessageBox;
use crate::host::Host;
use std::sync::Arc;
use std::time::Duration;

pub fn run(host: &Arc<Host>) {
    if host.env.packaged {
        return;
    }
    let Ok(asked) = std::env::var("PPO_TRY_HOST_SERVICES") else { return };
    let host = host.clone();
    tauri::async_runtime::spawn(async move {
        for item in asked.split(',').map(str::trim) {
            match item {
                "message-box" => message_boxes(&host).await,
                "hand-over" => hand_over(&host).await,
                "open-path" => {
                    let path = std::env::var("PPO_TRY_OPEN_PATH").unwrap_or_else(|_| "Z:\\no such folder\\no such file.txt".into());
                    let answer = (host.services.open_path())(path.clone()).await;
                    log::info!("try open-path {path:?}: {answer:?}");
                }
                "" => {}
                other => log::warn!("PPO_TRY_HOST_SERVICES: no service {other}"),
            }
        }
    });
}

/// `confirmAdoptGameFiles`' box on the window, then the replay question's without one: the same
/// options as tests/golden/host_services.probe.js `message-box`.
async fn message_boxes(host: &Arc<Host>) {
    let adopt = MessageBox {
        kind: "question".into(),
        buttons: vec!["Use these files".into(), "Cancel".into()],
        default_id: 0,
        cancel_id: 1,
        title: None,
        message: "E:\\games already has game files.".into(),
        detail: "Use them? The game files in D:\\old are deleted.".into(),
    };
    let answer = host.services.show_message_box(adopt, true).await;
    log::info!("try message-box adopt: response {answer}");
    let replay = MessageBox {
        kind: "question".into(),
        buttons: vec!["Play anyway".into(), "Cancel".into()],
        default_id: 1,
        cancel_id: 1,
        title: Some("Replay".into()),
        message: "This replay may not play as it was played.".into(),
        detail: "It was recorded with another version.\n\nPlay it anyway?".into(),
    };
    let answer = host.services.show_message_box(replay, false).await;
    log::info!("try message-box replay: response {answer}");
}

/// ppo-brawlback's own TransitionWindow following a made-up match for 15 s, with the app's windows.
async fn hand_over(host: &Arc<Host>) {
    use ppo_brawlback::transition_window::{TransitionOptions, TransitionWindow};
    use ppo_brawlback::types::{BrawlbackMatch, MatchPhase};
    let Some(windows) = host.services.hand_over_windows() else {
        log::warn!("try hand-over: no app");
        return;
    };
    let transition = TransitionWindow::new(
        windows,
        TransitionOptions {
            theme_color: Arc::new(|| None),
            near: Arc::new(|| None),
            log: Arc::new(|line: &str| log::info!("try hand-over: {line}")),
        },
    );
    let m = BrawlbackMatch { id: "try".into(), opponents: vec!["Player 2".into()], phase: MatchPhase::Starting };
    transition.follow(Some(&m));
    log::info!("try hand-over: shown");
    tokio::time::sleep(Duration::from_secs(5)).await;
    transition.follow(Some(&BrawlbackMatch { phase: MatchPhase::Connecting, ..m.clone() }));
    tokio::time::sleep(Duration::from_secs(10)).await;
    transition.close();
    log::info!("try hand-over: closed");
}
