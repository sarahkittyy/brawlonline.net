//! (launcher/src/replays/types.ts)
//!
//! What crosses to the page keeps the TypeScript's field names and order. A field typed
//! `T | undefined` is written with the value `undefined` when it has none; a field typed `name?: T`
//! is left out. Part 2 makes these values (database_replay_provider): it checks each against the
//! object literal that the TypeScript writes.
//!
//! Left for part 2, with what they need of it: `ReplayProvider`, `ReplayService` (the interfaces of
//! the replay list and of the page's API), `SearchGamesOptions` and `SearchGamesResult` (they hold
//! `ReplayFilter`, ppo-database's).

use ppo_ipc::js::undefined_if_none;
use serde::{Deserialize, Serialize};

pub use crate::highlights::types::{AllHighlightsEvent, GameHighlights, ReplayHighlights};

/// The stats call's error for a file that is not ours (.brep has stats: stats/brawl_stats.rs).
pub const STATS_NOT_AVAILABLE: &str = "Stats are not available for this replay format yet.";

/// How a match's game ended, from its replay (the ENDG): with a winner (a Ranked quit's too), a
/// draw, a quit or runback, a desync, or neither (a disconnect, a crash, a file still recording).
/// Outside Ranked a quit and a desync do not count, and a draw adds no win: the match history
/// says so beside a score that has fewer wins than games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameEnding {
    Won,
    Draw,
    Quit,
    Desync,
    Unfinished,
}

/// A replay of a match's game on this computer (findReplaysForMatches).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchReplay {
    pub path: String,
    pub ending: GameEnding,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerInfo {
    pub player_index: i64,
    pub port: i64,
    #[serde(rename = "type", serialize_with = "undefined_if_none")]
    pub kind: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub character_id: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub character_color: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub team_id: Option<i64>,
    pub is_winner: bool,
    #[serde(serialize_with = "undefined_if_none")]
    pub connect_code: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub display_name: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub tag: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub start_stocks: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileResult {
    /// Database-generated file._id
    pub id: String,
    pub file_name: String,
    pub full_path: String,
    pub game: GameInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameInfo {
    pub players: Vec<PlayerInfo>,
    pub is_teams: bool,
    #[serde(serialize_with = "undefined_if_none")]
    pub stage_id: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub start_time: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub platform: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub console_nickname: Option<String>,
    #[serde(serialize_with = "undefined_if_none")]
    pub mode: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub last_frame: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub timer_type: Option<i64>,
    #[serde(serialize_with = "undefined_if_none")]
    pub starting_timer_seconds: Option<i64>,
    /// Ours: the Project+ release the replay was recorded on (common/pplus_releases.ts); undefined when unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pplus_release: Option<String>,
    /// Ours: the build it was played on ("<folder>:<hash>", common/game_stages.ts gameOfBuild); undefined from
    /// recordings before builds were recorded (Project+'s).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game_build: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderResult {
    pub name: String,
    pub full_path: String,
    pub subdirectories: Vec<FolderResult>,
}

/// A player of the replays on this computer (the player search's suggestions): their most games' name and character.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPlayer {
    pub connect_code: String,
    pub display_name: String,
    pub character_id: Option<i64>,
    pub costume: Option<i64>,
    pub games: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub current: i64,
    pub total: i64,
}

/// How many replays the index has of a build and Project+ release (game.game_build, game.pplus_release).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayVersionCount {
    pub game_build: Option<String>,
    pub pplus_release: Option<String>,
    pub count: i64,
}
