//! The Replays page's filters, as the page sends them.
//!
//! A number is an `f64`: the page sends JavaScript numbers, and one with a fraction (a duration of
//! 1800.5 frames) was bound as it was. A field the page may leave out, or send as `null`, is an
//! `Option`.

use serde::{Deserialize, Serialize};

/// Filter for game duration (in frames, 60 fps)
///
/// Examples:
/// - { minFrames: 1800 } = at least 30 seconds
/// - { maxFrames: 18000 } = at most 5 minutes
/// - { minFrames: 1800, maxFrames: 18000 } = between 30s and 5min
/// - { minFrames: 1800, negate: true } = exclude games shorter than 30 seconds
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DurationFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_frames: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_frames: Option<f64>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
    /// Also include games someone won, whatever their length (with `minFrames`: hide only short games that did not finish).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub or_won: Option<bool>,
}

/// Filter for player participation
///
/// At least one of the identifier fields must be provided.
/// All specified fields are combined with AND logic - they must all match the same player.
///
/// Examples:
/// - { connectCode: "MANG#0" } = games with a player who has connect code MANG#0
/// - { connectCode: "MANG#0", mustBeWinner: true } = games where MANG#0 won
/// - { connectCode: "MANG#0", port: 1, mustBeWinner: true } = games where MANG#0 was port 1 and won
/// - { connectCode: "MANG#0", characterIds: [2, 20], mustBeWinner: true } = games where MANG#0 played Fox or Falco and won
/// - { port: 1 } = games where port 1 exists (any player)
/// - { tag: "aklo" } = games where tag contains "aklo" (fuzzy LIKE match - default)
/// - { tag: "aklo", tagExact: true } = games where tag exactly equals "aklo" (exact = match)
/// - { characterIds: [15], negate: true } = exclude games with Puff
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerFilter {
    // Player identifiers (all use AND logic)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Port number (1-4)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<f64>,
    /// Character IDs (OR logic - player played any of these characters)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_ids: Option<Vec<f64>>,
    // Optional win condition
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub must_be_winner: Option<bool>,
    // Exact matching flags (true = use exact match with =, false/undefined = fuzzy match with LIKE)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag_exact: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name_exact: Option<bool>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for game mode. Game mode values are from @slippi/slippi-js GameMode enum.
///
/// Examples:
/// - { modes: [8] } = online games only
/// - { modes: [2, 8] } = vs or online
/// - { modes: [15, 32] } = stadium modes only
/// - { modes: [15, 32], negate: true } = exclude stadium modes
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameModeFilter {
    pub modes: Vec<f64>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for stage
///
/// Uses stage IDs from @slippi/slippi-js
/// Multiple stage IDs are combined with OR logic (match any of the specified stages)
///
/// Examples:
/// - { stageIds: [31] } = Battlefield only
/// - { stageIds: [31, 32] } = Battlefield OR Final Destination
/// - { stageIds: [2, 3, 8, 28, 31, 32] } = Legal stages (FoD, PS, Yoshi's Story, DL, BF, FD)
/// - { stageIds: [32], negate: true } = exclude Final Destination
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageFilter {
    pub stage_ids: Vec<f64>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for general text searching across replay data
///
/// Uses SQL LIKE for case-insensitive fuzzy matching (case-insensitive by default in SQLite).
/// Searches across ALL player fields (connect code, display name, tag) and file names.
/// Returns a match if the query appears in ANY of these fields.
///
/// This is distinct from PlayerFilter in that:
/// - PlayerFilter: Structured queries with exact matching and AND logic for specific players
/// - TextSearchFilter: Quick fuzzy search with OR logic across all searchable fields
///
/// Examples:
/// - { query: "mango" } = fuzzy search for "mango" in all player fields and file names
/// - { query: "FOO#123" } = fuzzy search, would match "FOO#1234" or "FOO#123"
/// - { query: "game_20231201", searchFileNameOnly: true } = search only file names
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextSearchFilter {
    pub query: String,
    /// Optional: if true, only search file names (not player fields)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_file_name_only: Option<bool>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for matchup (character vs character)
/// Requires BOTH conditions to be met:
/// - A player who played one of the winner characters and won
/// - A different player who played one of the loser characters and lost
/// Both players must be in the same game.
///
/// Examples:
/// - { winnerCharIds: [2], loserCharIds: [9] } = Fox beat Marth
/// - { winnerCharIds: [2], loserCharIds: null } = Fox won (any opponent) - USE PlayerFilter instead
/// - { winnerCharIds: null, loserCharIds: [9] } = Marth lost (any opponent) - USE PlayerFilter instead
///
/// Note: For single-sided filters (winner only or loser only), use PlayerFilter with mustBeWinner.
/// MatchupFilter is specifically for when you want to match BOTH sides.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchupFilter {
    /// Character IDs of the winner (OR logic)
    pub winner_char_ids: Vec<f64>,
    /// Character IDs of the loser (OR logic)
    pub loser_char_ids: Vec<f64>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for game start date
/// The database stores start_time as ISO 8601 strings in local time.
/// This filter compares against the game.start_time column.
///
/// Examples:
/// - { minDate: "2024-01-01T00:00:00.000Z" } = games on or after Jan 1, 2024
/// - { maxDate: "2024-12-31T00:00:00.000Z" } = games on or before Dec 31, 2024
/// - { minDate: "...", maxDate: "..." } = games between dates (inclusive)
/// - { minDate: "...", maxDate: "...", negate: true } = exclude games in date range
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateFilter {
    /// ISO date string (inclusive)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_date: Option<String>,
    /// ISO date string (inclusive, for <= comparisons)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_date: Option<String>,
    /// ISO date string (exclusive, for exact date queries)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_date_exclusive: Option<String>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for ranked games
/// Uses game.is_ranked column (0 = unranked, 1 = ranked)
///
/// Examples:
/// - { isRanked: true } = ranked games only
/// - { isRanked: false } = unranked games only
/// - { isRanked: true, negate: true } = unranked games only
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedFilter {
    #[serde(default)]
    pub is_ranked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for teams/doubles games
/// Uses game.is_teams column (0 = singles, 1 = teams/doubles)
///
/// Examples:
/// - { isTeams: true } = teams/doubles games only
/// - { isTeams: false } = singles games only
/// - { isTeams: true, negate: true } = singles games only
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamsFilter {
    #[serde(default)]
    pub is_teams: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for the online match a game was part of (a set's games, a runback): the replay's match
/// id (game.session_id), as the server's match history names it.
///
/// Examples:
/// - { sessionIds: ["mode.ranked-2026-10-12T18:02:55.120Z-1a"] } = that set's games
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFilter {
    pub session_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for the replay's file (file.name, with its extension), whatever folder it is in: Replays' starred games.
/// No name keeps no game.
///
/// Examples:
/// - { fileNames: ["2026-12-17 0227 Ranked G1 - Alice vs Bob.brep"] } = that game
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileNameFilter {
    pub file_names: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

/// Filter for the game a replay was played on (game.game_build, "<folder>:<hash>"; common/game_stages.ts gameFilterOf
/// makes one from games): any of Project+ (no build, or P+'s folder), these builds, or any build in these folders.
///
/// Examples:
/// - { pplus: true, builds: [], folders: [] } = Project+'s replays only
/// - { pplus: false, builds: ["Cobalt:fe22..."], folders: ["Cobalt"] } = Cobalt's
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFilter {
    #[serde(default)]
    pub pplus: bool,
    pub builds: Vec<String>,
    pub folders: Vec<String>,
    /// If true, excludes matches instead of including them
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negate: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ReplayFilter {
    #[serde(rename = "game")]
    Game(GameFilter),
    #[serde(rename = "duration")]
    Duration(DurationFilter),
    #[serde(rename = "session")]
    Session(SessionFilter),
    #[serde(rename = "fileName")]
    FileName(FileNameFilter),
    #[serde(rename = "player")]
    Player(PlayerFilter),
    #[serde(rename = "gameMode")]
    GameMode(GameModeFilter),
    #[serde(rename = "stage")]
    Stage(StageFilter),
    #[serde(rename = "textSearch")]
    TextSearch(TextSearchFilter),
    #[serde(rename = "matchup")]
    Matchup(MatchupFilter),
    #[serde(rename = "date")]
    Date(DateFilter),
    #[serde(rename = "ranked")]
    Ranked(RankedFilter),
    #[serde(rename = "teams")]
    Teams(TeamsFilter),
    /// A `type` this launcher does not know: the query is left as it is.
    #[serde(other)]
    Unknown,
}

// Game mode constants
#[allow(dead_code)]
const VS: f64 = 2.0;
#[allow(dead_code)]
const ONLINE: f64 = 8.0;
const TARGET_TEST: f64 = 15.0;
const HOME_RUN_CONTEST: f64 = 32.0;


/// Stadium game modes (Home Run Contest, Target Test) that should be excluded from duration filtering
pub const STADIUM_GAME_MODES: [f64; 2] = [HOME_RUN_CONTEST, TARGET_TEST];
