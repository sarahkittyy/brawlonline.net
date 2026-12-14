//! launcher/src/replays/highlights/all_highlights.test.ts, case by case, and the golden file of
//! the dates and the files found (tests/golden/clips.golden.ts).

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use common::{Diffs, TempDir};
use ppo_replays::highlights::all_highlights::{find_replay_files, replay_date, replay_date_in, AllHighlights, HighlightsSource};
use ppo_replays::highlights::types::{AllHighlightsEvent, ReplayHighlight, ReplayHighlights};
use ppo_replays::{js_date, node_path};
use serde_json::json;

fn result(n: i64) -> ReplayHighlights {
    let mut result = ReplayHighlights::empty(2);
    result.highlights = (0..n)
        .map(|i| ReplayHighlight {
            kind: "highlight".into(),
            attacker_port: 1,
            victim_port: 2,
            first_hit_frame: 100 * i,
            start_frame: 100 * i,
            end_frame: 100 * i + 60,
            kill: false,
            forms: None,
            score: i as f64,
        })
        .collect();
    result
}

fn folder() -> TempDir {
    let root = TempDir::new("all-highlights-");
    std::fs::create_dir_all(root.path("2026-10")).unwrap();
    for f in [
        "2026-10/2026-10-20 1635 Room G1 - a (Mario) vs b (Link).brep",
        "2026-10/2026-10-19 0722 Room G6 - a (Mario) vs b (Link).brep",
        "old.brep",
        "notes.txt",
        "2026-10/clip.mp4",
    ] {
        let parts: Vec<&str> = f.split('/').collect();
        let mut all = vec![root.root()];
        all.extend(parts.iter().map(|p| p.to_string()));
        std::fs::write(node_path::join(&all.iter().map(String::as_str).collect::<Vec<_>>()), "x").unwrap();
    }
    root
}

#[test]
fn finds_the_brep_files_in_the_folders_and_below() {
    let root = folder();
    let mut files: Vec<String> =
        find_replay_files(&[root.root(), root.root()]).iter().map(|f| node_path::relative(&root.root(), f)).collect();
    files.sort();
    assert_eq!(
        files,
        [
            node_path::join(&["2026-10", "2026-10-19 0722 Room G6 - a (Mario) vs b (Link).brep"]),
            node_path::join(&["2026-10", "2026-10-20 1635 Room G1 - a (Mario) vs b (Link).brep"]),
            "old.brep".to_string(),
        ]
    );
}

#[test]
fn dates_a_game_from_its_replays_name() {
    let root = folder();
    let tz = js_date::local_zone();
    let iso = replay_date(&node_path::join(&[&root.root(), "2026-10", "2026-10-20 1635 Room G1 - x.brep"]));
    let date = js_date::local_fields(js_date::date_parse(&iso, &tz), &tz).unwrap();
    assert_eq!((date.year, date.month + 1, date.date, date.hours, date.minutes), (2026, 10, 20, 16, 35));
}

struct Source {
    cached_file: String,
    found: HashMap<String, ReplayHighlights>,
}

impl HighlightsSource for Source {
    type Error = String;

    async fn cached(&self, full_path: &str) -> Option<ReplayHighlights> {
        (full_path == self.cached_file).then(|| result(1))
    }

    async fn get_highlights(&self, full_path: &str) -> Result<ReplayHighlights, String> {
        Ok(self.found[full_path].clone())
    }
}

#[tokio::test]
async fn lists_the_cached_ones_at_once_and_sends_the_others_as_they_are_found() {
    let root = folder();
    let files = find_replay_files(&[root.root()]);
    let with = |part: &str| files.iter().find(|f| f.contains(part)).unwrap().clone();
    let cached_file = with("1635");
    let found = HashMap::from([(with("0722"), result(2)), (files.iter().find(|f| f.ends_with("old.brep")).unwrap().clone(), result(0))]);
    let events: Arc<Mutex<Vec<AllHighlightsEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let finished = Arc::new(tokio::sync::Notify::new());
    let (sent, done) = (events.clone(), finished.clone());
    let folders = root.root();
    let index = AllHighlights::new(
        Source { cached_file: cached_file.clone(), found },
        move || vec![folders.clone()],
        move |e| {
            let last = e.done == e.total;
            sent.lock().unwrap().push(e);
            if last {
                done.notify_one();
            }
        },
    );
    let now = index.list().await;
    assert_eq!(now.games.iter().map(|g| g.path.clone()).collect::<Vec<_>>(), [cached_file]);
    assert_eq!((now.pending, now.total), (2, 3));
    assert_eq!(serde_json::to_value(&now).unwrap().as_object().unwrap().keys().collect::<Vec<_>>(), ["games", "pending", "total"]);
    finished.notified().await;
    // The one with highlights comes as a game; the one without, as progress only.
    let events = events.lock().unwrap().clone();
    let seen: Vec<(i64, Option<usize>)> = events.iter().map(|e| (e.total, e.game.as_ref().map(|g| g.highlights.highlights.len()))).collect();
    assert!(seen.contains(&(3, Some(2))), "{seen:?}");
    assert!(seen.contains(&(3, None)), "{seen:?}");
    assert_eq!(events.len(), 2);
    assert_eq!(events.iter().map(|e| e.done).collect::<Vec<_>>(), [2, 3]);
}

/// tests/golden/clips.golden.ts: `dates` (a replay's date from its name, in four time zones, and
/// from its file's time) and `found` (the replays of a tree of folders).
#[test]
fn golden_dates_and_files() {
    let golden = common::golden("clips");
    let mut diffs = Diffs::default();
    for case in golden["dates"].as_array().unwrap() {
        let tz: chrono_tz::Tz = case["zone"].as_str().unwrap().parse().unwrap();
        // (No such file: a name that is no date gives the time of no file.)
        diffs.check(&format!("date {}", case["file"]), &json!(replay_date_in(case["file"].as_str().unwrap(), &tz)), &case["output"]);
    }
    let dir = TempDir::new("golden-clips-");
    for case in golden["mtimes"].as_array().unwrap() {
        let path = dir.path(case["file"].as_str().unwrap());
        std::fs::write(&path, "x").unwrap();
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(case["mtime"].as_f64().unwrap());
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        diffs.check(&format!("mtime {}", case["file"]), &json!(replay_date(&path)), &case["output"]);
    }
    let tree = &golden["found"];
    let root = dir.path("tree");
    for file in tree["files"].as_array().unwrap() {
        let file = file.as_str().unwrap();
        let mut parts = vec![root.as_str()];
        parts.extend(file.split('/'));
        let full = node_path::join(&parts);
        if file.ends_with('/') {
            std::fs::create_dir_all(&full).unwrap();
        } else {
            std::fs::create_dir_all(std::path::Path::new(&full).parent().unwrap()).unwrap();
            std::fs::write(&full, "x").unwrap();
        }
    }
    let sep = node_path::sep().to_string();
    for case in tree["cases"].as_array().unwrap() {
        let folders: Vec<String> = case["folders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| {
                let f = f.as_str().unwrap();
                if f.is_empty() {
                    String::new()
                } else {
                    f.replacen("<tree>", &root, 1).split('/').collect::<Vec<_>>().join(&sep)
                }
            })
            .collect();
        let mut ours: Vec<String> = find_replay_files(&folders)
            .iter()
            .map(|f| format!("<tree>{}", f.strip_prefix(root.as_str()).unwrap()).split(sep.as_str()).collect::<Vec<_>>().join("/"))
            .collect();
        // (The order within a folder is the file system's.)
        ours.sort();
        diffs.check(&format!("found {}", case["folders"]), &json!(ours), &case["output"]);
    }
    diffs.finish("clips.json dates and files");
}
