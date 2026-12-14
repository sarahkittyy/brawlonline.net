use rusqlite::Connection;

use crate::error::DatabaseError;
use crate::sqlite::{run, Statement};

use super::Migration;

pub const MIGRATION: Migration = Migration { name: "20261207T0400_game_build", up, down: Some(down) };

// The build of the game a replay was recorded on (replay_format.ts `gameBuild`, "<folder>:<hash>"): which game's
// stage names it shows and which game chip it is listed under (common/game_stages.ts).
pub fn up(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"alter table "game" add column "game_build" text"#))?;
    Ok(())
}

pub fn down(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"alter table "game" drop column "game_build""#))?;
    Ok(())
}
