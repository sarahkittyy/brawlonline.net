//! Slippi Replay Database Schema
//!
//! Structure:
//! - file (1) ← game (1) ← player (many)
//! - One file contains one game (enforced by unique constraint on game.file_id)
//! - One game has 2-4 players
//!
//! Boolean Fields:
//! - SQLite stores booleans as integers: 0 = false, 1 = true
//! - Fields: is_ranked, is_teams, is_winner
//!
//! Session Handling:
//! - session_id groups games into sessions (no FK for flexibility)
//! - NULL session_id = standalone game
//! - Non-NULL session_id = part of a session/set
//!
//! The port: a `...Record` is kysely's `Selectable` of a table (a row as it is read), a `New...`
//! its `Insertable` (a row to add). Fields are the columns, by their names and in their order, so
//! a record written as JSON is the row object the TypeScript had. In a `New...`, `None` is the
//! TypeScript's `undefined`: the column is left to its default (NULL where it has none). The
//! `Updateable` types (FileUpdate, GameUpdate, PlayerUpdate) were used by nothing and are not here.
//!
//! Numbers: a column the TypeScript typed `number` is an `i64` here where the launcher only ever
//! writes whole numbers (ids, frames, sizes), and an `f64` where it does not
//! (`highlight_cache.mtime_ms`, a file time with a fraction).

use serde::{Deserialize, Serialize};

use crate::error::DatabaseError;
use crate::sqlite::Columns;

/// File table schema
///
/// Represents a .slp replay file on disk.
/// One file contains exactly one game.
///
/// Indexes:
/// - (folder, name) - Created automatically by unique_folder_name_constraint
///
/// Unique Constraints:
/// - unique_folder_name_constraint: (folder, name) - Prevents duplicate files
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    pub _id: i64,
    pub folder: String, // Indexed as part of composite
    pub name: String,   // Indexed as part of composite
    pub size_bytes: i64,
    pub birth_time: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub _id: Option<i64>,
    pub folder: String,
    pub name: String,
    /// Left out: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i64>,
    #[serde(default)]
    pub birth_time: Option<String>,
}

/// Game table schema
///
/// Represents a single game/match from a replay file.
/// One game belongs to exactly one file (1:1 relationship enforced by unique constraint).
///
/// Indexes:
/// - (file_id) - Created automatically by UNIQUE constraint (for file/folder joins)
/// - game_session_id_game_number_index: (session_id, game_number) - For session grouping and ordering games within sessions
/// - game_start_time_index: (start_time) - For date range queries and temporal filtering
///
/// Unique Constraints:
/// - file_id - Enforces 1:1 relationship with file table
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameRecord {
    pub _id: i64,
    pub file_id: i64,                     // Foreign key to file._id, indexed, UNIQUE (1:1 relationship)
    pub is_ranked: i64,                   // Boolean: 0=unranked, 1=ranked
    pub is_teams: i64,                    // Boolean: 0=singles, 1=teams
    pub stage: Option<i64>,
    pub start_time: Option<String>,       // Indexed for date range queries, ISO 8601 format
    pub platform: Option<String>,         // e.g., "dolphin", "console", "nintendont"
    pub console_nickname: Option<String>,
    pub mode: Option<i64>,                // Game mode: 2=VS, 8=ONLINE, 15=TARGET_TEST, 32=HOME_RUN_CONTEST
    pub last_frame: Option<i64>,          // Duration in frames (60fps)
    pub timer_type: Option<i64>,
    pub starting_timer_secs: Option<i64>,
    pub session_id: Option<String>,       // Part of composite index; NULL means single-game session
    pub game_number: i64,                 // Part of composite index; game sequence in session
    pub tiebreak_number: i64,             // Tiebreaker game number
    pub pplus_release: Option<String>,    // Project+ release it was recorded on (ours)
    pub game_build: Option<String>,       // Build it was played on, "<folder>:<hash>" (ours)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewGame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub _id: Option<i64>,
    pub file_id: i64,
    /// Left out: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_ranked: Option<i64>,
    /// Left out: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_teams: Option<i64>,
    #[serde(default)]
    pub stage: Option<i64>,
    #[serde(default)]
    pub start_time: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub console_nickname: Option<String>,
    #[serde(default)]
    pub mode: Option<i64>,
    #[serde(default)]
    pub last_frame: Option<i64>,
    #[serde(default)]
    pub timer_type: Option<i64>,
    #[serde(default)]
    pub starting_timer_secs: Option<i64>,
    #[serde(default)]
    pub session_id: Option<String>,
    /// Left out: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_number: Option<i64>,
    /// Left out: 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tiebreak_number: Option<i64>,
    #[serde(default)]
    pub pplus_release: Option<String>,
    #[serde(default)]
    pub game_build: Option<String>,
}

/// Player table schema
///
/// Represents a player in a game. Each game has 2-4 players.
///
/// Indexes:
/// - (game_id, port) - Created automatically by unique_game_id_port_constraint
/// - player_user_id_index: (user_id) - For filtering games by user/player
///
/// Unique Constraints:
/// - unique_game_id_port_constraint: (game_id, port) - Ensures unique port per game
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerRecord {
    pub _id: i64,
    pub game_id: i64,                 // Foreign key to game._id, indexed
    pub port: i64,                    // Port number (1-4), part of composite index and unique constraint
    pub r#type: Option<i64>,          // Player type (human, CPU, etc.)
    pub character_id: Option<i64>,    // Character ID from Slippi
    pub character_color: Option<i64>, // Character color/costume
    pub team_id: Option<i64>,         // Team ID for team games
    pub is_winner: Option<i64>,       // Boolean: 0=lost, 1=won, NULL=unknown/in-progress
    pub start_stocks: Option<i64>,    // Starting stock count
    pub connect_code: Option<String>, // Slippi connect code (e.g., "MANG#0")
    pub display_name: Option<String>, // Player display name
    pub tag: Option<String>,          // In-game player tag
    pub user_id: Option<String>,      // Indexed for user filtering; Slippi user ID
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewPlayer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub _id: Option<i64>,
    pub game_id: i64,
    pub port: i64,
    #[serde(default)]
    pub r#type: Option<i64>,
    #[serde(default)]
    pub character_id: Option<i64>,
    #[serde(default)]
    pub character_color: Option<i64>,
    #[serde(default)]
    pub team_id: Option<i64>,
    #[serde(default)]
    pub is_winner: Option<i64>,
    #[serde(default)]
    pub start_stocks: Option<i64>,
    #[serde(default)]
    pub connect_code: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub user_id: Option<String>,
}

/// Highlight cache schema
///
/// A replay's highlights and L+R+Z clips (src/replays/highlights), as JSON (ReplayHighlights). A row
/// is used while the file's size and modification time, the detector version and the mode (what was
/// looked for) are the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HighlightCacheRecord {
    pub path: String, // the replay's full path (primary key)
    pub size_bytes: i64,
    /// The file's `mtimeMs` as Node gave it: with a fraction, so a REAL in most rows.
    pub mtime_ms: f64,
    pub detector_version: i64,
    pub mode: String,
    pub result: String,
}

impl FileRecord {
    pub(crate) fn read(columns: &Columns, row: &rusqlite::Row<'_>) -> Result<Self, DatabaseError> {
        Ok(Self {
            _id: columns.integer(row, "_id")?,
            folder: columns.text(row, "folder")?,
            name: columns.text(row, "name")?,
            size_bytes: columns.integer(row, "size_bytes")?,
            birth_time: columns.text_or_null(row, "birth_time")?,
        })
    }
}

impl GameRecord {
    pub(crate) fn read(columns: &Columns, row: &rusqlite::Row<'_>) -> Result<Self, DatabaseError> {
        Ok(Self {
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
    }
}

impl PlayerRecord {
    pub(crate) fn read(columns: &Columns, row: &rusqlite::Row<'_>) -> Result<Self, DatabaseError> {
        Ok(Self {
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
    }
}

impl HighlightCacheRecord {
    /// The rows of a statement that selects the cache's columns (`select * from "highlight_cache"
    /// ...`: the cache is read and written by the replays module, with its own statements).
    pub fn all(db: &rusqlite::Connection, statement: &crate::sqlite::Statement) -> Result<Vec<Self>, DatabaseError> {
        crate::sqlite::all(db, statement, |columns, row| {
            Ok(Self {
                path: columns.text(row, "path")?,
                size_bytes: columns.integer(row, "size_bytes")?,
                mtime_ms: columns.number(row, "mtime_ms")?,
                detector_version: columns.integer(row, "detector_version")?,
                mode: columns.text(row, "mode")?,
                result: columns.text(row, "result")?,
            })
        })
    }
}
