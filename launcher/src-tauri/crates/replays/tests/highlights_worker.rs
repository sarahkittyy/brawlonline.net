//! The highlights worker's life against highlight_service.ts and utils/register_worker.ts
//! (tests/golden/worker.golden.ts): made at the first call, ended by the idle timer and at the
//! quit, and the work done without it when it cannot start; each step's answer and log lines.

mod common;

use common::{base64, golden, Diffs, TempDir};
use ppo_database::migrate_to_latest;
use ppo_database::Database;
use ppo_replays::highlights::highlight_service::{opened, HighlightService, HighlightSettings};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::Duration;

/// The log's sink is one for the process: one test at a time reads it.
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn log_line(line: &str) -> String {
    match (line.find(" in "), line.find(" ms: ")) {
        (Some(from), Some(to)) if from < to && line[from + 4..to].bytes().all(|b| b.is_ascii_digit()) => {
            format!("{} in N{}", &line[..from], &line[to..])
        }
        _ => line.to_string(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_worker_lives_as_the_originals_did() {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // The log names the replay by its path: Windows' file on Windows, the one made there elsewhere.
    let golden = golden(&ppo_common::testing::platform_golden("worker"));
    let dir = TempDir::new("highlights-worker");
    for (i, bytes) in golden["files"].as_array().unwrap().iter().enumerate() {
        std::fs::write(dir.path(&format!("{i}.brep")), base64(bytes.as_str().unwrap())).unwrap();
    }
    let captured = ppo_core::log::capture();
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    let settings = HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() };
    // The idle timer is the test's: `end_idle_worker` is what it does when it fires.
    let service = HighlightService::with_worker_idle(opened(db.clone()), move || settings.clone(), None);
    captured.take();
    let mut diffs = Diffs::default();
    for (n, step) in golden["steps"].as_array().unwrap().iter().enumerate() {
        let path = |step: &Value| dir.path(&format!("{}.brep", step["file"].as_i64().unwrap()));
        let answer = match step["op"].as_str().unwrap() {
            "stats" => match service.get_stats(&path(step)).await {
                Ok(_) => json!({ "ok": true }),
                Err(err) => json!({ "error": err.to_string() }),
            },
            "get" => match service.get_highlights(&path(step)).await {
                Ok(result) => json!({ "ok": true, "error": result.error }),
                Err(err) => json!({ "error": err.to_string() }),
            },
            "idle" => {
                service.end_idle_worker().await;
                step["answer"].clone()
            }
            "quit" => {
                service.quit().await;
                Value::Null
            }
            "spawnFails" => {
                service.fail_worker_start(step["message"].as_str());
                Value::Null
            }
            other => panic!("{other}"),
        };
        let log: Vec<Value> = captured
            .take()
            .iter()
            .map(|line| Value::String(log_line(&format!("{} ({}): {}", line.level.name(), line.scope, line.text).replace(&dir.root(), "<dir>"))))
            .collect();
        let case = format!("step {n} {}", step["op"]);
        diffs.check(&format!("{case} answer"), &answer, &step["answer"]);
        diffs.check(&format!("{case} log"), &Value::Array(log), &step["log"]);
    }
    diffs.finish(&ppo_common::testing::platform_golden("worker.json"));
    db.destroy().await;
}

/// The idle timer itself: the worker goes two minutes (here 300 ms) after the last call, and a call
/// within that time keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_worker_goes_after_its_idle_time() {
    let _lock = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let golden = golden("worker");
    let dir = TempDir::new("highlights-worker-idle");
    std::fs::write(dir.path("0.brep"), base64(golden["files"][0].as_str().unwrap())).unwrap();
    let captured = ppo_core::log::capture();
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    let settings = HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() };
    let service = HighlightService::with_worker_idle(opened(db.clone()), move || settings.clone(), Some(Duration::from_millis(300)));
    let lines = |captured: &ppo_core::log::Captured| -> Vec<String> { captured.take().iter().map(|line| line.text.clone()).collect() };
    captured.take();
    service.get_stats(&dir.path("0.brep")).await.unwrap();
    assert_eq!(lines(&captured)[..2], ["Spawning worker [highlights]...", "Worker [highlights] spawned successfully"]);
    service.get_stats(&dir.path("0.brep")).await.unwrap();
    assert!(!lines(&captured).iter().any(|line| line.contains("Spawning")));
    let mut ended = Vec::new();
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        ended.extend(lines(&captured));
        if ended.len() >= 2 {
            break;
        }
    }
    assert_eq!(ended, ["Disposing worker [highlights]...", "Terminating worker thread [highlights]..."]);
    db.destroy().await;
}
