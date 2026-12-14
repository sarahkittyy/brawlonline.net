//! What the TypeScript does without waiting comes before what waits for the disk.
//!
//! In Node an I/O completion is seen only after the microtasks queued before it. At a watch's first
//! welcome, watch() goes on to the playback request with no await in between (spectate_client.ts:
//! the welcome resolves `w.first`, its continuation enqueues writeComm, which calls `deps.play`),
//! while the chat file for that welcome first reads the ignore list from disk (spectator_chat.ts
//! `file()`). So the playback Dolphin is asked for (and opened) before the chat file is written,
//! and the file is written once, to an open Dolphin. Here the stretch before the request is made
//! slow on purpose (the "Close Dolphin" setting is read in it) and the ignore list is read at once:
//! the chat file must still wait for the request.

mod common;

use common::*;
use ppo_spectate::spectate_client::{SpectateClient, SpectateClientDeps};
use ppo_spectate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_chat_file_of_a_first_welcome_waits_for_the_playback_request() {
    let server = Server::start().await;
    let dir = temp_dir("spectate-ordering-");
    let open = Arc::new(AtomicBool::new(false));
    let calls: Arc<Mutex<Vec<String>>> = Arc::default();
    let (o1, o2, o3, c1, c2) = (open.clone(), open.clone(), open.clone(), calls.clone(), calls.clone());
    let chat = SpectatorChat::new(SpectatorChatDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        write: Arc::new(move |_file| {
            let (open, calls) = (o1.load(Ordering::SeqCst), c1.clone());
            calls.lock().unwrap().push(format!("chat file, Dolphin open: {open}"));
            Box::pin(async move { Ok(open) })
        }),
        write_list: Arc::new(|_| Box::pin(async { Ok(true) })),
        read_hidden: Arc::new(|| Ok(Box::pin(async { Ok(Vec::new()) }))),
        set_hidden: Arc::new(|_, _| Box::pin(async { Ok(()) })),
        disabled: Arc::new(|| false),
        http: Some(server.http()),
    });
    let spectate_dir = dir.to_str().unwrap().to_owned();
    let client = SpectateClient::new(SpectateClientDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        spectate_dir: Arc::new(move || Ok(spectate_dir.clone())),
        play: Arc::new(move |_comm, _build| {
            c2.lock().unwrap().push("playback request".into());
            o2.store(true, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }),
        playback_status: Arc::new(|| Box::pin(async { None })),
        is_playback_open: Arc::new(move || o3.load(Ordering::SeqCst)),
        close_playback: Arc::new(|| Box::pin(async {})),
        // (Synchronous code before the request: in Node nothing that waits for the disk overtakes it.)
        close_on_end: Arc::new(|| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            true
        }),
        chat: Some(chat.clone()),
        http: Some(server.http()),
        sleep: Some(Arc::new(|_, _| Box::pin(async {}))),
        now: None,
        timer: None,
    });

    let watching = tokio::spawn({
        let client = client.clone();
        async move { client.watch(BOB, STREAM).await }
    });
    wait_for("the watch stream", 60_000, || server.has_stream()).await;
    let welcome: Value = json!({ "type": "welcome", "stream": server.list()["games"][0], "you": BOB, "chat": [] });
    server.send(welcome);
    assert!(watching.await.unwrap().unwrap().ok());
    chat.flush().await;
    // The chat file of the watch's start, before its welcome, was written to a Dolphin not open yet.
    let calls = calls.lock().unwrap().clone();
    client.stop();
    assert_eq!(calls, ["chat file, Dolphin open: false", "playback request", "chat file, Dolphin open: true"]);
    let _ = std::fs::remove_dir_all(&dir);
}
