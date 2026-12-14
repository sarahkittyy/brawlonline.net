//! The replay database (`replays.sqlite`): the port of `launcher/src/database`.
//!
//! The Electron launcher reached SQLite through better-sqlite3, kysely and kysely-sqlite-worker.
//! Here it is rusqlite with the same SQLite (3.49.2), and every statement is the text kysely
//! compiled, so a database made or changed by one launcher is the other's too: the same schema
//! text, the same `kysely_migration` rows, the same rows in the same order from each query.
//!
//! - [`create_database`](create_database::create_database) opens the launcher's database and
//!   gives a [`Database`]: a handle on a thread of its own that owns the connection.
//! - [`repositories`] have the queries, as functions of a connection: run them inside
//!   [`Database::call`] or [`Database::transaction`].
//! - [`filters`] are the Replays page's filters and the conditions they add to a query.
//! - [`sqlite`] and [`kysely`] are for a query written elsewhere (the replays module has a few).
//!
//! See PORT_NOTES.md for what was proved and how.

pub mod collation;
pub mod create_database;
pub mod database;
pub mod error;
pub mod filters;
pub mod kysely;
pub mod migrate_to_latest;
pub mod migrations;
pub mod repositories;
pub mod schema;
pub mod sqlite;
pub mod start;
pub mod utils;

pub use create_database::{create_database, create_database_blocking};
pub use database::Database;
pub use error::{DatabaseError, SqliteError};
pub use migrate_to_latest::{migrate_to_latest, MigrateToLatestOptions, MigrationResult};
pub use repositories::{FileRepository, GameRepository, PlayerRepository};
pub use rusqlite::Connection;
