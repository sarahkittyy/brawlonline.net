//! testing.rs' own checks (testing.ts has no test file): the hand-written zip reads back, and the
//! stand-in server answers a session, a WebSocket hello and a queue join as fake_brawlback.mjs does.

use ppo_common::testing::loopback::again_when_held_up;
use ppo_brawlback::server_api::{BrawlbackServerApi, NodeHttp};
use ppo_brawlback::testing::{make_zip, until, FakeBrawlback, ZipSource};
use ppo_brawlback::ws_client::{open_web_socket, WsHandlers};
use ppo_dolphin_install::fetch::{NodeFetch, WithLocalFiles};
use ppo_dolphin_install::remote_zip::{open_remote_zip, OpenRemoteZip};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const WAIT: u64 = 60_000;

#[tokio::test]
async fn a_hand_written_zip_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.zip");
    std::fs::write(&file, make_zip(&[ZipSource::new("a/b.txt", "hello hello hello"), ZipSource::stored("c.bin", vec![1u8; 300])])).unwrap();
    let url = url::Url::from_file_path(&file).unwrap().to_string();
    let local = WithLocalFiles(&NodeFetch);
    let zip = open_remote_zip(&url, OpenRemoteZip { fetch: Some(&local), signal: None }).await.unwrap();
    let names: Vec<&str> = zip.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a/b.txt", "c.bin"]);
    assert_eq!(zip.entries[0].size, 17);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stand_in_server_answers_as_fake_brawlback_does() {
    again_when_held_up("the_stand_in_server_answers_as_fake_brawlback_does", || async {
        let fake = FakeBrawlback::start().await;
        let http = NodeHttp::default();
        let api = BrawlbackServerApi::new(&fake.server_url, &http, None).unwrap();
        let session = api.create_test_session(3.0, Some("Red")).await.unwrap();
        assert_eq!(session.account.id, "test-player-3");
        assert_eq!(session.account.display_name, "Red");
        assert_eq!(session.account.username, "red");
        assert_eq!(api.profile(&session.token).await.unwrap().id, "test-player-3");
        let messages: Arc<Mutex<Vec<Value>>> = Arc::default();
        let seen = messages.clone();
        let socket = open_web_socket(
            &api.socket_url(&session.token).await.unwrap(),
            WsHandlers { on_message: Arc::new(move |text| seen.lock().unwrap().push(serde_json::from_str(&text).unwrap())), on_close: Arc::new(|_| {}) },
            None,
        )
        .await
        .unwrap();
        until(|| !messages.lock().unwrap().is_empty(), "the hello", WAIT).await;
        assert_eq!(messages.lock().unwrap()[0]["type"], "hello");
        assert_eq!(messages.lock().unwrap()[0]["online_count"], 1);
        socket.send(&json!({ "action": "queue_join", "mode": "unranked", "players": 2, "game": "project-plus", "game_hash": "a".repeat(64) }).to_string());
        until(|| fake.players().first().is_some_and(|p| p.queue == "searching"), "the queue join", WAIT).await;
        assert!(fake.events().iter().any(|e| e["event"] == "queue_join" && e["accepted"] == 0));
        socket.close();
        until(|| fake.players().is_empty(), "the disconnect", WAIT).await;
        fake.close().await;
    })
    .await;
}
