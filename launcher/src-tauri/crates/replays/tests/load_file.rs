//! launcher/src/replays/database_replay_provider/tests/load_file.test.ts

mod common;

use common::TempDir;
use futures::FutureExt;
use ppo_database::{migrate_to_latest, Database};
use ppo_replays::database_replay_provider::{DatabaseReplayProvider, TrashItem};
use ppo_replays::node_path;
use std::sync::Arc;

/// init_test_db.ts: a database in memory with every migration.
async fn init_test_db() -> Database {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    db
}

fn no_trash() -> TrashItem {
    Arc::new(|_| async { Ok(()) }.boxed())
}

// A replay opened from the desktop: the stats page's two calls load the file at once.
#[tokio::test]
async fn loads_a_file_not_indexed_yet_from_two_calls_at_once() {
    let db = init_test_db().await;
    let provider = DatabaseReplayProvider::new(db.clone(), None, no_trash());
    let folder = TempDir::new("load-file-");

    let file_path = node_path::join(&[&folder.root(), "2026-10-12 2314 Ranked G1 - A (Zelda) vs B (Lucas).brep"]);
    std::fs::write(&file_path, [0u8; 64]).unwrap();

    let (first, second) = tokio::join!(provider.load_file(&file_path), provider.load_file(&file_path));
    let (first, second) = (first.unwrap(), second.unwrap());
    assert_eq!(first.file_name, node_path::basename(&file_path));
    assert_eq!(second.id, first.id);

    // Indexed now: a later call reads it from the database.
    let third = provider.load_file(&file_path).await.unwrap();
    assert_eq!(third.id, first.id);
}
