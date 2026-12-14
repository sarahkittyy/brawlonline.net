use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::error::DatabaseError;
use crate::filters::apply::apply_filters;
use crate::filters::types::ReplayFilter;
use crate::kysely::{Expr, SelectQueryBuilder};
use crate::schema::{GameRecord, NewGame};
use crate::sqlite::{self, Columns, Param};

use super::file_repository::{in_folder_tree, insert_returning_all};

/// A game with its file: a row of `select "file".*, "game".*, "game"."_id" as "_id"`, as the
/// TypeScript had it. `_id` is the game's (the file's is `file_id`), and the fields are in the
/// order the row object's keys were.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameAndFileRecord {
    pub _id: i64,
    pub folder: String,
    pub name: String,
    pub size_bytes: i64,
    pub birth_time: Option<String>,
    pub file_id: i64,
    pub is_ranked: i64,
    pub is_teams: i64,
    pub stage: Option<i64>,
    pub start_time: Option<String>,
    pub platform: Option<String>,
    pub console_nickname: Option<String>,
    pub mode: Option<i64>,
    pub last_frame: Option<i64>,
    pub timer_type: Option<i64>,
    pub starting_timer_secs: Option<i64>,
    pub session_id: Option<String>,
    pub game_number: i64,
    pub tiebreak_number: i64,
    pub pplus_release: Option<String>,
    pub game_build: Option<String>,
}

impl GameAndFileRecord {
    fn read(columns: &Columns, row: &rusqlite::Row<'_>) -> Result<Self, DatabaseError> {
        let game = GameRecord::read(columns, row)?;
        Ok(Self {
            _id: game._id,
            folder: columns.text(row, "folder")?,
            name: columns.text(row, "name")?,
            size_bytes: columns.integer(row, "size_bytes")?,
            birth_time: columns.text_or_null(row, "birth_time")?,
            file_id: game.file_id,
            is_ranked: game.is_ranked,
            is_teams: game.is_teams,
            stage: game.stage,
            start_time: game.start_time,
            platform: game.platform,
            console_nickname: game.console_nickname,
            mode: game.mode,
            last_frame: game.last_frame,
            timer_type: game.timer_type,
            starting_timer_secs: game.starting_timer_secs,
            session_id: game.session_id,
            game_number: game.game_number,
            tiebreak_number: game.tiebreak_number,
            pplus_release: game.pplus_release,
            game_build: game.game_build,
        })
    }
}

/// A count of [`GameRepository::version_counts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionCount {
    pub game_build: Option<String>,
    pub pplus_release: Option<String>,
    pub count: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrderField {
    #[serde(rename = "startTime")]
    StartTime,
    #[serde(rename = "lastFrame")]
    LastFrame,
}

impl OrderField {
    fn column(self) -> &'static str {
        match self {
            OrderField::StartTime => "game.start_time",
            OrderField::LastFrame => "game.last_frame",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Direction {
    #[serde(rename = "asc")]
    Asc,
    #[serde(rename = "desc")]
    Desc,
}

impl Direction {
    fn sql(self) -> &'static str {
        match self {
            Direction::Asc => "asc",
            Direction::Desc => "desc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderBy {
    pub field: OrderField,
    pub direction: Direction,
}

/// The order value a page starts from: a start time (text) or a last frame (a number).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ContinuationValue {
    String(String),
    Number(f64),
}

impl ContinuationValue {
    fn param(&self) -> Param {
        match self {
            ContinuationValue::String(text) => Param::text(text.as_str()),
            ContinuationValue::Number(number) => Param::number(*number),
        }
    }
}

/// Pagination and ordering options of [`GameRepository::search_games`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchGamesOptions {
    /// A JavaScript number, bound as it is: -1 is no limit, one with a fraction is SQLite's
    /// "datatype mismatch".
    pub limit: f64,
    pub order_by: OrderBy,
    /// `None`: the TypeScript's `null` or `undefined` (paging through the games without the value).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation_value: Option<ContinuationValue>,
    /// `None`: the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_id_inclusive: Option<f64>,
}

pub struct GameRepository;

impl GameRepository {
    pub fn insert_game(db: &Connection, game: &NewGame) -> Result<GameRecord, DatabaseError> {
        // A value left out (`undefined`) is a column left out: it takes its default.
        let mut columns = Vec::new();
        let mut parameters: Vec<Param> = Vec::new();
        let mut defaulted = |name: &'static str, value: Option<i64>, columns: &mut Vec<&'static str>| {
            if let Some(value) = value {
                columns.push(name);
                parameters.push(Param::Integer(value));
            }
        };
        defaulted("_id", game._id, &mut columns);
        defaulted("file_id", Some(game.file_id), &mut columns);
        defaulted("is_ranked", game.is_ranked, &mut columns);
        defaulted("is_teams", game.is_teams, &mut columns);
        defaulted("game_number", game.game_number, &mut columns);
        defaulted("tiebreak_number", game.tiebreak_number, &mut columns);
        let nullable: [(&'static str, Param); 11] = [
            ("stage", game.stage.into()),
            ("start_time", game.start_time.clone().into()),
            ("platform", game.platform.clone().into()),
            ("console_nickname", game.console_nickname.clone().into()),
            ("mode", game.mode.into()),
            ("last_frame", game.last_frame.into()),
            ("timer_type", game.timer_type.into()),
            ("starting_timer_secs", game.starting_timer_secs.into()),
            ("session_id", game.session_id.clone().into()),
            ("pplus_release", game.pplus_release.clone().into()),
            ("game_build", game.game_build.clone().into()),
        ];
        for (name, value) in nullable {
            columns.push(name);
            parameters.push(value);
        }
        let statement = insert_returning_all("game", &columns, parameters, 1);
        sqlite::all(db, &statement, GameRecord::read)?
            .into_iter()
            .next()
            .ok_or_else(|| DatabaseError::error("no result"))
    }

    /// As in the original, this always fails: its `where "_id" = ?` could be the file's `_id` or
    /// the game's, and SQLite answers "ambiguous column name: _id". Nothing calls it.
    pub fn find_game_by_file_id(db: &Connection, file_id: i64) -> Result<Option<GameAndFileRecord>, DatabaseError> {
        let query = SelectQueryBuilder::select_from("file")
            .where_(Expr::cmp("_id", "=", Param::Integer(file_id)))
            .inner_join("game", "game.file_id", "file._id");
        Self::take_first(db, query)
    }

    pub fn find_game_by_folder_and_filename(
        db: &Connection,
        folder: &str,
        filename: &str,
    ) -> Result<Option<GameAndFileRecord>, DatabaseError> {
        let query = SelectQueryBuilder::select_from("file")
            .where_(Expr::cmp("folder", "=", folder))
            .where_(Expr::cmp("name", "=", filename))
            .inner_join("game", "game.file_id", "file._id");
        Self::take_first(db, query)
    }

    /// `query.selectAll(["file", "game"]).select(["game._id as _id"]).executeTakeFirst()`.
    fn take_first(db: &Connection, query: SelectQueryBuilder) -> Result<Option<GameAndFileRecord>, DatabaseError> {
        let statement = query.compile(GAME_AND_FILE, "", Vec::new());
        Ok(sqlite::all(db, &statement, GameAndFileRecord::read)?.into_iter().next())
    }

    /// Count games with filters
    ///
    /// - `folder`: Folder to search in, with its subfolders (if empty/null, searches all folders)
    /// - `filters`: Array of filters to apply (AND logic between filters)
    ///
    /// Returns the number of games matching the criteria
    pub fn count_games(db: &Connection, folder: Option<&str>, filters: &[ReplayFilter]) -> Result<i64, DatabaseError> {
        let statement = filtered(folder, filters).compile("count(\"game\".\"_id\") as \"count\"", "", Vec::new());
        sqlite::all(db, &statement, |columns, row| columns.integer(row, "count"))?
            .into_iter()
            .next()
            .ok_or_else(|| DatabaseError::error("no result"))
    }

    /// The builds the folder's games were played on (game.game_build, null for none: Project+'s), each once, whatever
    /// the filters: the games the Replays page's chips offer.
    pub fn game_builds(db: &Connection, folder: Option<&str>) -> Result<Vec<Option<String>>, DatabaseError> {
        let statement = filtered(folder, &[]).compile("distinct \"game\".\"game_build\"", "", Vec::new());
        sqlite::all(db, &statement, |columns, row| columns.text_or_null(row, "game_build"))
    }

    /// Every game counted by the build and the Project+ release it was played on.
    pub fn version_counts(db: &Connection) -> Result<Vec<VersionCount>, DatabaseError> {
        let statement = SelectQueryBuilder::select_from("game").compile(
            "\"game\".\"game_build\", \"game\".\"pplus_release\", count(\"game\".\"_id\") as \"count\"",
            " group by \"game\".\"game_build\", \"game\".\"pplus_release\"",
            Vec::new(),
        );
        sqlite::all(db, &statement, |columns, row| {
            Ok(VersionCount {
                game_build: columns.text_or_null(row, "game_build")?,
                pplus_release: columns.text_or_null(row, "pplus_release")?,
                count: columns.integer(row, "count")?,
            })
        })
    }

    /// Search for games with filters and pagination
    ///
    /// - `folder`: Folder to search in, with its subfolders (if empty/null, searches all folders)
    /// - `filters`: Array of filters to apply (AND logic between filters)
    /// - `options`: Pagination and ordering options
    ///
    /// Returns game records with file information
    pub fn search_games(
        db: &Connection,
        folder: Option<&str>,
        filters: &[ReplayFilter],
        options: &SearchGamesOptions,
    ) -> Result<Vec<GameAndFileRecord>, DatabaseError> {
        let mut query = filtered(folder, filters);

        // Apply pagination
        if let Some(next_id_inclusive) = options.next_id_inclusive {
            query = query.where_(handle_continuation(
                options.order_by.field.column(),
                options.continuation_value.as_ref(),
                next_id_inclusive,
                options.order_by.direction,
            ));
        }

        // Apply ordering
        let statement = query.compile(
            GAME_AND_FILE,
            &format!("{} limit ?", order_by(options.order_by)),
            vec![Param::number(options.limit)],
        );
        sqlite::all(db, &statement, GameAndFileRecord::read)
    }

    /// Get all file paths for games matching filters with ordering
    ///
    /// - `folder`: Folder to search in, with its subfolders (if empty/null, searches all folders)
    /// - `filters`: Array of filters to apply (AND logic between filters)
    /// - `order_by`: Ordering options
    ///
    /// Returns file paths with folder and name
    pub fn get_all_file_paths(
        db: &Connection,
        folder: Option<&str>,
        filters: &[ReplayFilter],
        order: OrderBy,
    ) -> Result<Vec<FolderAndName>, DatabaseError> {
        let statement = filtered(folder, filters).compile("\"file\".\"folder\", \"file\".\"name\"", &order_by(order), Vec::new());
        sqlite::all(db, &statement, |columns, row| {
            Ok(FolderAndName { folder: columns.text(row, "folder")?, name: columns.text(row, "name")? })
        })
    }
}

/// A file's folder and name ([`GameRepository::get_all_file_paths`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderAndName {
    pub folder: String,
    pub name: String,
}

/// `.selectAll(["file", "game"]).select(["game._id as _id"])`.
const GAME_AND_FILE: &str = "\"file\".*, \"game\".*, \"game\".\"_id\" as \"_id\"";

/// The games with their files, of a folder and its subfolders (none or "": of every folder), that pass the filters.
fn filtered(folder: Option<&str>, filters: &[ReplayFilter]) -> SelectQueryBuilder {
    let mut query = SelectQueryBuilder::file_inner_join_game();

    // Apply folder filter if specified
    if let Some(folder) = folder {
        if !folder.is_empty() {
            query = query.where_(in_folder_tree(folder));
        }
    }

    // Apply all filters (AND logic)
    apply_filters(query, filters)
}

fn order_by(order: OrderBy) -> String {
    let direction = order.direction.sql();
    format!(" order by {} {direction}, \"game\".\"_id\" {direction}", crate::kysely::reference(order.field.column()))
}

fn handle_continuation(
    field: &str,
    continuation_value: Option<&ContinuationValue>,
    next_id_inclusive: f64,
    sort_direction: Direction,
) -> Expr {
    let next_id = || Param::number(next_id_inclusive);
    match sort_direction {
        Direction::Asc => {
            let Some(continuation_value) = continuation_value else {
                // Paginating through null values (nulls come first in ASC)
                return Expr::and(vec![Expr::is_null(field), Expr::cmp("game._id", ">=", next_id())]);
            };

            // Paginating through non-null values (already past nulls in ASC)
            Expr::or(vec![
                Expr::and(vec![Expr::cmp(field, ">", continuation_value.param()), Expr::is_not_null(field)]),
                Expr::and(vec![Expr::cmp(field, "=", continuation_value.param()), Expr::cmp("game._id", ">=", next_id())]),
            ])
        }
        Direction::Desc => {
            let Some(continuation_value) = continuation_value else {
                // Paginating through null values (nulls come last in DESC)
                return Expr::and(vec![Expr::is_null(field), Expr::cmp("game._id", "<=", next_id())]);
            };

            // Paginating through non-null values or transitioning to nulls (nulls come last in DESC)
            Expr::or(vec![
                Expr::and(vec![Expr::cmp(field, "<", continuation_value.param()), Expr::is_not_null(field)]),
                Expr::and(vec![Expr::cmp(field, "=", continuation_value.param()), Expr::cmp("game._id", "<=", next_id())]),
                Expr::is_null(field), // Include all nulls since they come after all non-null values in DESC
            ])
        }
    }
}
