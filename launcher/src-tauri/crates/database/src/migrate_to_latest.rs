//! migrate_to_latest.ts, with the part of kysely's `Migrator` it ran (`migrateToLatest`): the
//! `kysely_migration` and `kysely_migration_lock` tables a database carries, the checks of what
//! was run before, and each new migration with its row, all in one transaction.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use ppo_common::js::sort_by_number;
use rusqlite::Connection;

use crate::collation::locale_compare;
use crate::error::DatabaseError;
use crate::migrations::{self, Migration};
use crate::sqlite::{all, run, Param, Statement};

const DEFAULT_MIGRATION_TABLE: &str = "kysely_migration";
const DEFAULT_MIGRATION_LOCK_TABLE: &str = "kysely_migration_lock";
const MIGRATION_LOCK_ID: &str = "migration_lock";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationDirection {
    Up,
    Down,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationStatus {
    Success,
    Error,
    NotExecuted,
}

/// kysely's `MigrationResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationResult {
    pub migration_name: String,
    pub direction: MigrationDirection,
    pub status: MigrationStatus,
}

#[derive(Debug, Clone, Default)]
pub struct MigrateToLatestOptions {
    /// The migrations to know instead of the launcher's own (the tests' `customProvider`).
    pub custom_provider: Option<Vec<Migration>>,
}

/// Runs the migrations the database has not had yet, oldest first.
///
/// `migration_folder` is where the Electron launcher read its migrations from. They are compiled
/// in here ([`crate::migrations::all`]), so the folder is not read; it stays a parameter for the
/// callers' sake (create_database logs it).
///
/// Fails as the original threw: "Error: Error migrating database: <the cause>".
pub fn migrate_to_latest(
    db: &Connection,
    migration_folder: &Path,
    options: Option<MigrateToLatestOptions>,
) -> Result<Vec<MigrationResult>, DatabaseError> {
    let _ = migration_folder;
    let provider = options.and_then(|options| options.custom_provider).unwrap_or_else(migrations::all);
    migrate_with(db, &provider, false)
}

/// `through_worker`: the database is the launcher's own, whose SQLite errors reached the main
/// thread without their text (error.rs), so the cause reads "[object Object]".
pub(crate) fn migrate_with(
    db: &Connection,
    provider: &[Migration],
    through_worker: bool,
) -> Result<Vec<MigrationResult>, DatabaseError> {
    let MigrationResultSet { error, results } = Migrator { db, provider }.migrate_to_latest();
    match (error, results) {
        (None, Some(results)) => Ok(results),
        (error, _) => {
            let cause = match error {
                Some(error) if through_worker => error.through_worker().to_string(),
                Some(error) => error.to_string(),
                None => "undefined".to_string(),
            };
            Err(DatabaseError::Error(format!("Error migrating database: {cause}")))
        }
    }
}

/// kysely's `MigrationResultSet`.
struct MigrationResultSet {
    error: Option<DatabaseError>,
    results: Option<Vec<MigrationResult>>,
}

struct Migrator<'a> {
    db: &'a Connection,
    provider: &'a [Migration],
}

impl Migrator<'_> {
    fn migrate_to_latest(&self) -> MigrationResultSet {
        let prepared = self
            .ensure_table_exists(
                DEFAULT_MIGRATION_TABLE,
                r#"create table if not exists "kysely_migration" ("name" varchar(255) not null primary key, "timestamp" varchar(255) not null)"#,
            )
            .and_then(|()| {
                self.ensure_table_exists(
                    DEFAULT_MIGRATION_LOCK_TABLE,
                    r#"create table if not exists "kysely_migration_lock" ("id" varchar(255) not null primary key, "is_locked" integer default 0 not null)"#,
                )
            })
            .and_then(|()| self.ensure_lock_row_exists());
        if let Err(error) = prepared {
            return MigrationResultSet { error: Some(error), results: None };
        }
        self.run_migrations()
    }

    fn does_table_exist(&self, table_name: &str) -> Result<bool, DatabaseError> {
        // kysely lists every table and view (its introspector) and looks for the name.
        let statement = Statement::new(
            "select name from sqlite_master where type in ('table', 'view') and name = ?",
            vec![Param::text(table_name)],
        );
        Ok(!all(self.db, &statement, |_, _| Ok(()))?.is_empty())
    }

    fn ensure_table_exists(&self, table_name: &str, create: &str) -> Result<(), DatabaseError> {
        if self.does_table_exist(table_name)? {
            return Ok(());
        }
        if let Err(error) = run(self.db, &Statement::raw(create)) {
            // `if not exists` does not guarantee the `create table` query doesn't throw if the
            // table already exits (kysely's note, for PostgreSQL): the error counts only if it is
            // still not there.
            if !self.does_table_exist(table_name)? {
                return Err(error);
            }
        }
        Ok(())
    }

    fn does_lock_row_exists(&self) -> Result<bool, DatabaseError> {
        let statement = Statement::new(
            r#"select "id" from "kysely_migration_lock" where "id" = ?"#,
            vec![Param::text(MIGRATION_LOCK_ID)],
        );
        Ok(!all(self.db, &statement, |_, _| Ok(()))?.is_empty())
    }

    fn ensure_lock_row_exists(&self) -> Result<(), DatabaseError> {
        if self.does_lock_row_exists()? {
            return Ok(());
        }
        let insert = Statement::new(
            r#"insert into "kysely_migration_lock" ("id", "is_locked") values (?, ?)"#,
            vec![Param::text(MIGRATION_LOCK_ID), Param::Integer(0)],
        );
        if let Err(error) = run(self.db, &insert) {
            if !self.does_lock_row_exists()? {
                return Err(error);
            }
        }
        Ok(())
    }

    /// SQLite takes schema changes in a transaction, so kysely runs all of it in one: a migration
    /// that fails takes the ones before it back with it.
    fn run_migrations(&self) -> MigrationResultSet {
        if let Err(error) = run(self.db, &Statement::raw("begin")) {
            return MigrationResultSet { error: Some(error), results: None };
        }
        // SQLite has one writer: kysely's migration lock is nothing for it.
        let answer = self.get_state().and_then(|state| {
            if state.migrations.is_empty() || state.pending_migrations.is_empty() {
                return Ok(Vec::new());
            }
            self.migrate_up(&state)
        });
        match answer {
            Ok(results) => match run(self.db, &Statement::raw("commit")) {
                Ok(_) => MigrationResultSet { error: None, results: Some(results) },
                Err(error) => {
                    let _ = run(self.db, &Statement::raw("rollback"));
                    MigrationResultSet { error: Some(error), results: None }
                }
            },
            Err((error, results)) => {
                let _ = run(self.db, &Statement::raw("rollback"));
                MigrationResultSet { error: Some(error), results }
            }
        }
    }

    fn get_state(&self) -> Result<State, (DatabaseError, Option<Vec<MigrationResult>>)> {
        let plain = |error: DatabaseError| (error, None);
        let migrations = self.resolve_migrations();
        let executed_migrations = self.get_executed_migrations().map_err(plain)?;
        ensure_no_missing_migrations(&migrations, &executed_migrations).map_err(plain)?;
        ensure_migrations_in_order(&migrations, &executed_migrations).map_err(plain)?;
        let pending_migrations =
            migrations.iter().filter(|migration| !executed_migrations.iter().any(|name| name == migration.name)).copied().collect();
        Ok(State { migrations, pending_migrations })
    }

    /// The provider's migrations by name (`Object.keys(...).sort()`: by UTF-16 code units, which
    /// for these names is by bytes).
    fn resolve_migrations(&self) -> Vec<Migration> {
        let mut migrations = self.provider.to_vec();
        migrations.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
        migrations
    }

    /// The names of the migrations the database has had, in the order they ran: by their time, and
    /// by name where two ran in the same millisecond.
    fn get_executed_migrations(&self) -> Result<Vec<String>, DatabaseError> {
        let statement = Statement::raw(r#"select "name", "timestamp" from "kysely_migration""#);
        // better-sqlite3 reads text through V8, which makes a sequence that is not UTF-8 U+FFFD.
        let text = |row: &rusqlite::Row<'_>, index: usize| -> rusqlite::Result<String> {
            Ok(match row.get_ref(index)? {
                rusqlite::types::ValueRef::Text(bytes) => String::from_utf8_lossy(bytes).into_owned(),
                _ => row.get::<_, String>(index)?,
            })
        };
        let mut executed: Vec<(String, String)> = all(self.db, &statement, |_, row| Ok((text(row, 0)?, text(row, 1)?)))?;
        // kysely's comparator: `a.localeCompare(b)` of the names where the times are the same
        // text, else the difference of the times (NaN when one is not a date, which V8's sort
        // takes as "the same", so the order left then is the one V8's sort leaves).
        sort_by_number(&mut executed, |a, b| {
            if a.1 == b.1 {
                return match locale_compare(&a.0, &b.0) {
                    std::cmp::Ordering::Less => -1.0,
                    std::cmp::Ordering::Equal => 0.0,
                    std::cmp::Ordering::Greater => 1.0,
                };
            }
            match (parse_iso(&a.1), parse_iso(&b.1)) {
                (Some(a), Some(b)) => (a - b) as f64,
                _ => f64::NAN,
            }
        });
        Ok(executed.into_iter().map(|(name, _)| name).collect())
    }

    fn migrate_up(&self, state: &State) -> Result<Vec<MigrationResult>, (DatabaseError, Option<Vec<MigrationResult>>)> {
        let mut results: Vec<MigrationResult> = state
            .pending_migrations
            .iter()
            .map(|migration| MigrationResult {
                migration_name: migration.name.to_string(),
                direction: MigrationDirection::Up,
                status: MigrationStatus::NotExecuted,
            })
            .collect();
        for (index, migration) in state.pending_migrations.iter().enumerate() {
            let ran = (migration.up)(self.db).and_then(|()| {
                run(
                    self.db,
                    &Statement::new(
                        r#"insert into "kysely_migration" ("name", "timestamp") values (?, ?)"#,
                        vec![Param::text(migration.name), Param::Text(to_iso_string(now_ms()))],
                    ),
                )
            });
            match ran {
                Ok(_) => results[index].status = MigrationStatus::Success,
                Err(error) => {
                    results[index].status = MigrationStatus::Error;
                    return Err((error, Some(results)));
                }
            }
        }
        Ok(results)
    }
}

struct State {
    migrations: Vec<Migration>,
    pending_migrations: Vec<Migration>,
}

/// Ensure all executed migrations exist in the `migrations` list.
fn ensure_no_missing_migrations(migrations: &[Migration], executed_migrations: &[String]) -> Result<(), DatabaseError> {
    for executed in executed_migrations {
        if !migrations.iter().any(|it| it.name == executed) {
            return Err(DatabaseError::Error(format!("corrupted migrations: previously executed migration {executed} is missing")));
        }
    }
    Ok(())
}

/// Ensure the executed migrations are the first ones in the migration list.
fn ensure_migrations_in_order(migrations: &[Migration], executed_migrations: &[String]) -> Result<(), DatabaseError> {
    for (i, executed) in executed_migrations.iter().enumerate() {
        if migrations[i].name != executed {
            return Err(DatabaseError::Error(format!(
                "corrupted migrations: expected previously executed migration {executed} to be at index {i} but {} was found in its place. New migrations must always have a name that comes alphabetically after the last executed migration.",
                migrations[i].name
            )));
        }
    }
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// `new Date(ms).toISOString()`: "2026-12-14T03:30:21.895Z".
pub(crate) fn to_iso_string(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    let of_day = ms.rem_euclid(86_400_000);
    // Days since 1970-01-01 to a date (Howard Hinnant's civil_from_days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3_600_000,
        of_day / 60_000 % 60,
        of_day / 1000 % 60,
        of_day % 1000
    )
}

/// `new Date(text).getTime()` for the text `toISOString` writes; `None` (not a number) for any other.
pub(crate) fn parse_iso(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let shape = b"dddd-dd-ddTdd:dd:dd.dddZ";
    if bytes.len() != shape.len() {
        return None;
    }
    for (b, s) in bytes.iter().zip(shape) {
        let fits = if *s == b'd' { b.is_ascii_digit() } else { b == s };
        if !fits {
            return None;
        }
    }
    let number = |range: std::ops::Range<usize>| text[range].parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second, milli) = (number(11..13)?, number(14..16)?, number(17..19)?, number(20..23)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    // Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + milli)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_written_and_read_as_javascript_does() {
        assert_eq!(to_iso_string(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(to_iso_string(1_797_219_021_895), "2026-12-14T03:30:21.895Z");
        assert_eq!(to_iso_string(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(to_iso_string(-1), "1969-12-31T23:59:59.999Z");
        assert_eq!(parse_iso("2026-12-14T03:30:21.895Z"), Some(1_797_219_021_895));
        assert_eq!(parse_iso("2000-02-29T00:00:00.000Z"), Some(951_782_400_000));
        assert_eq!(parse_iso("1969-12-31T23:59:59.999Z"), Some(-1));
        assert_eq!(parse_iso("yesterday"), None);
        assert_eq!(parse_iso("2026-13-14T03:30:21.895Z"), None);
    }
}
