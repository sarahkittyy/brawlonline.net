//! A batch of new replays with files SQLite refuses, against the launcher's own database and log
//! (tests/golden/batch_error.json): the log line names the error as the database worker hands it
//! over (a plain object with only `code`) and main.log's format writes it.

mod common;

use common::{base64, golden, TempDir};
use futures::FutureExt;
use ppo_database::migrate_to_latest;
use ppo_database::repositories::{Direction, OrderField};
use ppo_database::Database;
use ppo_replays::database_replay_provider::database_replay_provider::{DatabaseReplayProvider, TrashItem};
use serde_json::Value;
use std::sync::Arc;

/// The recording's mask of times: `/\d+ ?ms\b|files\/sec/`.
fn has_a_duration(line: &str) -> bool {
    let bytes = line.as_bytes();
    line.contains("files/sec")
        || line.match_indices("ms").any(|(at, _)| {
            let before = if at >= 2 && bytes[at - 1] == b' ' { at - 1 } else { at };
            let after_is_boundary = bytes.get(at + 2).is_none_or(|c| !(c.is_ascii_alphanumeric() || *c == b'_'));
            before > 0 && bytes[before - 1].is_ascii_digit() && after_is_boundary
        })
}

#[tokio::test]
async fn a_batchs_refused_files_are_logged_as_the_launcher_logged_them() {
    let golden = golden("batch_error");
    let dir = TempDir::new("batch-error");
    for file in golden["files"].as_array().unwrap() {
        std::fs::write(dir.path(file["name"].as_str().unwrap()), base64(file["base64"].as_str().unwrap())).unwrap();
        // The files are listed newest first: written in one clock tick (macOS, Linux) they would
        // have no order. The recording wrote them as far apart as its own steps took.
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let captured = ppo_core::log::capture();
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    let trash_item: TrashItem = Arc::new(|_path: String| async { Ok(()) }.boxed());
    let provider = DatabaseReplayProvider::new(db.clone(), None, trash_item);
    captured.take();
    let root = dir.root();
    let result = provider.search_replays(Some(&root), 20.0, None, (OrderField::StartTime, Some(Direction::Desc)), &[], None).await.unwrap();
    let log: Vec<String> = captured
        .take()
        .iter()
        .map(|line| format!("{} ({}): {}", line.level.name(), line.scope, line.text).replace(&root, "<dir>"))
        .filter(|line| !has_a_duration(line))
        .collect();
    let listed: Vec<Value> = result.files.iter().map(|file| Value::String(file.file_name.clone())).collect();
    ppo_common::assert_json_eq!(Value::Array(listed), golden["listed"]);
    ppo_common::assert_json_eq!(Value::Array(log.into_iter().map(Value::String).collect()), golden["log"]);
    db.destroy().await;
}
