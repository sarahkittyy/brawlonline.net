//! The channels between the page and the replays module, and what each takes and answers (the
//! page's side is launcher/src/replays/ipc.ts). The handlers are in setup.rs.

use serde::{Deserialize, Serialize};

use crate::stats::brawl_stats::Stats;
use crate::types::FileResult;

// Handlers

/// `SearchGamesOptions` → `SearchGamesResult`
pub const SEARCH_GAMES: &str = "searchGames";
/// `{ query, limit }` → `ReplayPlayer[]`
pub const SEARCH_PLAYERS: &str = "searchReplayPlayers";
/// `SearchGamesOptions` → `string[]`
pub const GET_ALL_FILE_PATHS: &str = "getAllFilePaths";
/// `{}` → `ReplayVersionCount[]`
pub const REPLAY_VERSION_COUNTS: &str = "replayVersionCounts";
/// `{ folders }` → `FolderResult[]`
pub const INITIALIZE_FOLDER_TREE: &str = "initializeFolderTree";
/// `{ folderPath }` → `FolderResult[]`
pub const SELECT_TREE_FOLDER: &str = "selectTreeFolder";
/// `{ filePath }` → `{ file, stats }`
pub const CALCULATE_GAME_STATS: &str = "calculateGameStats";
/// `{ filePath }` → `{ file, stadiumStats }`
pub const CALCULATE_STADIUM_STATS: &str = "calculateStadiumStats";
/// `{ fileIds }` → `{ success }`
pub const DELETE_REPLAYS: &str = "deleteReplays";
/// `{ matchIds, folders }` → `Record<string, MatchReplay[]>`
pub const FIND_REPLAYS_FOR_MATCHES: &str = "findReplaysForMatches";
/// `{ filters, limit }` → `FileResult[]`, newest first (Matches & Replays: a set's games, the games with a player);
/// unlike `searchGames`, a later call does not cut an earlier one short.
pub const LIST_GAMES: &str = "listGames";
/// `{ filePath }` → `ReplayHighlights`
pub const GET_REPLAY_HIGHLIGHTS: &str = "getReplayHighlights";
/// `{}` → `{ games, pending, total }`
pub const GET_ALL_HIGHLIGHTS: &str = "getAllHighlights";
/// `{}` → `StringsProgress`: finds the strings the Highlights tab's filter looks through (highlights/string_search.rs).
pub const FIND_HIGHLIGHT_STRINGS: &str = "findHighlightStrings";
/// `StringSearch` → `StringsFound`
pub const SEARCH_HIGHLIGHT_STRINGS: &str = "searchHighlightStrings";
/// `{ starred }` → `StringsFound`
pub const STARRED_HIGHLIGHT_STRINGS: &str = "starredHighlightStrings";

// Events

/// `AllHighlightsEvent`
pub const ALL_HIGHLIGHTS_EVENT: &str = "replays_allHighlights";
/// `StringsProgress`
pub const HIGHLIGHT_STRINGS_EVENT: &str = "replays_highlightStrings";
/// `Progress`
pub const LOAD_PROGRESS_UPDATED_EVENT: &str = "replays_loadProgressUpdated";
/// `{ filePath, play? }`. `play`: main didn't play it (its release's files or its mod are not
/// here): the renderer plays it, asking first. (Sent by the launcher's file opening, not by this
/// module.)
pub const STATS_PAGE_REQUESTED_EVENT: &str = "replays_showStatsPage";

/// `{ starred }`: the highlights starred, for those of them the filter found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StarredStrings {
    pub starred: Vec<crate::highlights::strings::StarredString>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchPlayers {
    pub query: String,
    /// (Left out: `undefined`, which the endpoint's `Math.max` makes NaN.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InitializeFolderTree {
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectTreeFolder {
    pub folder_path: String,
}

/// `{ filePath }`: the payload of the stats and highlights of one replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePath {
    pub file_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameStats {
    pub file: FileResult,
    pub stats: Stats,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StadiumStats {
    pub file: FileResult,
    /// (Always `undefined`: Brawl has no stadium.)
    #[serde(serialize_with = "ppo_ipc::js::undefined_if_none")]
    pub stadium_stats: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReplays {
    pub file_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindReplaysForMatches {
    pub match_ids: Vec<String>,
    pub folders: Vec<String>,
}

/// `{ filePath, play? }` of [`STATS_PAGE_REQUESTED_EVENT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsPageRequested {
    pub file_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play: Option<bool>,
}
