//! A database with replays in it, both ways between the two launchers:
//!
//! - the one the Electron launcher made (tests/golden/filled.sqlite.gz, from queries.golden.ts) is
//!   opened by create_database and must answer every call and search of the golden file;
//! - the same rows written by this crate must give the same file, byte for byte, and that file is
//!   left in the build's folder for the TypeScript to open (tests/golden/check_rust_db.ts).
//!
//! The rows are those of Windows (folders joined with "\"), so the separator is set for the whole
//! process: a test binary of its own.

mod common;

use std::path::Path;

use ppo_database::database::open_connection;
use ppo_database::repositories::file_repository::override_path_sep;
use ppo_database::schema::HighlightCacheRecord;
use ppo_database::sqlite::{all_objects, run, Param, Statement};
use ppo_database::{create_database_blocking, Database};
use serde_json::{json, Value};

use common::{golden_json, gunzip, queries, without_times};

fn open(file: &Path) -> (Database, Vec<String>) {
    let captured = ppo_core::log::capture();
    let database = create_database_blocking(Some(file), Path::new("migrations")).unwrap();
    let log = captured.take().iter().map(|line| format!("{}: {}", line.level.name(), line.text)).collect();
    (database, log)
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> =
        std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// The two rows queries.golden.ts adds to the highlights cache, as src/replays writes them.
fn highlight_rows(root: &str) -> Vec<HighlightCacheRecord> {
    vec![
        HighlightCacheRecord {
            path: format!("{root}\\g0.brep"),
            size_bytes: 3000000000,
            mtime_ms: 1765600000123.4567,
            detector_version: 7,
            mode: "all".into(),
            result: "{\"highlights\":[]}".into(),
        },
        HighlightCacheRecord {
            path: format!("{root}\\g1.brep"),
            size_bytes: 1234,
            mtime_ms: 1765600000123.0,
            detector_version: 7,
            mode: "clips".into(),
            result: "{}".into(),
        },
    ]
}

#[test]
fn a_database_goes_between_the_two_launchers() {
    override_path_sep(Some('\\'));
    let golden = golden_json("queries.win32.json.gz");
    let root = golden["root"].as_str().unwrap().to_owned();
    let theirs = gunzip("filled.sqlite.gz");

    // This crate's: the rows as queries.golden.ts `filled` adds them (a transaction for each file
    // with its game and players), then the two rows of the highlights cache.
    let ours_dir = common::rust_dbs("rust-made");
    let ours_file = ours_dir.join("replays.sqlite");
    let (database, log) = open(&ours_file);
    // (A new file: the original "backs up" the empty file it made by reading its version.)
    assert!(log.iter().all(|line| line.starts_with("info: ")), "{log:?}");
    let inserts = golden["inserts"].as_array().unwrap();
    let mut start = 0;
    while start < inserts.len() {
        let end = (start + 1..inserts.len()).find(|i| inserts[*i]["fn"] == "insertFile").unwrap_or(inserts.len());
        let group: Vec<Value> = inserts[start..end].to_vec();
        database
            .transaction_blocking(move |trx| {
                for entry in &group {
                    queries::insert(trx, entry)?;
                }
                Ok(())
            })
            .unwrap();
        start = end;
    }
    for row in highlight_rows(&root) {
        database
            .call_blocking(move |db| {
                let statement = Statement::new(
                    "insert into \"highlight_cache\" (\"path\", \"size_bytes\", \"mtime_ms\", \"detector_version\", \"mode\", \"result\") values (?, ?, ?, ?, ?, ?)",
                    vec![
                        Param::text(row.path),
                        Param::number(row.size_bytes as f64),
                        Param::number(row.mtime_ms),
                        Param::number(row.detector_version as f64),
                        Param::text(row.mode),
                        Param::text(row.result),
                    ],
                );
                run(db, &statement).map(drop)
            })
            .unwrap();
    }
    database.destroy_blocking();
    assert_eq!(names(&ours_dir), ["replays.sqlite", "replays.sqlite.bak"]);

    let ours = without_times(std::fs::read(&ours_file).unwrap());
    let theirs_masked = without_times(theirs.clone());
    assert_eq!(ours.len(), theirs_masked.len(), "the file's size");
    let differing: Vec<usize> = (0..ours.len()).filter(|i| ours[*i] != theirs_masked[*i]).collect();
    assert!(differing.is_empty(), "{} bytes differ, the first at {:?}", differing.len(), &differing[..differing.len().min(40)]);

    // The Electron launcher's: opened as a profile's database is, nothing backed up or made new.
    let theirs_dir = common::scratch("electron-made");
    let theirs_file = theirs_dir.join("replays.sqlite");
    std::fs::write(&theirs_file, &theirs).unwrap();
    let (database, log) = open(&theirs_file);
    assert!(log.iter().all(|line| line.starts_with("info: ") && !line.contains("Backing up")), "{log:?}");
    assert!(log.contains(&"info: Current database user version is 2. Latest version is 2.".to_owned()), "{log:?}");
    let cache = database
        .call_blocking(|db| HighlightCacheRecord::all(db, &Statement::raw("select * from \"highlight_cache\" order by \"path\"")))
        .unwrap();
    assert_eq!(cache, highlight_rows(&root));
    let types = database
        .call_blocking(|db| all_objects(db, &Statement::raw("select typeof(size_bytes) || ' ' || typeof(mtime_ms) as t from highlight_cache order by path")))
        .unwrap();
    ppo_common::assert_json_eq!(json!(types), json!([{ "t": "integer real" }, { "t": "integer integer" }]));
    database.destroy_blocking();
    assert_eq!(names(&theirs_dir), ["replays.sqlite"]);

    // Every call, search and walk of the golden file, on the Electron launcher's rows.
    let db = open_connection(&theirs_file.to_string_lossy()).unwrap();
    queries::check_filled(&db, &golden);
}
