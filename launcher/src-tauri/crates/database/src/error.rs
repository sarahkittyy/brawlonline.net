//! What the database's functions fail with, and what the failure reads as in a log line.
//!
//! The TypeScript writes errors into its log lines with `${err}`, and what that gave depended on
//! where the error came from:
//!
//! - better-sqlite3 used in the same thread (create_database.ts reading `user_version`, the tests'
//!   databases): a `SqliteError`, "SqliteError: UNIQUE constraint failed: file.folder, file.name".
//! - the launcher's own database, which kysely-sqlite-worker runs in a worker thread: the worker
//!   posts the error to the main thread, and what arrives is a plain object with only the error's
//!   `code`. `${err}` of it is "[object Object]".
//! - `new Error(...)` of the launcher's or kysely's own: "Error: <message>".
//!
//! [`DatabaseError`]'s `Display` is that text, so `format!("...: {err}")` writes the line the
//! original wrote. [`DatabaseError::code`] and [`DatabaseError::sqlite_message`] have the rest.

use std::fmt;

/// better-sqlite3's `SqliteError`: SQLite's message and the name of its (extended) result code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteError {
    /// "SQLITE_CONSTRAINT_UNIQUE", "SQLITE_NOTADB", ...
    pub code: String,
    /// SQLite's own text: "UNIQUE constraint failed: file.folder, file.name".
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseError {
    /// SQLite failed, on a connection used directly.
    Sqlite(SqliteError),
    /// SQLite failed in the launcher's database (the [`crate::Database`] handle): the original's
    /// worker gave the main thread an object with only `code`, which a log line shows as
    /// "[object Object]".
    Worker(SqliteError),
    /// `new Error(message)`.
    Error(String),
    /// A `TypeError` (better-sqlite3's own argument checks).
    TypeError(String),
}

impl DatabaseError {
    pub fn error(message: impl Into<String>) -> Self {
        DatabaseError::Error(message.into())
    }

    /// The error's `code`, which is all of a SQLite error that reached the original's main thread.
    pub fn code(&self) -> Option<&str> {
        match self {
            DatabaseError::Sqlite(e) | DatabaseError::Worker(e) => Some(&e.code),
            _ => None,
        }
    }

    /// SQLite's message, also where the original had lost it (see the module's text).
    pub fn sqlite_message(&self) -> Option<&str> {
        match self {
            DatabaseError::Sqlite(e) | DatabaseError::Worker(e) => Some(&e.message),
            _ => None,
        }
    }

    /// The error as the main thread had it when it came from the database's worker.
    pub fn through_worker(self) -> Self {
        match self {
            DatabaseError::Sqlite(e) => DatabaseError::Worker(e),
            other => other,
        }
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DatabaseError::Sqlite(e) => write!(f, "SqliteError: {}", e.message),
            DatabaseError::Worker(_) => write!(f, "[object Object]"),
            DatabaseError::Error(message) => write!(f, "Error: {message}"),
            DatabaseError::TypeError(message) => write!(f, "TypeError: {message}"),
        }
    }
}

impl std::error::Error for DatabaseError {}

impl From<rusqlite::Error> for DatabaseError {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(failure, message) => {
                let mut message = message.unwrap_or_else(|| failure.to_string());
                // rusqlite adds the path to a failed open; SQLite's message is without it.
                if failure.code == rusqlite::ErrorCode::CannotOpen && message.starts_with("unable to open database file") {
                    message = "unable to open database file".to_string();
                }
                DatabaseError::Sqlite(SqliteError { code: code_name(failure.extended_code), message })
            }
            rusqlite::Error::SqlInputError { error, msg, .. } => {
                DatabaseError::Sqlite(SqliteError { code: code_name(error.extended_code), message: msg })
            }
            other => DatabaseError::Error(other.to_string()),
        }
    }
}

/// The name better-sqlite3 gives a result code (its `SqliteError.code`).
fn code_name(code: i32) -> String {
    let name = match code {
        1 => "SQLITE_ERROR",
        2 => "SQLITE_INTERNAL",
        3 => "SQLITE_PERM",
        4 => "SQLITE_ABORT",
        5 => "SQLITE_BUSY",
        6 => "SQLITE_LOCKED",
        7 => "SQLITE_NOMEM",
        8 => "SQLITE_READONLY",
        9 => "SQLITE_INTERRUPT",
        10 => "SQLITE_IOERR",
        11 => "SQLITE_CORRUPT",
        12 => "SQLITE_NOTFOUND",
        13 => "SQLITE_FULL",
        14 => "SQLITE_CANTOPEN",
        15 => "SQLITE_PROTOCOL",
        16 => "SQLITE_EMPTY",
        17 => "SQLITE_SCHEMA",
        18 => "SQLITE_TOOBIG",
        19 => "SQLITE_CONSTRAINT",
        20 => "SQLITE_MISMATCH",
        21 => "SQLITE_MISUSE",
        22 => "SQLITE_NOLFS",
        23 => "SQLITE_AUTH",
        24 => "SQLITE_FORMAT",
        25 => "SQLITE_RANGE",
        26 => "SQLITE_NOTADB",
        261 => "SQLITE_BUSY_RECOVERY",
        517 => "SQLITE_BUSY_SNAPSHOT",
        773 => "SQLITE_BUSY_TIMEOUT",
        262 => "SQLITE_LOCKED_SHAREDCACHE",
        264 => "SQLITE_READONLY_RECOVERY",
        520 => "SQLITE_READONLY_CANTLOCK",
        776 => "SQLITE_READONLY_ROLLBACK",
        1032 => "SQLITE_READONLY_DBMOVED",
        1288 => "SQLITE_READONLY_CANTINIT",
        1544 => "SQLITE_READONLY_DIRECTORY",
        266 => "SQLITE_IOERR_READ",
        522 => "SQLITE_IOERR_SHORT_READ",
        778 => "SQLITE_IOERR_WRITE",
        1034 => "SQLITE_IOERR_FSYNC",
        1546 => "SQLITE_IOERR_TRUNCATE",
        1802 => "SQLITE_IOERR_FSTAT",
        2058 => "SQLITE_IOERR_UNLOCK",
        2314 => "SQLITE_IOERR_RDLOCK",
        2570 => "SQLITE_IOERR_DELETE",
        3338 => "SQLITE_IOERR_ACCESS",
        3850 => "SQLITE_IOERR_LOCK",
        4106 => "SQLITE_IOERR_CLOSE",
        4618 => "SQLITE_IOERR_SHMOPEN",
        4874 => "SQLITE_IOERR_SHMSIZE",
        5130 => "SQLITE_IOERR_SHMLOCK",
        5386 => "SQLITE_IOERR_SHMMAP",
        5642 => "SQLITE_IOERR_SEEK",
        5898 => "SQLITE_IOERR_DELETE_NOENT",
        267 => "SQLITE_CORRUPT_VTAB",
        523 => "SQLITE_CORRUPT_SEQUENCE",
        779 => "SQLITE_CORRUPT_INDEX",
        270 => "SQLITE_CANTOPEN_NOTEMPDIR",
        526 => "SQLITE_CANTOPEN_ISDIR",
        782 => "SQLITE_CANTOPEN_FULLPATH",
        1038 => "SQLITE_CANTOPEN_CONVPATH",
        275 => "SQLITE_CONSTRAINT_CHECK",
        531 => "SQLITE_CONSTRAINT_COMMITHOOK",
        787 => "SQLITE_CONSTRAINT_FOREIGNKEY",
        1043 => "SQLITE_CONSTRAINT_FUNCTION",
        1299 => "SQLITE_CONSTRAINT_NOTNULL",
        1555 => "SQLITE_CONSTRAINT_PRIMARYKEY",
        1811 => "SQLITE_CONSTRAINT_TRIGGER",
        2067 => "SQLITE_CONSTRAINT_UNIQUE",
        2323 => "SQLITE_CONSTRAINT_VTAB",
        2579 => "SQLITE_CONSTRAINT_ROWID",
        3091 => "SQLITE_CONSTRAINT_DATATYPE",
        _ => return format!("UNKNOWN_SQLITE_ERROR_{code}"),
    };
    name.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_reads_as_the_original_wrote_it_into_a_log_line() {
        let unique = SqliteError {
            code: "SQLITE_CONSTRAINT_UNIQUE".into(),
            message: "UNIQUE constraint failed: file.folder, file.name".into(),
        };
        let direct = DatabaseError::Sqlite(unique.clone());
        assert_eq!(direct.to_string(), "SqliteError: UNIQUE constraint failed: file.folder, file.name");
        let worker = direct.through_worker();
        assert_eq!(worker.to_string(), "[object Object]");
        assert_eq!(worker.code(), Some("SQLITE_CONSTRAINT_UNIQUE"));
        assert_eq!(worker.sqlite_message(), Some("UNIQUE constraint failed: file.folder, file.name"));
        assert_eq!(DatabaseError::error("no").through_worker().to_string(), "Error: no");
        assert_eq!(code_name(2067), "SQLITE_CONSTRAINT_UNIQUE");
        assert_eq!(code_name(99999), "UNKNOWN_SQLITE_ERROR_99999");
    }
}
