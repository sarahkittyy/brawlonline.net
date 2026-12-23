//! The strings the Highlights tab's filter looks through: kept, searched, starred, moved, and found in the background.

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use common::TempDir;
use ppo_common::node_path;
use ppo_database::{migrate_to_latest, Database};
use ppo_replays::highlights::highlight_service::{opened, HighlightService, HighlightSettings};
use ppo_replays::highlights::string_search::HighlightStrings;
use ppo_replays::highlights::strings::{
    keep, known, search, starred, FoundOrder, FoundString, HighlightCriteria, StarredString, StringSearch, StringsFound, Whose,
};
use ppo_replays::highlights::types::{HighlightPlayer, Keys, ReplayHighlight, ReplayHighlights};
use ppo_replays::rebase_replay_paths::{rebase_replay_paths, FolderMove};

async fn new_db() -> Database {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    db
}

/// A string that starts at `start`: 3 moves, 25%, from 10%, clean, no KO.
fn string(attacker: i64, start: i64, change: impl Fn(&mut FoundString)) -> FoundString {
    let mut string = FoundString {
        highlight: ReplayHighlight {
            kind: "highlight".into(),
            attacker_port: attacker,
            victim_port: 3 - attacker,
            first_hit_frame: start + 90,
            start_frame: start,
            end_frame: start + 300,
            kill: false,
            forms: None,
            score: start as f64 / 100.0,
        },
        moves: 3,
        move_kinds: 3,
        damage: 25.0,
        start_percent: 10.0,
        densest_moves_1s: 2,
        inputs_per_s: 6.0,
        whiffs: 0,
    };
    change(&mut string);
    string
}

/// A game port 1 recorded.
fn game(strings: Vec<FoundString>) -> ReplayHighlights {
    let player = |port| HighlightPlayer { port, display_name: format!("p{port}"), connect_code: String::new(), character_id: 0, costume: 0, team_id: None };
    ReplayHighlights {
        players: vec![player(1), player(2)],
        recorder_port: Some(Some(1)),
        stage_id: Some(Some(2)),
        keys: Keys::Analyzed,
        strings,
        ..ReplayHighlights::empty(7)
    }
}

fn starts(found: &StringsFound) -> Vec<i64> {
    found.games.iter().flat_map(|g| g.highlights.highlights.iter().map(|h| h.start_frame)).collect()
}

#[tokio::test]
async fn a_search_finds_the_strings_that_fit() {
    let db = new_db().await;
    let old = game(vec![
        string(1, 100, |s| s.highlight.kill = true),
        string(2, 200, |s| {
            s.moves = 6;
            s.start_percent = 0.4;
            s.whiffs = 2;
        }),
        string(1, 300, |s| s.damage = f64::NAN),
    ]);
    let new = game(vec![string(1, 400, |s| {
        s.damage = 60.0;
        s.densest_moves_1s = 5;
        s.inputs_per_s = 14.5;
        s.move_kinds = 2;
    })]);
    let gone = game(vec![string(1, 500, |_| {})]);
    let files: HashSet<String> = ["old.brep", "new.brep"].map(String::from).into();
    db.call(move |db| {
        keep(db, "old.brep", 5.0, 6.0, "2026-10-01T00:00:00.000Z", &old)?;
        keep(db, "new.brep", 5.0, 6.0, "2026-10-02T00:00:00.000Z", &new)?;
        keep(db, "gone.brep", 5.0, 6.0, "2026-10-03T00:00:00.000Z", &gone)?;
        // Read again: in place of the first time's.
        keep(db, "old.brep", 5.0, 7.0, "2026-10-01T00:00:00.000Z", &old)?;
        assert_eq!(known(db)?["old.brep"], (5.0, 7.0));

        let find = |criteria: HighlightCriteria| search(db, &StringSearch { criteria, ..Default::default() }, &files).map(|f| starts(&f));
        let any = HighlightCriteria::default;
        // (Newest first; not the damaged one, nor the replay that is gone.)
        assert_eq!(find(any())?, [400, 100, 200]);
        assert_eq!(find(HighlightCriteria { kill: true, ..any() })?, [100]);
        assert_eq!(find(HighlightCriteria { min_moves: Some(4.0), ..any() })?, [200]);
        assert_eq!(find(HighlightCriteria { min_damage: Some(60.0), ..any() })?, [400]);
        assert_eq!(find(HighlightCriteria { max_start_percent: Some(0.0), ..any() })?, [200]);
        assert_eq!(find(HighlightCriteria { max_start_percent: Some(10.0), ..any() })?, [400, 100, 200]);
        assert_eq!(find(HighlightCriteria { min_moves_in_second: Some(4.0), ..any() })?, [400]);
        assert_eq!(find(HighlightCriteria { min_inputs_per_second: Some(14.0), ..any() })?, [400]);
        assert_eq!(find(HighlightCriteria { min_different_moves: Some(3.0), ..any() })?, [100, 200]);
        assert_eq!(find(HighlightCriteria { max_missed: Some(0.0), ..any() })?, [400, 100]);
        assert_eq!(find(HighlightCriteria { max_missed: Some(0.0), kill: true, ..any() })?, [100]);

        let of = |whose, order| search(db, &StringSearch { criteria: any(), whose, order }, &files).map(|f| starts(&f));
        assert_eq!(of(Whose::Mine, FoundOrder::Newest)?, [400, 100]);
        assert_eq!(of(Whose::Opponents, FoundOrder::Newest)?, [200]);
        assert_eq!(of(Whose::All, FoundOrder::Best)?, [400, 200, 100]);

        let star = |path: &str, start_frame| StarredString { path: path.into(), start_frame };
        let found = starred(db, &[star("old.brep", 200), star("new.brep", 1), star("gone.brep", 500)], &files)?;
        assert_eq!(starts(&found), [200]);
        let game = &found.games[0];
        assert_eq!((game.path.as_str(), game.date.as_str()), ("old.brep", "2026-10-01T00:00:00.000Z"));
        assert_eq!((game.highlights.players.len(), game.highlights.stage_id), (2, Some(Some(2))));
        Ok(())
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_moved_folders_replays_keep_their_strings() {
    let db = new_db().await;
    let (from, to) = (node_path::resolve(&["/a"]), node_path::resolve(&["/b"]));
    let path = node_path::join(&[&from, "x.brep"]);
    db.call(move |db| keep(db, &path, 1.0, 2.0, "", &game(vec![string(1, 100, |_| {})]))).await.unwrap();
    rebase_replay_paths(&db, &FolderMove { from, to: to.clone() }).await.unwrap();
    let kept = db.call(known).await.unwrap();
    assert_eq!(kept.into_iter().collect::<Vec<_>>(), [(node_path::join(&[&to, "x.brep"]), (1.0, 2.0))]);
}

/// The golden files' replays (tests/golden/service.json), one of them not to be read.
#[tokio::test]
async fn the_replays_are_looked_at_once_in_the_background() {
    let golden = common::golden("service");
    let dir = TempDir::new("strings-");
    let mut replays = 0;
    for (i, file) in golden["files"].as_array().unwrap().iter().enumerate() {
        if let Some(bytes) = file["bytes"].as_str() {
            std::fs::write(dir.path(&format!("{i}.brep")), common::base64(bytes)).unwrap();
            replays += 1;
        }
    }
    let settings = || HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() };
    let service = HighlightService::with_worker_idle(opened(new_db().await), settings, None);
    // One whose highlights are known, from before strings were kept or not: found as the others.
    let events = Arc::new(Mutex::new(Vec::new()));
    let finished = Arc::new(tokio::sync::Notify::new());
    let (sent, done, folder) = (events.clone(), finished.clone(), dir.root());
    let strings = HighlightStrings::new(
        service.clone(),
        move || vec![folder.clone()],
        move |progress| {
            sent.lock().unwrap().push(progress.done);
            if progress.done == progress.total {
                done.notify_one();
            }
        },
    );
    let first = strings.start().await.unwrap();
    assert_eq!((first.done, first.total), (0, replays));
    finished.notified().await;
    assert_eq!(*events.lock().unwrap(), (1..=replays).collect::<Vec<_>>());

    // Every highlight of the list is among the strings, as the list has it.
    let found = strings.search(StringSearch::default()).await.unwrap();
    for file in std::fs::read_dir(dir.root()).unwrap() {
        let path = file.unwrap().path().to_string_lossy().into_owned();
        let listed = service.get_highlights(&path).await.unwrap().highlights;
        let strings = found.games.iter().find(|g| g.path == path).map(|g| g.highlights.highlights.clone()).unwrap_or_default();
        assert!(listed.iter().all(|h| strings.contains(h)), "{path}: {listed:?} not in {strings:?}");
    }

    // Nothing is left to look at, not the one that could not be read either.
    let again = strings.start().await.unwrap();
    assert_eq!((again.done, again.total), (replays, replays));
    service.end_idle_worker().await;
}
