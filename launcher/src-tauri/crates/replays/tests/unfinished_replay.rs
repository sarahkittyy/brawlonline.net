//! A replay the folder sync indexed while Dolphin was still writing it is indexed again once it was
//! written (bug report #854: a sync as a 2v2 game started saw its file with the 32-byte header alone,
//! indexed it without a match id, and the match history never listed the game).

mod common;

use common::{base64, golden, TempDir};
use futures::FutureExt;
use ppo_common::node_path;
use ppo_database::{migrate_to_latest, Database};
use ppo_replays::database_replay_provider::{DatabaseReplayProvider, TrashItem};
use ppo_replays::replay_format::read_replay_file_info;
use std::sync::Arc;

const NAME: &str = "2026-10-12 2314 Ranked G1 - A (Zelda) vs B (Lucas).brep";

async fn init_test_db() -> Database {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    db
}

fn no_trash() -> TrashItem {
    Arc::new(|_| async { Ok(()) }.boxed())
}

/// The whole replay of provider.json's folder tree.
fn whole_replay() -> Vec<u8> {
    let tree = golden("provider");
    let entry = tree["tree"].as_array().unwrap().iter().find(|e| e["name"].as_str().unwrap().ends_with(NAME)).unwrap();
    base64(entry["bytes"].as_str().unwrap())
}

#[tokio::test]
async fn a_replay_indexed_with_its_header_alone_is_found_by_match_once_written() {
    let db = init_test_db().await;
    let provider = DatabaseReplayProvider::new(db.clone(), None, no_trash());
    let folder = TempDir::new("unfinished-replay-");
    let root = folder.root();
    let path = node_path::join(&[&root, NAME]);
    let bytes = whole_replay();
    std::fs::write(&path, &bytes).unwrap();
    let match_id = read_replay_file_info(&root, NAME).settings.unwrap().match_info.session_id.unwrap();
    std::fs::remove_file(&path).unwrap();

    // The game starts: Dolphin has written the file's header, not its chunks yet.
    std::fs::write(&path, &bytes[..32]).unwrap();
    let found = provider.find_replays_for_matches(std::slice::from_ref(&match_id), std::slice::from_ref(&root)).await.unwrap();
    assert!(found.is_empty(), "{found:?}");

    // Written: the next sync indexes it again, and the match finds it.
    std::fs::write(&path, &bytes).unwrap();
    let found = provider.find_replays_for_matches(std::slice::from_ref(&match_id), std::slice::from_ref(&root)).await.unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, match_id);
    assert_eq!(found[0].1.len(), 1);
    assert_eq!(found[0].1[0].path, path);

    // Once: a whole replay is not indexed again (one game, one file).
    let again = provider.find_replays_for_matches(std::slice::from_ref(&match_id), std::slice::from_ref(&root)).await.unwrap();
    assert_eq!(again.len(), 1);
    let rows = db
        .call(|db| ppo_database::sqlite::all_objects(db, &ppo_database::sqlite::Statement::new("select count(*) as n from game".to_string(), vec![])))
        .await
        .unwrap();
    assert_eq!(rows[0]["n"], 1);
    db.destroy().await;
}
