//! The database file against what the TypeScript made (tests/golden/schema.golden.ts): the schema
//! after each migration, the statements that make it, the file's bytes, and what create_database
//! does and logs for each state it can find a file in. The files it starts from are the ones the
//! TypeScript made (empty_m<N>.sqlite.gz), so each case is also the Electron launcher's database
//! opened by this one.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ppo_core::log::Line;
use ppo_database::database::open_connection;
use ppo_database::migrate_to_latest::{MigrationDirection, MigrationStatus};
use ppo_database::sqlite::{all_objects, capture_statements, run, Statement};
use ppo_database::{create_database_blocking, migrate_to_latest, migrations, Connection, Database, MigrateToLatestOptions};
use serde_json::{json, Value};

use common::{golden_json, gunzip, scratch};

/// The log is one for the process: the tests that read it take turns.
static LOG: Mutex<()> = Mutex::new(());

fn master(db: &Connection) -> Value {
    json!(all_objects(db, &Statement::raw("select type, name, tbl_name, sql from sqlite_master")).unwrap())
}

fn first_value(db: &Connection, sql: &str) -> Value {
    all_objects(db, &Statement::raw(sql)).unwrap()[0].values().next().unwrap().clone()
}

fn files(dir: &Path) -> Vec<(String, u64)> {
    let mut list: Vec<(String, u64)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap())
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.metadata().unwrap().len()))
        .collect();
    list.sort();
    list
}

/// schema.golden.ts `makeFile`: a new file as create_database leaves one, with the first `count` migrations.
fn make_file(file: &Path, count: usize, user_version: i64) -> Vec<Statement> {
    let source = file.to_string_lossy().into_owned();
    let fresh = open_connection(&source).unwrap();
    fresh.pragma_update(None, "user_version", user_version).unwrap();
    drop(fresh);
    let db = open_connection(&source).unwrap();
    for pragma in ["journal_mode = WAL", "synchronous = NORMAL", "cache_size = -32000", "temp_store = MEMORY", "page_size = 8192"] {
        all_objects(&db, &Statement::raw(format!("PRAGMA {pragma}"))).unwrap();
    }
    let provider = migrations::all().into_iter().take(count).collect();
    let (results, statements) = capture_statements(|| {
        migrate_to_latest(&db, Path::new("unused"), Some(MigrateToLatestOptions { custom_provider: Some(provider) })).unwrap()
    });
    assert_eq!(results.len(), count);
    assert!(results.iter().all(|r| r.direction == MigrationDirection::Up && r.status == MigrationStatus::Success));
    statements
}

fn is_iso_time(text: &[u8]) -> bool {
    let shape = b"dddd-dd-ddTdd:dd:dd.dddZ";
    text.len() == shape.len() && text.iter().zip(shape).all(|(b, s)| if *s == b'd' { b.is_ascii_digit() } else { b == s })
}

/// The file's bytes with every time of `toISOString` blanked (the `kysely_migration` rows have the
/// time each migration ran).
fn without_times(mut bytes: Vec<u8>) -> Vec<u8> {
    let mut at = 0;
    while at + 24 <= bytes.len() {
        if is_iso_time(&bytes[at..at + 24]) {
            bytes[at..at + 24].fill(b'#');
            at += 24;
        } else {
            at += 1;
        }
    }
    bytes
}

#[test]
fn sqlite_is_the_version_the_electron_launcher_has() {
    let golden = golden_json("schema.json");
    let db = open_connection(":memory:").unwrap();
    assert_eq!(first_value(&db, "select sqlite_version()"), golden["sqliteVersion"]);
    // What better-sqlite3 has on by its build: foreign keys (deleting a file deletes its game).
    assert_eq!(first_value(&db, "PRAGMA foreign_keys"), json!(1));
}

#[test]
fn each_migration_runs_the_statements_kysely_ran_and_leaves_the_same_file() {
    let golden = golden_json("schema.json");
    let dir = scratch("schema-levels");
    let names: Vec<&str> = golden["migrationNames"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
    assert_eq!(names, migrations::all().iter().map(|m| m.name).collect::<Vec<_>>());

    for level in golden["levels"].as_array().unwrap() {
        let count = level["migrations"].as_u64().unwrap() as usize;
        let file = dir.join(format!("rust_m{count}.sqlite"));
        let statements = make_file(&file, count, 2);

        // The statements that write, in order (kysely's log has neither its transaction's begin
        // and commit, nor what it reads to know which tables exist).
        let writes: Vec<&Statement> = statements
            .iter()
            .filter(|s| !s.sql.starts_with("select") && !s.sql.contains("sqlite_master") && s.sql != "begin" && s.sql != "commit")
            .collect();
        let expected = level["writes"].as_array().unwrap();
        assert_eq!(writes.len(), expected.len(), "level {count}");
        for (ours, theirs) in writes.iter().zip(expected) {
            assert_eq!(ours.sql, theirs["sql"].as_str().unwrap(), "level {count}");
            let mut parameters: Vec<Value> = ours.parameters.iter().map(|p| p.to_json()).collect();
            if theirs["parameters"].as_array().unwrap().last() == Some(&json!("<now>")) {
                let time = parameters.pop().unwrap();
                assert!(is_iso_time(time.as_str().unwrap().as_bytes()), "{time}");
                parameters.push(json!("<now>"));
            }
            assert_eq!(json!(parameters), theirs["parameters"], "level {count}: {}", ours.sql);
        }

        let db = open_connection(&file.to_string_lossy()).unwrap();
        assert_eq!(master(&db).to_string(), level["master"].to_string(), "level {count}");
        let rows = all_objects(&db, &Statement::raw("select name from kysely_migration")).unwrap();
        assert_eq!(json!(rows.iter().map(|r| r["name"].clone()).collect::<Vec<_>>()), level["migrationRows"]);
        assert_eq!(json!(all_objects(&db, &Statement::raw("select * from kysely_migration_lock")).unwrap()), level["lockRows"]);
        assert_eq!(first_value(&db, "PRAGMA user_version"), level["userVersion"]);
        assert_eq!(first_value(&db, "PRAGMA journal_mode"), level["journalMode"]);
        assert_eq!(first_value(&db, "PRAGMA page_size"), level["pageSize"]);
        drop(db);
        assert_eq!(json!(std::fs::metadata(&file).unwrap().len()), level["size"], "level {count}");

        // Byte for byte the file the TypeScript made, but for the times the migrations ran.
        let ours = without_times(std::fs::read(&file).unwrap());
        let theirs = without_times(gunzip(&format!("empty_m{count}.sqlite.gz")));
        assert_eq!(ours.len(), theirs.len());
        let differing: Vec<usize> = (0..ours.len()).filter(|i| ours[*i] != theirs[*i]).collect();
        assert!(differing.is_empty(), "level {count}: bytes differ at {:?}", &differing[..differing.len().min(40)]);
    }

    // For tests/golden/check_rust_db.ts: the files stay in the scratch folder.
    println!("rust-made databases: {}", dir.display());
}

/// The scenario's file and folder as schema.golden.ts prepares them, from the TypeScript's own files.
fn prepare(name: &str, dir: &Path, file: &Path) {
    let from_golden = |count: usize| std::fs::write(file, gunzip(&format!("empty_m{count}.sqlite.gz"))).unwrap();
    let sql = |statement: &str| {
        let db = open_connection(&file.to_string_lossy()).unwrap();
        run(&db, &Statement::raw(statement)).unwrap();
    };
    match name {
        "new" | "memory" => {}
        "current" => {
            from_golden(4);
            sql("insert into file (folder, name) values ('f', 'kept.brep')");
        }
        "old_user_version" => {
            from_golden(3);
            sql("PRAGMA user_version = 1");
            sql("insert into file (folder, name) values ('f', 'old.brep')");
            std::fs::write(format!("{}.bak", file.display()), "an older backup").unwrap();
        }
        "newer_user_version" => {
            from_golden(4);
            sql("PRAGMA user_version = 3");
        }
        "not_a_database" => std::fs::write(
            file,
            "this is not a database, but it is longer than a hundred bytes so that SQLite reads a header from it.....",
        )
        .unwrap(),
        "empty_file" => std::fs::write(file, "").unwrap(),
        "partial_m1" | "partial_m2" | "partial_m3" => {
            from_golden(name[9..].parse().unwrap());
            sql("insert into file (folder, name) values ('f', 'kept.brep')");
        }
        "missing_directory" => std::fs::remove_dir_all(dir).unwrap(),
        "future_migration" => {
            from_golden(4);
            sql("insert into kysely_migration values ('20990101T0000_future', '2099-01-01T00:00:00.000Z')");
        }
        "migrations_out_of_order" => {
            from_golden(4);
            sql("delete from kysely_migration where name = '20231030T2041_initial'");
        }
        other => panic!("no such scenario: {other}"),
    }
}

fn names(dir: &Path) -> Value {
    if dir.exists() {
        json!(files(dir).into_iter().map(|(name, _)| name).collect::<Vec<_>>())
    } else {
        Value::Null
    }
}

fn through<T: Send + 'static>(db: &Database, f: impl FnOnce(&Connection) -> T + Send + 'static) -> T {
    db.call_blocking(move |db| Ok(f(db))).unwrap()
}

#[test]
fn create_database_does_and_logs_what_the_original_did() {
    let _turn = LOG.lock().unwrap();
    let golden = golden_json("schema.json");
    let latest = golden["levels"].as_array().unwrap().last().unwrap()["master"].clone();
    let migrations_folder = PathBuf::from("the").join("migrations folder");

    for scenario in golden["createDatabase"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        // Made on Windows, where a file that is open cannot be moved or deleted: these end there
        // with "Unable to recreate database", elsewhere with a new database.
        if !cfg!(windows) && matches!(name, "not_a_database" | "future_migration" | "migrations_out_of_order") {
            continue;
        }
        let dir = scratch(&format!("schema-{name}"));
        let file = dir.join("replays.sqlite");
        prepare(name, &dir, &file);
        let before = if dir.exists() { json!(files(&dir)) } else { Value::Null };
        assert_eq!(before, scenario["before"], "{name}: before");

        let captured = ppo_core::log::capture();
        let database = create_database_blocking(if name == "memory" { None } else { Some(&file) }, &migrations_folder);
        let dir_text = format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR);
        let expected_text = |text: &str| {
            text.replace("<migrations>", &migrations_folder.to_string_lossy()).replace("<dir>\\", &dir_text)
        };
        let log: Vec<String> = captured.take().iter().map(|Line { level, scope, text }| {
            assert_eq!(*scope, "");
            format!("{}: {text}", level.name())
        }).collect();
        let expected_log: Vec<String> = scenario["log"].as_array().unwrap().iter().map(|l| expected_text(l.as_str().unwrap())).collect();
        assert_eq!(log, expected_log, "{name}: log");
        assert_eq!(names(&dir), scenario["open"], "{name}: files while open");

        match (database, scenario.get("error")) {
            (Err(error), Some(expected)) => assert_eq!(error.to_string(), expected_text(expected.as_str().unwrap()), "{name}"),
            (Ok(database), None) => {
                for (pragma, expected) in scenario["pragmas"].as_object().unwrap() {
                    let sql = format!("PRAGMA {pragma}");
                    assert_eq!(through(&database, move |db| first_value(db, &sql)), *expected, "{name}: {pragma}");
                }
                let expected_master = if scenario["master"] == "latest" { &latest } else { &scenario["master"] };
                assert_eq!(through(&database, master).to_string(), expected_master.to_string(), "{name}: schema");
                let rows = through(&database, |db| all_objects(db, &Statement::raw("select name from kysely_migration")).unwrap());
                assert_eq!(json!(rows.iter().map(|r| r["name"].clone()).collect::<Vec<_>>()), scenario["migrationRows"], "{name}");
                assert_eq!(through(&database, |db| first_value(db, "select count(*) as n from file")), scenario["fileRows"], "{name}");
                database.destroy_blocking();
                let closed: Vec<Value> = files(&dir)
                    .into_iter()
                    .map(|(file, size)| {
                        if file.ends_with(".bak") {
                            json!([file, size])
                        } else if size > 0 {
                            json!([file, "some"])
                        } else {
                            json!([file, 0])
                        }
                    })
                    .collect();
                assert_eq!(json!(closed), scenario["closed"], "{name}: files when closed");
            }
            (ours, theirs) => panic!("{name}: {:?} but the original gave {theirs:?}", ours.map(|_| "a database")),
        }
    }
}

#[test]
fn a_database_can_be_awaited_and_used_from_async_code() {
    let _turn = LOG.lock().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    runtime.block_on(async {
        let db = ppo_database::create_database(None, Path::new("migrations")).await.unwrap();
        let file = db
            .transaction(|trx| {
                let file = ppo_database::FileRepository::insert_file(trx, &common::a_mock_file())?;
                ppo_database::GameRepository::insert_game(trx, &common::a_mock_game_with(file._id))?;
                Ok(file)
            })
            .await
            .unwrap();
        assert_eq!(file._id, 1);
        // A transaction that fails leaves nothing, and its error is as the original's worker gave it.
        let failed = db
            .transaction(|trx| {
                ppo_database::FileRepository::insert_file(trx, &common::a_mock_file_with("other", "name"))?;
                ppo_database::FileRepository::insert_file(trx, &common::a_mock_file())
            })
            .await
            .unwrap_err();
        assert_eq!(failed.to_string(), "[object Object]");
        assert_eq!(failed.code(), Some("SQLITE_CONSTRAINT_UNIQUE"));
        assert_eq!(db.call(|db| Ok(common::get_row_count(db, "file"))).await.unwrap(), 1);
        db.destroy().await;
        let after = db.call(|db| Ok(common::get_row_count(db, "file"))).await.unwrap_err();
        assert_eq!(after.to_string(), "Error: driver has already been destroyed");
    });
}
