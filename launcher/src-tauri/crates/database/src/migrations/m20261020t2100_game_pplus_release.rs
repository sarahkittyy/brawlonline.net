use rusqlite::Connection;

use crate::error::DatabaseError;
use crate::sqlite::{run, Statement};

use super::Migration;

pub const MIGRATION: Migration = Migration { name: "20261020T2100_game_pplus_release", up, down: Some(down) };

// The Project+ release a replay was recorded on (ppo_common::pplus_releases).
pub fn up(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"alter table "game" add column "pplus_release" text"#))?;
    Ok(())
}

pub fn down(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"alter table "game" drop column "pplus_release""#))?;
    Ok(())
}
