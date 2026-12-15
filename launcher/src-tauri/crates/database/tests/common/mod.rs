//! What the tests share: the tests' database (tests/init_test_db.ts), their rows (tests/mocks.ts),
//! and the golden files.
#![allow(dead_code)]

use std::io::Read;
use std::path::PathBuf;

use ppo_database::schema::{NewFile, NewGame, NewPlayer};
use ppo_database::sqlite::{all_objects, Statement};
use ppo_database::{migrate_to_latest, Connection};

/// init_test_db.ts: a database in memory with every migration.
pub fn init_test_db() -> Connection {
    let db = ppo_database::database::open_connection(":memory:").unwrap();
    migrate_to_latest(&db, std::path::Path::new("migrations"), None).unwrap();
    db
}

/// mocks.ts `aMockFileWith()`: change the fields a test needs with `NewFile { name: ..., ..a_mock_file() }`.
pub fn a_mock_file() -> NewFile {
    NewFile { _id: None, folder: "folder".into(), name: "file_name".into(), size_bytes: Some(123), birth_time: None }
}

pub fn a_mock_file_with(folder: &str, name: &str) -> NewFile {
    NewFile { folder: folder.into(), name: name.into(), ..a_mock_file() }
}

/// mocks.ts `aMockGameWith(fileId)`.
pub fn a_mock_game_with(file_id: i64) -> NewGame {
    NewGame {
        file_id,
        is_teams: Some(0),
        stage: Some(12),
        start_time: None,
        platform: Some("dolphin".into()),
        console_nickname: Some("Wii".into()),
        mode: Some(1),
        last_frame: Some(123),
        timer_type: Some(1),
        starting_timer_secs: Some(480),
        ..NewGame::default()
    }
}

/// mocks.ts `aMockPlayerWith(gameId)`.
pub fn a_mock_player_with(game_id: i64) -> NewPlayer {
    NewPlayer {
        game_id,
        port: 1,
        r#type: Some(0),
        character_id: Some(1),
        character_color: Some(1),
        team_id: Some(0),
        is_winner: Some(0),
        start_stocks: Some(4),
        connect_code: Some("FOO#123".into()),
        display_name: Some("Foo".into()),
        tag: Some("FOO".into()),
        ..NewPlayer::default()
    }
}

/// database.test.ts `getRowCount`.
pub fn get_row_count(db: &Connection, table: &str) -> i64 {
    let rows = all_objects(db, &Statement::raw(format!("select count(*) as \"num_rows\" from \"{table}\""))).unwrap();
    rows[0]["num_rows"].as_i64().unwrap()
}

pub fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("golden")
}

pub fn gunzip(name: &str) -> Vec<u8> {
    let packed = std::fs::read(golden_dir().join(name)).unwrap_or_else(|err| panic!("{name}: {err}"));
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(packed.as_slice()).read_to_end(&mut bytes).unwrap();
    bytes
}

pub fn golden_json(name: &str) -> serde_json::Value {
    let bytes = if name.ends_with(".gz") { gunzip(name) } else { std::fs::read(golden_dir().join(name)).unwrap() };
    serde_json::from_slice(&bytes).unwrap()
}

/// An empty folder for a test's files, under the build's own folder.
pub fn scratch(name: &str) -> PathBuf {
    // (With the system's separators: Node's file errors name a path made absolute and normalized, so
    // a CARGO_TARGET_DIR written with `/` on Windows would read differently in them.)
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR").replace('/', std::path::MAIN_SEPARATOR_STR)).join("ppo-database").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An empty folder for the databases a test leaves for tests/golden/check_rust_db.ts: under
/// `PPO_DATABASE_RUST_DBS` when that is set, else where [`scratch`] has its folders.
pub fn rust_dbs(name: &str) -> PathBuf {
    match std::env::var_os("PPO_DATABASE_RUST_DBS") {
        Some(dir) => {
            let dir = PathBuf::from(dir).join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }
        None => scratch(name),
    }
}

/// Whether the bytes are a time as `toISOString` writes one.
pub fn is_iso_time(text: &[u8]) -> bool {
    let shape = b"dddd-dd-ddTdd:dd:dd.dddZ";
    text.len() == shape.len() && text.iter().zip(shape).all(|(b, s)| if *s == b'd' { b.is_ascii_digit() } else { b == s })
}

/// A database file's bytes with every time of `toISOString` blanked (the `kysely_migration` rows
/// have the time each migration ran).
pub fn without_times(mut bytes: Vec<u8>) -> Vec<u8> {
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

pub mod queries;

/// Filters as a test of the TypeScript writes them (`{ type: "duration", minFrames: 100 }`).
pub fn filters(list: serde_json::Value) -> Vec<ppo_database::filters::types::ReplayFilter> {
    serde_json::from_value(list).unwrap()
}

/// `query.selectAll(["file", "game"]).execute()` of the filter tests: the rows as JavaScript objects
/// (`_id` is the game's, the later of the two columns of that name).
pub fn filtered_rows(db: &Connection, list: serde_json::Value) -> Vec<serde_json::Map<String, serde_json::Value>> {
    all_objects(db, &ppo_database::filters::apply::select_all_filtered(&filters(list))).unwrap()
}

/// The `name` of each row.
pub fn names_of(rows: &[serde_json::Map<String, serde_json::Value>]) -> Vec<String> {
    rows.iter().map(|row| row["name"].as_str().unwrap().to_owned()).collect()
}
