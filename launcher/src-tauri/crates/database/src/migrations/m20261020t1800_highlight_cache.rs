use rusqlite::Connection;

use crate::error::DatabaseError;
use crate::sqlite::{run, Statement};

use super::Migration;

pub const MIGRATION: Migration = Migration { name: "20261020T1800_highlight_cache", up, down: Some(down) };

// Highlights and L+R+Z clips found in a replay (src/replays/highlights), by file and detector version.
pub fn up(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(
        r#"create table "highlight_cache" ("path" text primary key, "size_bytes" integer not null, "mtime_ms" integer not null, "detector_version" integer not null, "mode" text not null, "result" text not null)"#,
    ))?;
    Ok(())
}

pub fn down(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"drop table "highlight_cache""#))?;
    Ok(())
}
