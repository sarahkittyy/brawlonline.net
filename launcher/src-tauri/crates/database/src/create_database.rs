use std::fmt;
use std::io;
use std::path::Path;

use ppo_core::Scope;
use tokio::sync::oneshot;

use crate::database::{open_connection, Database};
use crate::error::DatabaseError;
use crate::migrate_to_latest::{migrate_with, MigrationStatus};
use crate::migrations;
use crate::sqlite::{all, Statement};

/// `import log from "electron-log"`: the unscoped log.
const LOG: Scope = Scope::new("");

/// The latest database schema version.
/// Only increment this when we want users to re-create the database from scratch.
// 1 (2026-10-20): games know their Project+ release (game.pplus_release), read from every file again.
// 2 (2026-12-07): games know their build (game.game_build: a mod's replays are its game's), read from every file again.
const DATABASE_USER_VERSION: i64 = 2;

/// Apply SQLite PRAGMA settings for optimal performance.
/// These settings significantly improve bulk insert and query performance.
fn apply_pragma_settings(db: &Database) {
    LOG.info("Applying SQLite PRAGMA settings for performance optimization");

    let pragma = |sql: &'static str| db.call_blocking(move |db| all(db, &Statement::raw(sql), |_, _| Ok(())).map(|_| ()));
    let apply = || -> Result<(), DatabaseError> {
        // Enable WAL mode for better concurrency and write performance
        // WAL allows concurrent reads during writes and is faster than rollback journal
        pragma("PRAGMA journal_mode = WAL")?;
        LOG.info("Enabled WAL journal mode");

        // NORMAL synchronous mode - balance between safety and performance
        // Full is safest but slowest, OFF is fastest but unsafe, NORMAL is the sweet spot
        pragma("PRAGMA synchronous = NORMAL")?;
        LOG.info("Set synchronous mode to NORMAL");

        // Increase cache size to 32MB (default is ~2MB)
        // Negative value means size in KB, positive means number of pages
        // -32000 = 32MB of cache
        pragma("PRAGMA cache_size = -32000")?;
        LOG.info("Set cache size to 32MB");

        // Store temp tables and indices in memory for faster operations
        pragma("PRAGMA temp_store = MEMORY")?;
        LOG.info("Set temp store to memory");

        // Use 8KB page size (SQLite 3.12.0+ default is 4KB)
        // Larger page size can improve performance for larger databases
        // Note: This only takes effect on new databases or after VACUUM
        pragma("PRAGMA page_size = 8192")?;
        LOG.info("Set page size to 8KB");

        LOG.info("Successfully applied all PRAGMA settings");
        Ok(())
    };
    if let Err(err) = apply() {
        // Don't fail database creation if PRAGMA settings fail
        // Log the error and continue - database will still work, just not optimally
        LOG.warn(format!("Failed to apply some PRAGMA settings: {err}"));
    }
}

/// Opens the replay database at `database_path` (none, or an empty path: a database in memory),
/// making it anew when it is of another `user_version` or cannot be read, and brings its schema
/// up to date.
///
/// `migrations_folder` is only written to the log ("Running migrations in ..."): the Electron
/// launcher ran its migrations from that folder, this one has them compiled in.
///
/// The work is done on a thread of its own, so this can be awaited from an async task.
pub async fn create_database(database_path: Option<&Path>, migrations_folder: &Path) -> Result<Database, DatabaseError> {
    let database_path = database_path.map(Path::to_path_buf);
    let migrations_folder = migrations_folder.to_path_buf();
    let (answer, receiver) = oneshot::channel();
    std::thread::Builder::new()
        .name("replay-database-open".to_string())
        .spawn(move || {
            let _ = answer.send(create_database_blocking(database_path.as_deref(), &migrations_folder));
        })
        .map_err(|err| DatabaseError::Error(err.to_string()))?;
    receiver.await.unwrap_or_else(|_| Err(DatabaseError::error("the database could not be opened")))
}

/// [`create_database`] for a caller that is not async: waits on this thread.
pub fn create_database_blocking(database_path: Option<&Path>, migrations_folder: &Path) -> Result<Database, DatabaseError> {
    match init_database_and_run_migrations(database_path, migrations_folder, false) {
        Ok(database) => return Ok(database),
        Err(err) => LOG.warn(format!("Error creating database: {err}. Force retrying...")),
    }

    init_database_and_run_migrations(database_path, migrations_folder, true)
}

fn init_database_and_run_migrations(
    database_path: Option<&Path>,
    migrations_folder: &Path,
    force: bool,
) -> Result<Database, DatabaseError> {
    // `if (databasePath)`: an empty path is none.
    let database_path = database_path.map(|path| path.to_string_lossy().into_owned()).filter(|path| !path.is_empty());
    let source = if let Some(database_path) = database_path {
        LOG.info(format!("Using database at: {database_path}"));
        let user_version = get_database_user_version(&database_path);

        // If we couldn't read the version (corrupted database) or version mismatch, recreate
        match user_version {
            None => {
                LOG.warn("Database is corrupted or unreadable. Recreating database.");
                backup_and_recreate_database(&database_path)?;
            }
            Some(user_version) => {
                LOG.info(format!(
                    "Current database user version is {user_version}. Latest version is {DATABASE_USER_VERSION}."
                ));
                if user_version != DATABASE_USER_VERSION || force {
                    backup_and_recreate_database(&database_path)?;
                }
            }
        }
        database_path
    } else {
        LOG.info("Database path not provided. Using in-memory SQLite database");
        ":memory:".to_string()
    };

    let database = Database::open(&source);

    let ready = (|| {
        // Apply performance optimizations via PRAGMA settings
        apply_pragma_settings(&database);

        LOG.info(format!("Running migrations in {}", migrations_folder.to_string_lossy()));

        let results = database.call_blocking(|db| migrate_with(db, &migrations::all(), true))?;
        for result in &results {
            if result.status == MigrationStatus::Success {
                LOG.info(format!("Migration \"{}\" was executed successfully", result.migration_name));
            } else if result.status == MigrationStatus::Error {
                LOG.error(format!("Failed to execute migration: \"{}\"", result.migration_name));
            }
        }

        LOG.info("Successfully ran migrations");
        Ok(())
    })();

    match ready {
        Ok(()) => Ok(database),
        Err(err) => {
            // The original never stopped the database it had opened when the migrations failed:
            // its worker kept the file open for as long as the launcher ran. On Windows that is
            // why the retry then cannot move or delete the file. Kept the same.
            std::mem::forget(database);
            Err(err)
        }
    }
}

fn get_database_user_version(database_path: &str) -> Option<i64> {
    let read = || -> Result<i64, DatabaseError> {
        let sqlite_db = open_connection(database_path)?;
        match sqlite_db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0)) {
            Ok(user_version) => {
                drop(sqlite_db); // sqliteDb.close()
                Ok(user_version)
            }
            Err(err) => {
                // The original's `close()` came after the read that threw, so the file stayed
                // open (until the garbage collector got to it). On Windows that is why a file that
                // is not a database can then be neither moved nor deleted. Kept the same.
                std::mem::forget(sqlite_db);
                Err(err.into())
            }
        }
    };
    match read() {
        Ok(user_version) => Some(user_version),
        Err(err) => {
            LOG.warn(format!("Failed to read database version from {database_path}. Database may be corrupted: {err}"));
            None
        }
    }
}

fn backup_and_recreate_database(database_path: &str) -> Result<(), DatabaseError> {
    // We want to hard-reset/re-index the database
    let backup_database_path = format!("{database_path}.bak");
    LOG.info(format!("Backing up database to: {backup_database_path}"));

    let backup = || -> Result<(), NodeFsError> {
        // Delete the existing backup if necessary
        rm_force(&backup_database_path)?;

        // Rename the current database
        std::fs::rename(database_path, &backup_database_path)
            .map_err(|err| NodeFsError::of(&err, "rename", database_path, Some(&backup_database_path)))
    };
    if let Err(err) = backup() {
        LOG.warn(format!("Failed to backup database: {err}. Attempting to delete and recreate without backup."));
        // If we can't backup, just delete the corrupted database
        if let Err(delete_err) = rm_force(database_path) {
            LOG.error(format!("Failed to delete corrupted database: {delete_err}"));
            return Err(DatabaseError::Error(format!("Unable to recreate database. Please manually delete: {database_path}")));
        }
    }

    // Create a new db with the latest user_version
    let create = || -> Result<(), DatabaseError> {
        let new_sqlite_db = open_connection(database_path)?;
        match new_sqlite_db.pragma_update(None, "user_version", DATABASE_USER_VERSION) {
            Ok(()) => {
                drop(new_sqlite_db); // newSqliteDb.close()
                Ok(())
            }
            Err(err) => {
                std::mem::forget(new_sqlite_db); // as in get_database_user_version
                Err(err.into())
            }
        }
    };
    if let Err(err) = create() {
        LOG.error(format!("Failed to create new database: {err}"));
        return Err(DatabaseError::Error(format!("Unable to create new database at: {database_path}")));
    }
    Ok(())
}

/// `rm(path, { force: true })` of a file: one that is not there is no error.
fn rm_force(path: &str) -> Result<(), NodeFsError> {
    if Path::new(path).is_dir() {
        return Err(NodeFsError(format!(
            "SystemError [ERR_FS_EISDIR]: Path is a directory: rm returned EISDIR (is a directory) {path}"
        )));
    }
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(NodeFsError::of(&err, "unlink", path, None)),
    }
}

/// A failed file operation as Node's error reads in a log line:
/// "Error: EBUSY: resource busy or locked, rename 'a' -> 'b'".
// TODO(port): use ppo_common's Node-style file errors, if src/utils' port gets one.
#[derive(Debug)]
struct NodeFsError(String);

impl NodeFsError {
    fn of(err: &io::Error, syscall: &str, path: &str, dest: Option<&str>) -> Self {
        let (code, description) = node_code(err);
        let target = match dest {
            Some(dest) => format!("'{path}' -> '{dest}'"),
            None => format!("'{path}'"),
        };
        NodeFsError(format!("Error: {code}: {description}, {syscall} {target}"))
    }
}

impl fmt::Display for NodeFsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// libuv's name and text for a system error.
fn node_code(err: &io::Error) -> (&'static str, &'static str) {
    const EPERM: (&str, &str) = ("EPERM", "operation not permitted");
    const ENOENT: (&str, &str) = ("ENOENT", "no such file or directory");
    const EACCES: (&str, &str) = ("EACCES", "permission denied");
    const EBUSY: (&str, &str) = ("EBUSY", "resource busy or locked");
    const EEXIST: (&str, &str) = ("EEXIST", "file already exists");
    const EXDEV: (&str, &str) = ("EXDEV", "cross-device link not permitted");
    const ENOTDIR: (&str, &str) = ("ENOTDIR", "not a directory");
    const EISDIR: (&str, &str) = ("EISDIR", "illegal operation on a directory");
    const ENOSPC: (&str, &str) = ("ENOSPC", "no space left on device");
    const EROFS: (&str, &str) = ("EROFS", "read-only file system");
    const ENOTEMPTY: (&str, &str) = ("ENOTEMPTY", "directory not empty");
    const UNKNOWN: (&str, &str) = ("UNKNOWN", "unknown error");
    let raw = err.raw_os_error().unwrap_or(-1);
    if cfg!(windows) {
        // libuv's uv_translate_sys_error.
        match raw {
            2 | 3 | 123 | 161 => ENOENT,
            5 => EPERM,
            32 | 33 => EBUSY,
            17 => EXDEV,
            19 => EROFS,
            39 | 112 => ENOSPC,
            80 | 183 => EEXIST,
            145 => ENOTEMPTY,
            267 => ENOTDIR,
            _ => UNKNOWN,
        }
    } else {
        match raw {
            1 => EPERM,
            2 => ENOENT,
            13 => EACCES,
            16 => EBUSY,
            17 => EEXIST,
            18 => EXDEV,
            20 => ENOTDIR,
            21 => EISDIR,
            28 => ENOSPC,
            30 => EROFS,
            39 | 66 => ENOTEMPTY,
            _ => UNKNOWN,
        }
    }
}
