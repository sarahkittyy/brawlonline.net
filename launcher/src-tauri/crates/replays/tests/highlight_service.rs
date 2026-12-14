//! highlight_service.ts has no tests of its own: this replays the steps of the golden file
//! (tests/golden/service.golden.ts) on the Rust service and compares every answer, every row of
//! the cache and the log.
//!
//! One test, as the log's sink is one for the whole process.

mod common;

use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use common::{Diffs, TempDir};
use ppo_database::schema::HighlightCacheRecord;
use ppo_database::sqlite::{run, Param, Statement};
use ppo_database::{migrate_to_latest, Database};
use ppo_replays::highlights::highlight_service::{opened, HighlightService, HighlightSettings};
use serde_json::{json, Value};

async fn new_db() -> Database {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    db
}

/// A time taken is written N.
fn log_line(line: &str) -> String {
    match (line.find(" in "), line.find(" ms: ")) {
        (Some(from), Some(to)) if from < to && line[from + 4..to].bytes().all(|b| b.is_ascii_digit()) => {
            format!("{} in N{}", &line[..from], &line[to..])
        }
        _ => line.to_string(),
    }
}

#[tokio::test]
async fn golden_service() {
    let golden = common::golden("service");
    let captured = ppo_core::log::capture();
    let dir = TempDir::new("golden-service-");
    for (i, file) in golden["files"].as_array().unwrap().iter().enumerate() {
        if let Some(bytes) = file["bytes"].as_str() {
            let path = dir.path(&format!("{i}.brep"));
            std::fs::write(&path, common::base64(bytes)).unwrap();
            let at = UNIX_EPOCH + Duration::from_secs_f64(file["mtime"].as_f64().unwrap());
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        }
    }
    let path_of = |step: &Value| dir.path(&format!("{}.brep", step["file"].as_i64().unwrap()));
    let escaped_dir = serde_json::to_string(&dir.root()).unwrap();
    let escaped_dir = &escaped_dir[1..escaped_dir.len() - 1];

    let settings = Arc::new(Mutex::new(HighlightSettings { detect_highlights: true, clip_on_lrz: true, clip_hotkeys: Vec::new() }));
    let mut db: Option<Database> = None;
    let mut service: Option<HighlightService> = None;
    let mut diffs = Diffs::default();
    captured.take();
    for (n, step) in golden["steps"].as_array().unwrap().iter().enumerate() {
        let op = step["op"].as_str().unwrap();
        let output = match op {
            "newDb" => {
                if let Some(old) = db.take() {
                    old.destroy().await;
                }
                let new = new_db().await;
                let now = settings.clone();
                service = Some(HighlightService::new(opened(new.clone()), move || now.lock().unwrap().clone()));
                db = Some(new);
                Value::Null
            }
            "settings" => {
                let value = &step["value"];
                *settings.lock().unwrap() = HighlightSettings {
                    detect_highlights: value["detectHighlights"].as_bool().unwrap(),
                    clip_on_lrz: value["clipOnLrz"].as_bool().unwrap(),
                    clip_hotkeys: value["clipHotkeys"].as_array().unwrap().clone(),
                };
                Value::Null
            }
            "cached" => serde_json::to_value(service.as_ref().unwrap().cached(&path_of(step)).await).unwrap(),
            "get" => match service.as_ref().unwrap().get_highlights(&path_of(step)).await {
                Ok(result) => serde_json::to_value(result).unwrap(),
                Err(err) => json!({ "error": err.to_string() }),
            },
            "stats" => match service.as_ref().unwrap().get_stats(&path_of(step)).await {
                Ok(stats) => serde_json::to_value(stats).unwrap(),
                Err(err) => json!({ "error": err.to_string() }),
            },
            "row" => {
                let path = path_of(step);
                let rows = db
                    .as_ref()
                    .unwrap()
                    .call(move |db| {
                        HighlightCacheRecord::all(db, &Statement::new("select * from \"highlight_cache\" where \"path\" = ?", vec![Param::text(path)]))
                    })
                    .await
                    .unwrap();
                match rows.first() {
                    Some(row) => json!({
                        "size_bytes": row.size_bytes,
                        "mtime_ms": row.mtime_ms,
                        "detector_version": row.detector_version,
                        "mode": row.mode,
                        "result": row.result,
                    }),
                    None => Value::Null,
                }
            }
            "setRow" => {
                let row = &step["row"];
                let parameters = vec![
                    Param::text(path_of(step)),
                    Param::number(row["size_bytes"].as_f64().unwrap()),
                    Param::number(row["mtime_ms"].as_f64().unwrap()),
                    Param::number(row["detector_version"].as_f64().unwrap()),
                    Param::text(row["mode"].as_str().unwrap()),
                    Param::text(row["result"].as_str().unwrap()),
                ];
                db.as_ref()
                    .unwrap()
                    .call(move |db| {
                        run(
                            db,
                            &Statement::new(
                                "insert or replace into \"highlight_cache\" (\"path\", \"size_bytes\", \"mtime_ms\", \"detector_version\", \"mode\", \"result\") values (?, ?, ?, ?, ?, ?)",
                                parameters,
                            ),
                        )
                    })
                    .await
                    .unwrap();
                Value::Null
            }
            other => panic!("step {other}"),
        };
        // (The script's worker cannot start and its lines are left out; the worker's own lines are
        // tests/highlights_worker.rs'.)
        let log: Vec<String> = captured
            .take()
            .iter()
            .map(|line| log_line(&format!("{} ({}): {}", line.level.name(), line.scope, line.text)))
            .filter(|line| !(line.starts_with("debug (): ") && line.contains("[highlights]")))
            .collect();
        let ours = serde_json::to_string(&json!({ "output": output, "log": log })).unwrap().replace(escaped_dir, "<dir>");
        let theirs_log: Vec<String> = step["log"].as_array().unwrap().iter().map(|line| log_line(line.as_str().unwrap())).collect();
        let theirs = json!({ "output": step["output"], "log": theirs_log });
        // A log line naming a file in the folder has Windows' separator in the golden file.
        let windows_answer = theirs.to_string().contains("<dir>\\\\");
        diffs.check_unless_windows_answer(&format!("step {n}: {op} {}", step["file"]), &serde_json::from_str(&ours).unwrap(), &theirs, windows_answer);
    }
    diffs.finish("service.json");
}
