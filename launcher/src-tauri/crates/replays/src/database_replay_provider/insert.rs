//! kysely's `db.insertInto(table).values(rows).returningAll()` for the rows the provider makes
//! (kysely 0.28 parser/insert-values-parser.js and its SQLite compiler).
//!
//! ppo-database's `insert_file`, `insert_game` and `insert_player` write a fixed list of columns,
//! which is what the objects of its own tests give. The provider's objects have their keys in
//! another order (`name` before `folder`) and leave values `undefined` (a `.brep` has no console
//! nickname or timer type; a game outside teams has no team ids), and kysely writes the columns as
//! the object has them: a key in the order it first has a value in some row, a key that is
//! `undefined` in every row not at all, and `null` (in the statement's text, not as a parameter)
//! for a row without a value in a column another row has.

use ppo_database::schema::{FileRecord, GameRecord, PlayerRecord};
use ppo_database::sqlite::{self, Param, Statement};
use ppo_database::{Connection, DatabaseError};

/// A row to insert: its keys in the object's order, `None` for a key whose value is `undefined`.
pub type Row = Vec<(&'static str, Option<Param>)>;

/// The statement of `insertInto(table).values(rows).returningAll()`.
pub fn insert_returning_all(table: &str, rows: &[Row]) -> Statement {
    // parseColumnNamesAndIndexes
    let mut columns: Vec<&'static str> = Vec::new();
    for row in rows {
        for (column, value) in row {
            if value.is_some() && !columns.contains(column) {
                columns.push(column);
            }
        }
    }
    // parseRowValues
    let mut parameters: Vec<Param> = Vec::new();
    let mut lists: Vec<String> = Vec::new();
    for row in rows {
        let mut values: Vec<Option<&Param>> = vec![None; columns.len()];
        for (column, value) in row {
            if let Some(index) = columns.iter().position(|known| known == column) {
                // (A key written twice keeps its last value, as in an object.)
                values[index] = value.as_ref();
            }
        }
        let marks: Vec<&str> = values
            .iter()
            .map(|value| match value {
                Some(value) => {
                    parameters.push((*value).clone());
                    "?"
                }
                // sqlite doesn't support the `default` keyword in inserts.
                None => "null",
            })
            .collect();
        lists.push(format!("({})", marks.join(", ")));
    }
    let names: Vec<String> = columns.iter().map(|column| format!("\"{column}\"")).collect();
    Statement::new(format!("insert into \"{table}\" ({}) values {} returning *", names.join(", "), lists.join(", ")), parameters)
}

/// `FileRepository.insertFile(db, file)`.
pub fn insert_file(db: &Connection, file: Row) -> Result<FileRecord, DatabaseError> {
    sqlite::all(db, &insert_returning_all("file", &[file]), |columns, row| {
        Ok(FileRecord {
            _id: columns.integer(row, "_id")?,
            folder: columns.text(row, "folder")?,
            name: columns.text(row, "name")?,
            size_bytes: columns.integer(row, "size_bytes")?,
            birth_time: columns.text_or_null(row, "birth_time")?,
        })
    })?
    .into_iter()
    .next()
    .ok_or_else(|| DatabaseError::error("no result"))
}

/// `GameRepository.insertGame(db, game)`.
pub fn insert_game(db: &Connection, game: Row) -> Result<GameRecord, DatabaseError> {
    sqlite::all(db, &insert_returning_all("game", &[game]), |columns, row| {
        Ok(GameRecord {
            _id: columns.integer(row, "_id")?,
            file_id: columns.integer(row, "file_id")?,
            is_ranked: columns.integer(row, "is_ranked")?,
            is_teams: columns.integer(row, "is_teams")?,
            stage: columns.integer_or_null(row, "stage")?,
            start_time: columns.text_or_null(row, "start_time")?,
            platform: columns.text_or_null(row, "platform")?,
            console_nickname: columns.text_or_null(row, "console_nickname")?,
            mode: columns.integer_or_null(row, "mode")?,
            last_frame: columns.integer_or_null(row, "last_frame")?,
            timer_type: columns.integer_or_null(row, "timer_type")?,
            starting_timer_secs: columns.integer_or_null(row, "starting_timer_secs")?,
            session_id: columns.text_or_null(row, "session_id")?,
            game_number: columns.integer(row, "game_number")?,
            tiebreak_number: columns.integer(row, "tiebreak_number")?,
            pplus_release: columns.text_or_null(row, "pplus_release")?,
            game_build: columns.text_or_null(row, "game_build")?,
        })
    })?
    .into_iter()
    .next()
    .ok_or_else(|| DatabaseError::error("no result"))
}

/// `PlayerRepository.insertPlayer(db, ...players)`. (Of no players it is SQLite's syntax error,
/// as kysely compiles it.)
pub fn insert_player(db: &Connection, players: &[Row]) -> Result<Vec<PlayerRecord>, DatabaseError> {
    sqlite::all(db, &insert_returning_all("player", players), |columns, row| {
        Ok(PlayerRecord {
            _id: columns.integer(row, "_id")?,
            game_id: columns.integer(row, "game_id")?,
            port: columns.integer(row, "port")?,
            r#type: columns.integer_or_null(row, "type")?,
            character_id: columns.integer_or_null(row, "character_id")?,
            character_color: columns.integer_or_null(row, "character_color")?,
            team_id: columns.integer_or_null(row, "team_id")?,
            is_winner: columns.integer_or_null(row, "is_winner")?,
            start_stocks: columns.integer_or_null(row, "start_stocks")?,
            connect_code: columns.text_or_null(row, "connect_code")?,
            display_name: columns.text_or_null(row, "display_name")?,
            tag: columns.text_or_null(row, "tag")?,
            user_id: columns.text_or_null(row, "user_id")?,
        })
    })
}
