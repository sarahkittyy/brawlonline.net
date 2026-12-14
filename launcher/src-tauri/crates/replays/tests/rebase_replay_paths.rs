//! launcher/src/replays/rebase_replay_paths.test.ts, and the golden file of the moves
//! (tests/golden/rebase.golden.ts).
// (The golden test is Windows' only: its helpers are unused elsewhere.)
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod common;

use common::Diffs;
use ppo_database::schema::NewFile;
use ppo_database::sqlite::{all_objects, capture_statements, run, Param, Statement};
use ppo_database::{migrate_to_latest, Connection, Database, DatabaseError, FileRepository};
use ppo_common::node_path;
use ppo_replays::rebase_replay_paths::{rebase_replay_paths, rebase_replay_paths_on, FolderMove};
use serde_json::{json, Value};

/// init_test_db.ts: a database in memory with every migration.
async fn init_test_db() -> Database {
    let db = Database::open(":memory:");
    db.call(|db| migrate_to_latest(db, std::path::Path::new("migrations"), None).map(|_| ())).await.unwrap();
    db
}

/// mocks.ts `aMockFileWith({ folder, name })`.
fn a_mock_file_with(folder: &str, name: &str) -> NewFile {
    NewFile { _id: None, folder: folder.into(), name: name.into(), size_bytes: Some(123), birth_time: None }
}

fn insert_cached(db: &Connection, path: &str) -> Result<(), DatabaseError> {
    run(
        db,
        &Statement::new(
            "insert into \"highlight_cache\" (\"path\", \"size_bytes\", \"mtime_ms\", \"detector_version\", \"mode\", \"result\") values (?, ?, ?, ?, ?, ?)",
            vec![Param::text(path), Param::Integer(1), Param::Integer(2), Param::Integer(3), Param::text("m"), Param::text("{}")],
        ),
    )?;
    Ok(())
}

fn column(db: &Connection, sql: &str, name: &str) -> Result<Vec<String>, DatabaseError> {
    Ok(all_objects(db, &Statement::raw(sql))?.into_iter().map(|row| row[name].as_str().unwrap().to_string()).collect())
}

#[tokio::test]
async fn gives_the_moved_folders_files_and_highlights_their_new_paths_nothing_else() {
    let db = init_test_db().await;
    let from = node_path::resolve(&["/Documents/Brawl Online \u{1F3AE}"]);
    let to = node_path::resolve(&["/Games/Brawl Online/Replays"]);
    let other = format!("{from} (2)");
    let folders = vec![from.clone(), node_path::join(&[&from, "2026-10"]), other.clone(), to.clone()];
    db.call(move |db| {
        // (The last one: the replay browser read the moved files in their new folder before this ran.)
        for folder in &folders {
            FileRepository::insert_file(db, &a_mock_file_with(folder, "a.brep"))?;
            insert_cached(db, &node_path::join(&[folder, "a.brep"]))?;
        }
        Ok(())
    })
    .await
    .unwrap();

    rebase_replay_paths(&db, &FolderMove { from: from.clone(), to: to.clone() }).await.unwrap();

    let (folders, mut cached) = db
        .call(|db| {
            Ok((
                column(db, "select \"folder\" from \"file\" order by \"_id\"", "folder")?,
                column(db, "select \"path\" from \"highlight_cache\"", "path")?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(folders, [to.clone(), node_path::join(&[&to, "2026-10"]), other.clone()]);
    cached.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut expected =
        vec![node_path::join(&[&to, "a.brep"]), node_path::join(&[&to, "2026-10", "a.brep"]), node_path::join(&[&other, "a.brep"])];
    expected.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    assert_eq!(cached, expected);
    db.destroy().await;
}

/// The root as the golden file writes it ("<R>"): `path.resolve(path.sep)` without its separator.
fn root() -> String {
    let sep = node_path::sep();
    node_path::resolve(&[&sep.to_string()]).trim_end_matches(['\\', '/']).to_string()
}

/// The system's path of a written one ("/" between its parts).
fn real(written: &str) -> String {
    written.split('/').collect::<Vec<_>>().join(&node_path::sep().to_string()).replacen("<R>", &root(), 1)
}

/// A path of the system as the golden file writes it.
fn written(p: &str) -> String {
    let root = root();
    let sep = node_path::sep();
    let rooted = if root.is_empty() { p.starts_with(sep) } else { p.starts_with(&root) };
    let text = if rooted { format!("<R>{}", &p[root.len()..]) } else { p.to_string() };
    text.split(sep).collect::<Vec<_>>().join("/")
}

/// The statements a move ran and the rows of both tables after it, as the TypeScript's were:
/// `{failed, statements: [{sql, parameters}], files: [[folder, name]], cached: [path]}`, the rows
/// in the tables' own order.
// Windows' answer: every case's statements hold the length of a real path, and the golden file's root
// is a drive ("D:"), where macOS' and Linux' is "" (UNIX_BUILD.md).
#[cfg(windows)]
#[test]
fn golden_rebase() {
    let golden = common::golden("rebase");
    let mut diffs = Diffs::default();
    for case in golden["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let db = ppo_database::database::open_connection(":memory:").unwrap();
        migrate_to_latest(&db, std::path::Path::new("migrations"), None).unwrap();
        for file in case["files"].as_array().unwrap() {
            FileRepository::insert_file(&db, &a_mock_file_with(&real(file[0].as_str().unwrap()), file[1].as_str().unwrap())).unwrap();
        }
        for path in case["cached"].as_array().unwrap() {
            insert_cached(&db, &real(path.as_str().unwrap())).unwrap();
        }
        // (As rebase_replay_paths does before it goes to the database's thread.)
        let from = node_path::resolve(&[&real(case["from"].as_str().unwrap())]);
        let to = node_path::resolve(&[&real(case["to"].as_str().unwrap())]);
        let (result, ran) = capture_statements(|| rebase_replay_paths_on(&db, &from, &to));
        // (kysely's log has a transaction's begin and commit too.)
        let statements: Vec<Value> = ran
            .iter()
            .map(|s| {
                let parameters: Vec<Value> = s
                    .parameters
                    .iter()
                    .map(|p| match p {
                        Param::Text(text) => json!(written(text)),
                        Param::Integer(i) => json!(i),
                        Param::Real(f) => json!(f),
                        Param::Null => Value::Null,
                    })
                    .collect();
                json!({ "sql": s.sql, "parameters": parameters })
            })
            .collect();
        let files: Vec<Value> = all_objects(&db, &Statement::raw("select \"folder\", \"name\" from \"file\" order by \"_id\""))
            .unwrap()
            .into_iter()
            .map(|row| json!([written(row["folder"].as_str().unwrap()), row["name"]]))
            .collect();
        let cached: Vec<String> =
            column(&db, "select \"path\" from \"highlight_cache\" order by rowid", "path").unwrap().iter().map(|p| written(p)).collect();
        diffs.check(
            name,
            &json!({ "failed": result.is_err(), "statements": statements, "files": files, "cached": cached }),
            &case["after"],
        );
    }
    diffs.finish("rebase.json");
}
