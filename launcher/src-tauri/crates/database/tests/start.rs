//! start.rs: an app that waits for `create_database` goes on once the call has done its first
//! steps (their lines, nothing more), and the rest waits while the app holds the gates: the
//! connection (no connection, no statement) and the backup's file calls.
//!
//! One test: the gates are the process's.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ppo_database::start::{self, DRIVER, MAIN_LOOP};

fn lines(captured: &ppo_core::log::Captured) -> Vec<String> {
    captured.take().into_iter().map(|line| format!("{}: {}", line.level.name(), line.text)).collect()
}

/// On Windows a file SQLite has open cannot be renamed: whether a connection has it open.
#[cfg(windows)]
fn is_open(file: &Path) -> bool {
    let moved = file.with_extension("moved");
    match std::fs::rename(file, &moved) {
        Ok(()) => {
            std::fs::rename(&moved, file).unwrap();
            false
        }
        Err(_) => true,
    }
}

#[test]
fn the_opening_waits_until_the_app_releases_it() {
    let dir: PathBuf = std::env::temp_dir().join(format!("ppo-database-start-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("replays.sqlite");
    let file_text = file.to_string_lossy().into_owned();
    let migrations = Path::new("migrations");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).build().unwrap();

    // A file of the latest version, as the launcher that runs leaves it.
    let made = ppo_database::create_database_blocking(Some(&file), migrations).unwrap();
    made.destroy_blocking();
    drop(made);

    let captured = ppo_core::log::capture();
    DRIVER.hold();
    MAIN_LOOP.hold();
    let started = start::expect_create();
    let opening = {
        let file = file.clone();
        runtime.spawn(async move { ppo_database::create_database(Some(&file), Path::new("migrations")).await })
    };
    assert!(started.wait(Duration::from_secs(60)), "the first steps were not taken");
    let first_steps = vec![
        format!("info: Using database at: {file_text}"),
        "info: Current database user version is 2. Latest version is 2.".to_string(),
        "info: Applying SQLite PRAGMA settings for performance optimization".to_string(),
    ];
    assert_eq!(lines(&captured), first_steps);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(lines(&captured), Vec::<String>::new(), "nothing after the first await while the driver is held");
    assert!(!opening.is_finished());
    #[cfg(windows)]
    assert!(!is_open(&file), "the driver opened the file while held");

    DRIVER.release();
    let database = runtime.block_on(opening).unwrap().unwrap();
    let rest = lines(&captured);
    assert_eq!(rest.first().map(String::as_str), Some("info: Enabled WAL journal mode"));
    assert_eq!(rest.last().map(String::as_str), Some("info: Successfully ran migrations"));
    database.destroy_blocking();
    drop(database);

    // A file of another version: the backup's file calls are the first await, and wait for the
    // main loop; then the driver.
    let old = rusqlite::Connection::open(&file).unwrap();
    old.pragma_update(None, "user_version", 1).unwrap();
    drop(old);
    // (The first make of the file backed up the empty file it began with.)
    std::fs::remove_file(dir.join("replays.sqlite.bak")).unwrap();
    DRIVER.hold();
    let started = start::expect_create();
    let opening = {
        let file = file.clone();
        runtime.spawn(async move { ppo_database::create_database(Some(&file), Path::new("migrations")).await })
    };
    assert!(started.wait(Duration::from_secs(60)), "the first steps were not taken");
    assert_eq!(
        lines(&captured),
        vec![
            format!("info: Using database at: {file_text}"),
            "info: Current database user version is 1. Latest version is 2.".to_string(),
            format!("info: Backing up database to: {file_text}.bak"),
        ]
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(lines(&captured), Vec::<String>::new());
    assert!(!dir.join("replays.sqlite.bak").exists(), "the backup was made while the main loop was held");
    MAIN_LOOP.release();
    // Until the line, not until the backup is there: the new file is made between the two, which on
    // a busy disk takes longer than any short wait.
    let mut after_backup = Vec::new();
    let mut waited = 0;
    while after_backup.is_empty() && waited < 600 {
        std::thread::sleep(Duration::from_millis(100));
        after_backup.extend(lines(&captured));
        waited += 1;
    }
    std::thread::sleep(Duration::from_millis(300));
    after_backup.extend(lines(&captured));
    assert_eq!(after_backup, vec!["info: Applying SQLite PRAGMA settings for performance optimization".to_string()]);
    assert!(dir.join("replays.sqlite.bak").exists(), "the backup was not made");
    assert!(!opening.is_finished());
    DRIVER.release();
    let database = runtime.block_on(opening).unwrap().unwrap();
    assert_eq!(lines(&captured).last().map(String::as_str), Some("info: Successfully ran migrations"));
    database.destroy_blocking();
    drop(database);

    // Not expected: create_database lets nothing wait, and a wait for a call that never comes ends.
    assert!(!start::expect_create().wait(Duration::from_millis(100)));
    runtime.shutdown_timeout(Duration::from_secs(5));
    let _ = std::fs::remove_dir_all(&dir);
}
