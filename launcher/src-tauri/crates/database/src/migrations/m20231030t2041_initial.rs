use rusqlite::Connection;

use crate::error::DatabaseError;
use crate::sqlite::{run, Statement};

use super::Migration;

pub const MIGRATION: Migration = Migration { name: "20231030T2041_initial", up, down: Some(down) };

pub fn up(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(
        r#"create table "file" ("_id" integer primary key, "folder" text not null, "name" text not null, "size_bytes" integer default 0 not null, "birth_time" text, constraint "unique_folder_name_constraint" unique ("folder", "name"))"#,
    ))?;

    run(db, &Statement::raw(
        r#"create table "game" ("_id" integer primary key, "file_id" integer not null unique references "file" ("_id") on delete cascade, "is_ranked" integer default 0 not null, "is_teams" integer default 0 not null, "stage" integer, "start_time" text, "platform" text, "console_nickname" text, "mode" integer, "last_frame" integer, "timer_type" integer, "starting_timer_secs" integer, "session_id" text, "game_number" integer default 1 not null, "tiebreak_number" integer default 0 not null)"#,
    ))?;

    run(db, &Statement::raw(
        r#"create table "player" ("_id" integer primary key, "game_id" integer not null references "game" ("_id") on delete cascade, "port" integer not null, "type" integer, "character_id" integer, "character_color" integer, "team_id" integer, "is_winner" integer, "start_stocks" integer, "connect_code" text, "display_name" text, "tag" text, "user_id" text, constraint "unique_game_id_port_constraint" unique ("game_id", "port"))"#,
    ))?;

    // Create additional indexes
    run(db, &Statement::raw(r#"create index "game_session_id_game_number_index" on "game" ("session_id", "game_number")"#))?;
    run(db, &Statement::raw(r#"create index "game_start_time_index" on "game" ("start_time")"#))?;
    run(db, &Statement::raw(r#"create index "player_user_id_index" on "player" ("user_id")"#))?;
    Ok(())
}

pub fn down(db: &Connection) -> Result<(), DatabaseError> {
    run(db, &Statement::raw(r#"drop table "player""#))?;
    run(db, &Statement::raw(r#"drop table "game""#))?;
    run(db, &Statement::raw(r#"drop table "file""#))?;
    Ok(())
}
