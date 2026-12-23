use crate::kysely::{Expr, SelectQueryBuilder};
use crate::sqlite::{Param, Statement};

use super::types::{
    DateFilter, DurationFilter, FileNameFilter, GameFilter, GameModeFilter, MatchupFilter, PlayerFilter, RankedFilter,
    ReplayFilter, SessionFilter, StageFilter, TeamsFilter, TextSearchFilter, STADIUM_GAME_MODES,
};

/// Duration offset in frames.
/// The first frame in a replay is -123, so raw last_frame values start at -123.
/// When displaying duration to users, 123 is added (see the page's lib/time.ts).
/// This constant converts user-facing frames to raw database frames.
pub const DURATION_OFFSET: f64 = -123.0;

fn numbers(values: &[f64]) -> Vec<Param> {
    values.iter().map(|value| Param::number(*value)).collect()
}

fn truthy(flag: Option<bool>) -> bool {
    flag == Some(true)
}

/// `eb.selectFrom("player").whereRef("player.game_id", "=", "game._id")`: the players of the row's game.
fn players_of_the_game() -> SelectQueryBuilder {
    SelectQueryBuilder::select_from("player").where_ref("player.game_id", "=", "game._id")
}

fn exists(players: SelectQueryBuilder) -> Expr {
    Expr::exists(players.select(&["player._id"]))
}

/// Apply all filters to a query
pub fn apply_filters(query: SelectQueryBuilder, filters: &[ReplayFilter]) -> SelectQueryBuilder {
    filters.iter().fold(query, apply_filter)
}

/// Apply a single filter to a query
fn apply_filter(query: SelectQueryBuilder, filter: &ReplayFilter) -> SelectQueryBuilder {
    match filter {
        ReplayFilter::Duration(filter) => apply_duration_filter(query, filter),
        ReplayFilter::Player(filter) => apply_player_filter(query, filter),
        ReplayFilter::GameMode(filter) => apply_game_mode_filter(query, filter),
        ReplayFilter::Stage(filter) => apply_stage_filter(query, filter),
        ReplayFilter::TextSearch(filter) => apply_text_search_filter(query, filter),
        ReplayFilter::Matchup(filter) => apply_matchup_filter(query, filter),
        ReplayFilter::Date(filter) => apply_date_filter(query, filter),
        ReplayFilter::Ranked(filter) => apply_ranked_filter(query, filter),
        ReplayFilter::Teams(filter) => apply_teams_filter(query, filter),
        ReplayFilter::Session(filter) => apply_session_filter(query, filter),
        ReplayFilter::FileName(filter) => apply_file_name_filter(query, filter),
        ReplayFilter::Game(filter) => apply_game_filter(query, filter),
        ReplayFilter::Unknown => query,
    }
}

/// Apply duration filter to query
/// Stadium modes (Home Run Contest, Target Test) are excluded from duration filtering
/// Supports negation to exclude games within the duration range
fn apply_duration_filter(query: SelectQueryBuilder, filter: &DurationFilter) -> SelectQueryBuilder {
    // Build duration conditions
    let build_duration_conditions = || {
        let mut duration_conditions = Vec::new();

        if let Some(min_frames) = filter.min_frames {
            // Convert user-facing frames to raw database frames
            duration_conditions.push(Expr::cmp("game.last_frame", ">=", Param::number(min_frames + DURATION_OFFSET)));
        }

        if let Some(max_frames) = filter.max_frames {
            // Convert user-facing frames to raw database frames
            duration_conditions.push(Expr::cmp("game.last_frame", "<=", Param::number(max_frames + DURATION_OFFSET)));
        }

        // Combine duration conditions with AND
        if duration_conditions.is_empty() {
            None
        } else {
            Some(Expr::and(duration_conditions))
        }
    };

    // Handle negation
    if truthy(filter.negate) {
        // Negate: Exclude games that match the duration criteria
        // Include games that:
        // 1. Are stadium modes (excluded from duration filtering)
        // 2. Have null duration (unknown)
        // 3. Don't meet the duration criteria
        let mut conditions = Vec::new();

        // Always include stadium modes
        conditions.push(Expr::in_list("game.mode", "in", numbers(&STADIUM_GAME_MODES)));

        // Include games with unknown duration (null)
        conditions.push(Expr::is_null("game.last_frame"));

        // Include games that DON'T match the duration range
        if let Some(duration_condition) = build_duration_conditions() {
            conditions.push(Expr::not(duration_condition));
        }

        // OR all conditions together
        return query.where_(Expr::or(conditions));
    }

    // Normal (non-negated): Include games that match the duration criteria
    let mut conditions = Vec::new();

    // Always include stadium modes regardless of duration
    conditions.push(Expr::in_list("game.mode", "in", numbers(&STADIUM_GAME_MODES)));

    // Build duration conditions
    if let Some(duration_condition) = build_duration_conditions() {
        conditions.push(duration_condition);
    }

    // A game someone won counts whatever its length (a quick game set is still a game)
    if truthy(filter.or_won) {
        conditions.push(exists(players_of_the_game().where_(Expr::cmp("player.is_winner", "=", Param::Integer(1)))));
    }

    // Always include games with unknown duration (null)
    conditions.push(Expr::is_null("game.last_frame"));

    // OR all conditions together
    query.where_(Expr::or(conditions))
}

/// Apply player filter to query
/// Uses EXISTS subquery to find games where a player matching the criteria participated
/// All filter fields must match the same player (AND logic)
///
/// Supports both exact matching (=) and fuzzy matching (LIKE) for text fields:
/// - tagExact/displayNameExact = true: Uses exact = match
/// - tagExact/displayNameExact = false/undefined: Uses fuzzy LIKE with % wildcards (default)
///
/// Supports negation:
/// - negate = false/undefined: Include games where player matches (EXISTS)
/// - negate = true: Exclude games where player matches (NOT EXISTS)
fn apply_player_filter(query: SelectQueryBuilder, filter: &PlayerFilter) -> SelectQueryBuilder {
    let mut conditions = Vec::new();

    // Add identifier conditions (all must match - AND logic)
    if let Some(connect_code) = &filter.connect_code {
        conditions.push(Expr::cmp("player.connect_code", "=", connect_code.as_str()));
    }
    if let Some(user_id) = &filter.user_id {
        conditions.push(Expr::cmp("player.user_id", "=", user_id.as_str()));
    }

    // Display name - fuzzy (default) or exact match
    if let Some(display_name) = &filter.display_name {
        if truthy(filter.display_name_exact) {
            conditions.push(Expr::cmp("player.display_name", "=", display_name.as_str()));
        } else {
            // Fuzzy match is default
            conditions.push(Expr::cmp("player.display_name", "like", format!("%{display_name}%")));
        }
    }

    // Tag - fuzzy (default) or exact match
    if let Some(tag) = &filter.tag {
        if truthy(filter.tag_exact) {
            conditions.push(Expr::cmp("player.tag", "=", tag.as_str()));
        } else {
            // Fuzzy match is default
            conditions.push(Expr::cmp("player.tag", "like", format!("%{tag}%")));
        }
    }

    if let Some(port) = filter.port {
        conditions.push(Expr::cmp("player.port", "=", Param::number(port)));
    }
    if let Some(character_ids) = &filter.character_ids {
        if !character_ids.is_empty() {
            conditions.push(Expr::in_list("player.character_id", "in", numbers(character_ids)));
        }
    }

    // Add winner condition if specified
    if filter.must_be_winner == Some(true) {
        conditions.push(Expr::cmp("player.is_winner", "=", Param::Integer(1)));
    } else if filter.must_be_winner == Some(false) {
        // MustBeWinner false means the player lost (is_winner = 0)
        // We only want to match explicit losers, not unknown
        conditions.push(Expr::cmp("player.is_winner", "=", Param::Integer(0)));
    }

    // Combine all conditions with AND
    let exists_query = exists(players_of_the_game().where_(Expr::and(conditions)));

    // Apply negation if specified
    if truthy(filter.negate) {
        return query.where_(Expr::not(exists_query));
    }

    query.where_(exists_query)
}

/// Apply game mode filter to query
/// Supports negation to exclude specific game modes
fn apply_game_mode_filter(query: SelectQueryBuilder, filter: &GameModeFilter) -> SelectQueryBuilder {
    if filter.modes.is_empty() {
        return query;
    }

    // Apply negation if specified
    if truthy(filter.negate) {
        return query.where_(Expr::in_list("game.mode", "not in", numbers(&filter.modes)));
    }

    query.where_(Expr::in_list("game.mode", "in", numbers(&filter.modes)))
}

/// Apply stage filter to query
/// Filters games by stage ID using OR logic (match any of the specified stages)
/// Supports negation to exclude specific stages
fn apply_stage_filter(query: SelectQueryBuilder, filter: &StageFilter) -> SelectQueryBuilder {
    if filter.stage_ids.is_empty() {
        return query;
    }

    // Apply negation if specified
    if truthy(filter.negate) {
        return query.where_(Expr::in_list("game.stage", "not in", numbers(&filter.stage_ids)));
    }

    query.where_(Expr::in_list("game.stage", "in", numbers(&filter.stage_ids)))
}

/// What JavaScript's `String.prototype.trim` takes off: its white space and line ends (Rust's
/// `trim` knows U+0085 as a space and U+FEFF not; JavaScript the other way round).
fn is_js_white_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

/// Apply text search filter to query
/// Searches across player fields (connect code, display name, tag) and file names using case-insensitive LIKE
/// Note: SQLite's LIKE operator is case-insensitive by default (unlike PostgreSQL)
/// Returns games where ANY of the searchable fields match the query (OR logic)
/// Supports negation to exclude games matching the search text
fn apply_text_search_filter(query: SelectQueryBuilder, filter: &TextSearchFilter) -> SelectQueryBuilder {
    // Skip if query is empty
    if filter.query.chars().all(is_js_white_space) {
        return query;
    }

    let search_pattern = format!("%{}%", filter.query);

    // Build the search condition
    let build_search_condition = || {
        // If only searching file names
        if truthy(filter.search_file_name_only) {
            return Expr::cmp("file.name", "like", search_pattern.as_str());
        }

        // General search: check player fields OR file name
        Expr::or(vec![
            // Search in file name
            Expr::cmp("file.name", "like", search_pattern.as_str()),
            // Search in player fields using EXISTS subquery
            // This finds games where at least one player matches the search text
            exists(players_of_the_game().where_(Expr::or(vec![
                Expr::cmp("player.connect_code", "like", search_pattern.as_str()),
                Expr::cmp("player.display_name", "like", search_pattern.as_str()),
                Expr::cmp("player.tag", "like", search_pattern.as_str()),
            ]))),
        ])
    };

    // Apply negation if specified
    if truthy(filter.negate) {
        return query.where_(Expr::not(build_search_condition()));
    }

    query.where_(build_search_condition())
}

/// Apply matchup filter to query
/// Requires BOTH conditions to be met in the SAME game:
/// - A player who played one of the winning characters and won
/// - A different player who played one of the losing characters and lost
/// This uses a single query with correlated subqueries to ensure both conditions
/// are met by different players in the same game.
fn apply_matchup_filter(query: SelectQueryBuilder, filter: &MatchupFilter) -> SelectQueryBuilder {
    // Build condition: There exists a winner player AND there exists a loser player in the same game
    // Both must be different players (different ports)

    // Winner condition: some player with winning character who won
    let winner_condition = exists(
        players_of_the_game()
            .where_(Expr::in_list("player.character_id", "in", numbers(&filter.winner_char_ids)))
            .where_(Expr::cmp("player.is_winner", "=", Param::Integer(1))),
    );

    // Loser condition: some player with losing character who lost (is_winner = 0)
    // Note: We use is_winner = 0 (not is null) to ensure we only match actual losers
    let loser_condition = exists(
        players_of_the_game()
            .where_(Expr::in_list("player.character_id", "in", numbers(&filter.loser_char_ids)))
            .where_(Expr::cmp("player.is_winner", "=", Param::Integer(0))),
    );

    // Both conditions must be true (AND logic)
    let combined = Expr::and(vec![winner_condition, loser_condition]);

    if truthy(filter.negate) {
        return query.where_(Expr::not(combined));
    }

    query.where_(combined)
}

/// Apply date filter to query
/// Filters games by start_time using comparison operators
/// The database stores start_time as ISO 8601 strings in local time.
/// Supports negation to exclude games within the date range
fn apply_date_filter(query: SelectQueryBuilder, filter: &DateFilter) -> SelectQueryBuilder {
    let build_date_conditions = || {
        let mut date_conditions = Vec::new();

        if let Some(min_date) = &filter.min_date {
            date_conditions.push(Expr::cmp("game.start_time", ">=", min_date.as_str()));
        }

        if let Some(max_date) = &filter.max_date {
            date_conditions.push(Expr::cmp("game.start_time", "<=", max_date.as_str()));
        }

        if let Some(max_date_exclusive) = &filter.max_date_exclusive {
            date_conditions.push(Expr::cmp("game.start_time", "<", max_date_exclusive.as_str()));
        }

        if date_conditions.is_empty() {
            None
        } else {
            Some(Expr::and(date_conditions))
        }
    };

    if truthy(filter.negate) {
        let mut conditions = Vec::new();

        conditions.push(Expr::is_null("game.start_time"));

        if let Some(date_condition) = build_date_conditions() {
            conditions.push(Expr::not(date_condition));
        }

        return query.where_(Expr::or(conditions));
    }

    let mut conditions = Vec::new();

    if let Some(date_condition) = build_date_conditions() {
        conditions.push(date_condition);
    }

    conditions.push(Expr::is_null("game.start_time"));

    query.where_(Expr::or(conditions))
}

/// Apply ranked filter to query
/// Filters games by is_ranked column (0 = unranked, 1 = ranked)
/// Supports negation to include the opposite
fn apply_ranked_filter(query: SelectQueryBuilder, filter: &RankedFilter) -> SelectQueryBuilder {
    let value = Param::Integer(if filter.is_ranked { 1 } else { 0 });
    if truthy(filter.negate) {
        return query.where_(Expr::cmp("game.is_ranked", "!=", value));
    }

    query.where_(Expr::cmp("game.is_ranked", "=", value))
}

fn apply_session_filter(query: SelectQueryBuilder, filter: &SessionFilter) -> SelectQueryBuilder {
    if filter.session_ids.is_empty() {
        return query;
    }
    let session_ids = || filter.session_ids.iter().map(|id| Param::text(id.as_str())).collect::<Vec<_>>();
    if truthy(filter.negate) {
        return query.where_(Expr::or(vec![
            Expr::is_null("game.session_id"),
            Expr::in_list("game.session_id", "not in", session_ids()),
        ]));
    }
    query.where_(Expr::in_list("game.session_id", "in", session_ids()))
}

fn apply_file_name_filter(query: SelectQueryBuilder, filter: &FileNameFilter) -> SelectQueryBuilder {
    let operator = if truthy(filter.negate) { "not in" } else { "in" };
    query.where_(Expr::in_list("file.name", operator, filter.file_names.iter().map(|name| Param::text(name.as_str())).collect()))
}

/// Apply teams filter to query
/// Filters games by is_teams column (0 = singles, 1 = teams/doubles)
/// Supports negation to include the opposite
fn apply_teams_filter(query: SelectQueryBuilder, filter: &TeamsFilter) -> SelectQueryBuilder {
    let value = Param::Integer(if filter.is_teams { 1 } else { 0 });
    if truthy(filter.negate) {
        return query.where_(Expr::cmp("game.is_teams", "!=", value));
    }

    query.where_(Expr::cmp("game.is_teams", "=", value))
}

/// JavaScript's `string.length`: UTF-16 code units.
fn js_length(text: &str) -> f64 {
    text.encode_utf16().count() as f64
}

/// Apply game filter to query: the games played on any of its builds (game.game_build, none read as ""); a folder by
/// its prefix (not LIKE: folders have underscores, "rex_").
fn apply_game_filter(query: SelectQueryBuilder, filter: &GameFilter) -> SelectQueryBuilder {
    let build = || Expr::raw("coalesce(game.game_build, '')", Vec::new());
    let prefix_of = |n: f64| Expr::raw("substr(coalesce(game.game_build, ''), 1, ?)", vec![Param::number(n)]);
    let mut any = Vec::new();
    if filter.pplus {
        any.push(Expr::cmp_raw(build(), "=", ""));
        any.push(Expr::cmp_raw(prefix_of(9.0), "=", "Project+:"));
    }
    if !filter.builds.is_empty() {
        any.push(Expr::in_list_raw(build(), "in", filter.builds.iter().map(|b| Param::text(b.as_str())).collect()));
    }
    for folder in &filter.folders {
        let prefix = format!("{folder}:");
        any.push(Expr::cmp_raw(prefix_of(js_length(&prefix)), "=", prefix));
    }
    let games = if any.is_empty() { Expr::raw("0 = 1", Vec::new()) } else { Expr::or(any) };
    query.where_(if truthy(filter.negate) { Expr::not(Expr::parens(games)) } else { games })
}

/// The statement of a filtered query's rows, for a query written outside the repositories:
/// `applyFilters(db.selectFrom("file").innerJoin("game", ...), filters).selectAll(["file", "game"])`.
pub fn select_all_filtered(filters: &[ReplayFilter]) -> Statement {
    apply_filters(SelectQueryBuilder::file_inner_join_game(), filters).select_all(&["file", "game"])
}
