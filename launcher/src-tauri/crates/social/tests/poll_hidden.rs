//! social_client.ts `connect`: `setInterval(() => void this.pollHidden(), HIDDEN_POLL_MS)`. When the
//! online folder cannot be had (`onlineDir()` throws) the promise is rejected and nothing catches
//! it: electron-log's error handler (main.ts `log.errorHandler.startCatching()`) logs it on the
//! unscoped log as `Unhandled rejection <error>` (electron-log 5.4.3 run under Electron 34's Node:
//! `[error] Unhandled rejection Error: no folder`, then the stack's lines).

mod common;

use common::*;
use ppo_core::log::Level;
use ppo_ipc::IpcError;
use ppo_social::social_client::{SocialClient, SocialClientDeps};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const ME: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

#[tokio::test]
async fn a_look_at_the_ignore_list_that_fails_is_an_unhandled_rejection() {
    let dir = temp_dir("social-poll-");
    let server = Server::start().await;
    let failing = Arc::new(AtomicBool::new(false));
    let (online_dir, fails) = (dir.clone(), failing.clone());
    let client = SocialClient::new(SocialClientDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        online_dir: Arc::new(move || if fails.load(Ordering::SeqCst) { Err(IpcError::new("no folder")) } else { Ok(online_dir.clone()) }),
        history: None,
        http: Some(server.http()),
        now: None,
        sleep: Some(Arc::new(|_, _| Box::pin(async {}))),
        random: None,
    });
    let captured = ppo_core::log::capture();
    client.connect(ME).await.unwrap();
    failing.store(true, Ordering::SeqCst);
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    until(|| {
        let mut lines = lines.lock().unwrap();
        lines.extend(captured.take().into_iter().filter(|l| l.level == Level::Error || l.text.contains("ignore list")));
        !lines.is_empty()
    })
    .await;
    let lines = lines.lock().unwrap();
    assert_eq!((lines[0].level, lines[0].scope, lines[0].text.as_str()), (Level::Error, "", "Unhandled rejection Error: no folder"));
    client.disconnect();
    let _ = std::fs::remove_dir_all(&dir);
}
