//! The backup of a database of another version when another program holds the old backup open
//! shared for delete. Its `rm(backup, { force: true })` is libuv's (ppo-common's `node_fs::rm`): the
//! old backup is left pending, its name taken, so the `rename` of the database onto it fails and the
//! database is deleted and made again without a backup (decided behaviour, README.md). Rust's own
//! delete would free the name at once, and the backup would be made.
//!
//! A test binary of its own: it captures the process's log.

#[cfg(windows)]
#[test]
fn makes_the_database_again_without_a_backup_while_the_old_backup_is_held_open() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::path::{Path, PathBuf};

    let dir: PathBuf = std::env::temp_dir().join(format!("ppo-database-backup-held-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("replays.sqlite");
    let file_text = file.to_string_lossy().into_owned();
    let migrations = Path::new("migrations");

    let made = ppo_database::create_database_blocking(Some(&file), migrations).unwrap();
    made.destroy_blocking();
    drop(made);
    let old = rusqlite::Connection::open(&file).unwrap();
    old.pragma_update(None, "user_version", 1).unwrap();
    drop(old);
    let backup = dir.join("replays.sqlite.bak");
    std::fs::write(&backup, "an older backup").unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE.
    let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2 | 4).open(&backup).unwrap();

    let captured = ppo_core::log::capture();
    let database = ppo_database::create_database_blocking(Some(&file), migrations).unwrap();
    let lines: Vec<String> = captured.take().into_iter().map(|line| format!("{}: {}", line.level.name(), line.text)).collect();
    database.destroy_blocking();
    drop(database);
    drop(held);

    let failed = lines.iter().find(|l| l.starts_with("warn: Failed to backup database: ")).unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(
        failed.contains(&format!(", rename '{file_text}' -> '{file_text}.bak'. Attempting to delete and recreate without backup.")),
        "{failed}"
    );
    assert!(lines.contains(&"info: Successfully ran migrations".to_string()), "{lines:#?}");
    // The old backup went when it was let go; no new one was made.
    assert!(!backup.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
