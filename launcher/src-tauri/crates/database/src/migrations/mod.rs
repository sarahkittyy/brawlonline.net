//! The schema's migrations, compiled in.
//!
//! A migration's name (such as "20261020T2100_game_pplus_release") is what the `kysely_migration`
//! table holds, and must not change: a database already has the names of the migrations it has
//! had. A module's name is the migration's with an `m` before it (a Rust name cannot start with
//! a digit).
//!
//! Each statement is the text kysely's schema builder compiled, so `sqlite_master` holds the same
//! SQL whichever launcher made the database (tests/golden_schema.rs).
//!
//! **Do NOT modify migrations that have already been released!**

use rusqlite::Connection;

use crate::error::DatabaseError;

pub mod m20231030t2041_initial;
pub mod m20261020t1800_highlight_cache;
pub mod m20261020t2100_game_pplus_release;
pub mod m20261207t0400_game_build;

/// kysely's `Migration`, with the name its provider gave it.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub name: &'static str,
    pub up: fn(&Connection) -> Result<(), DatabaseError>,
    pub down: Option<fn(&Connection) -> Result<(), DatabaseError>>,
}

/// Every migration: what kysely's FileMigrationProvider found in the migrations folder.
pub fn all() -> Vec<Migration> {
    vec![
        m20231030t2041_initial::MIGRATION,
        m20261020t1800_highlight_cache::MIGRATION,
        m20261020t2100_game_pplus_release::MIGRATION,
        m20261207t0400_game_build::MIGRATION,
    ]
}
