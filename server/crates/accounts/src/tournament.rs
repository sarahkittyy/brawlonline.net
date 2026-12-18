//! The tournament API (`GET /v1/t/games`, docs/tournament-api.md): one read-only, token-protected
//! call for a tournament site that runs its brackets on this server. Given the event's connect
//! codes, it returns the Direct and room matches among those players made or reported on since a
//! recent time, each with every game's reports, and which of them are in a room right now, so the
//! site reports sets and runs its no-show timers without players copying anything by hand.
//!
//! **Off unless `TOURNAMENT_API_TOKEN` is set**: the route answers 404 then. The token is checked
//! by [`TournamentAuth`], the handler's first argument, before the query string is read. Nothing
//! here writes: it reads `users`, `mm_matches`, `game_reports` and mm's status snapshot.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};

use axum::extract::rejection::QueryRejection;
use axum::extract::{ConnectInfo, FromRequestParts, Query, State};
use axum::http::request::Parts;
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use common::codes::parse_connect_code;
use common::net::ip_key;
use common::ranked::{count_wins, GameReport};
use common::rooms::RoomStatus;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::api::{client_ip, limit};
use crate::error::{ApiError, ApiResult};
use crate::history::{
    mode_name, room_places, room_wins, MatchRoom, MatchRoomSet, MatchRuleset, PlaceReport, MODE_ROOM,
};
use crate::{cursor, AppState};

/// `mm_matches.mode` of a Direct match (connect code against connect code).
const MODE_DIRECT: i16 = 2;
/// How far back `since` may reach: a running event's games, not anyone's history.
pub const SINCE_WINDOW_HOURS: i64 = 48;
/// Matches made longer than this before `since` are not looked at (a set doesn't last that long).
const MATCH_AGE_HOURS: i32 = 12;
/// The most matches in one page (`nextCursor` asks for the rest).
pub const PAGE: i64 = 200;
/// The most connect codes one call takes.
pub const MAX_CODES: usize = 512;

/// The caller holds the tournament token and is within the limits: 404 when the API is off, 401 for
/// a missing or wrong token (429 after a few of those from one address), 429 past
/// [`common::ratelimit::TOURNAMENT_WINDOWS`].
pub struct TournamentAuth;

impl FromRequestParts<AppState> for TournamentAuth {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = state.cfg.tournament_api_token.as_ref();
        if token.is_none_or(|t| t.is_empty()) {
            return Err(ApiError::not_found());
        }
        if !crate::global_chat::bearer_is(token, &parts.headers) {
            let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
            let peer = peer.unwrap_or_else(|| SocketAddr::new(IpAddr::from([0, 0, 0, 0]), 0));
            let ip = ip_key(client_ip(state, &parts.headers, peer));
            // The same limiter decides what is logged: the first few wrong tokens per address only.
            return match limit(state, |l, now| l.tournament_bad_token.check(&ip, now)) {
                Ok(()) => {
                    tracing::warn!(%ip, "tournament API: wrong token");
                    Err(ApiError::unauthorized().with_message("Missing or wrong tournament API token"))
                }
                Err(wait) => Err(ApiError::rate_limited(wait)),
            };
        }
        limit(state, |l, now| l.tournament.check(&(), now)).map_err(ApiError::rate_limited)?;
        Ok(TournamentAuth)
    }
}

#[derive(Debug, Deserialize)]
pub struct GamesQuery {
    /// The event's connect codes, comma separated (at most [`MAX_CODES`]).
    pub codes: Option<String>,
    /// Matches made or reported on at or after this time (RFC 3339, at most [`SINCE_WINDOW_HOURS`] ago).
    pub since: Option<String>,
    /// The previous page's `nextCursor`.
    pub cursor: Option<String>,
}

/// One report, as stored, with each player's uid replaced by their connect code.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportView {
    /// The reporter's connect code.
    pub by: String,
    pub at: DateTime<Utc>,
    /// The winner it names (Direct; null for a draw and for room games, which report places).
    pub winner_code: Option<String>,
    pub stage_id: Option<i32>,
    pub duration_frames: Option<i32>,
    /// The report's `players` as the game sent them (`characterId`, `stocksRemaining`, `damage`,
    /// and in a room `port`, `team`, `place`, `left`), `uid` replaced by `connectCode`.
    pub players: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameView {
    /// `<matchId>/<gameIndex>`: stable.
    pub id: String,
    pub game_index: i32,
    /// Who won by the players' own match history's rules: Direct, the winner every report names; a
    /// room, the first places most reports give. Empty when the reports disagree or it was a draw.
    pub winner_codes: Vec<String>,
    /// Oldest first.
    pub reports: Vec<ReportView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchView {
    pub match_id: String,
    /// `direct` or `room`.
    pub mode: &'static str,
    /// The build when it is a mod of P+ (mm's id); null for P+.
    pub game: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Its newest report, or when it was made; `since` and the order compare with it.
    pub updated_at: DateTime<Utc>,
    /// The players' connect codes, in the match's order; `ports` and `teams` follow it (rooms).
    pub codes: Vec<String>,
    pub ports: Option<Vec<i16>>,
    pub teams: Option<Vec<i16>>,
    /// A room match's room, ruleset and set, as `GET /v1/me/matches` has them.
    pub room: Option<MatchRoom>,
    /// Empty: the players found each other and have not reported a game yet.
    pub games: Vec<GameView>,
}

/// A named player in a room now (mm's status snapshot).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    pub connect_code: String,
    pub room_code: String,
    pub status: RoomStatus,
    pub host: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GamesResponse {
    /// The server's time when it read: the next poll's `since` is this minus a minute.
    pub as_of: DateTime<Utc>,
    /// Codes in `codes` that nobody has.
    pub unknown_codes: Vec<String>,
    /// Oldest `updatedAt` first.
    pub matches: Vec<MatchView>,
    /// Set when there are more: ask again with the same query and `cursor` set to it.
    pub next_cursor: Option<String>,
    /// The named players who are in a room right now; null when mm's status can't be read.
    pub in_rooms: Option<Vec<Presence>>,
}

#[derive(Debug, sqlx::FromRow)]
struct MatchRow {
    match_id: String,
    mode: i16,
    game: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    players: Vec<Uuid>,
    ports: Option<Vec<i16>>,
    teams: Option<Vec<i16>>,
    room_code: Option<String>,
    room_mode: Option<String>,
    ruleset_code: Option<String>,
    ruleset_name: Option<String>,
    ruleset_version: Option<i32>,
    room_set_id: Option<String>,
    room_set_best_of: Option<i16>,
}

#[derive(Debug, sqlx::FromRow)]
struct ReportRow {
    match_id: String,
    game_index: i32,
    reporter: Uuid,
    winner: Option<Uuid>,
    stage_id: Option<i32>,
    duration_frames: Option<i32>,
    detail: Value,
    created_at: DateTime<Utc>,
}

fn encode_cursor(at: DateTime<Utc>, match_id: &str) -> String {
    cursor::encode("t2", &[&at.timestamp_micros().to_string(), match_id])
}

fn decode_cursor(c: &str) -> Option<(DateTime<Utc>, String)> {
    let f = cursor::decode("t2", c, 2)?;
    Some((DateTime::from_timestamp_micros(f[0].parse().ok()?)?, f[1].clone()))
}

/// The codes of `codes=`, normalised, without repeats (400 for one that is not a code, or past
/// [`MAX_CODES`]).
fn parse_codes(list: Option<&str>) -> ApiResult<Vec<String>> {
    let mut codes: Vec<String> = Vec::new();
    for c in list.unwrap_or_default().split(',').map(str::trim).filter(|c| !c.is_empty()) {
        let c = parse_connect_code(c)
            .map_err(|e| ApiError::bad_request("invalid_code", format!("Invalid connect code {c}: {e}")))?
            .to_string();
        if !codes.contains(&c) {
            codes.push(c);
        }
        if codes.len() > MAX_CODES {
            return Err(ApiError::bad_request("too_many_codes", format!("At most {MAX_CODES} codes")));
        }
    }
    Ok(codes)
}

fn room_of(m: &MatchRow, base: &str) -> Option<MatchRoom> {
    (m.mode == MODE_ROOM).then_some(())?;
    Some(MatchRoom {
        code: m.room_code.clone()?,
        mode: m.room_mode.clone().unwrap_or_default(),
        ruleset: m.ruleset_code.clone().map(|code| MatchRuleset {
            link: format!("{base}/r/{code}"),
            code,
            name: m.ruleset_name.clone().unwrap_or_default(),
            version: m.ruleset_version.and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
        }),
        set: m
            .room_set_id
            .clone()
            .map(|id| MatchRoomSet { id, best_of: m.room_set_best_of.and_then(|n| u8::try_from(n).ok()).unwrap_or(0) }),
    })
}

/// The players a game counts as won for, by `history`'s rules for the match's mode.
fn winners(m: &MatchRow, game_index: i32, rs: &[&ReportRow]) -> Vec<Uuid> {
    let index = game_index.max(0) as u32;
    let wins = if m.mode == MODE_ROOM {
        let null = Value::Null;
        let reports: Vec<PlaceReport> = rs
            .iter()
            .map(|r| PlaceReport::parse(index, r.reporter, r.detail.get("players").unwrap_or(&null), &m.players))
            .collect();
        room_wins(&m.players, &room_places(&m.players, &reports))
    } else {
        let reports: Vec<GameReport> = rs
            .iter()
            .map(|r| GameReport { game_index: index, reporter: r.reporter, winner: r.winner, at: r.created_at })
            .collect();
        count_wins(&m.players, &reports)
    };
    m.players.iter().zip(wins).filter(|(_, w)| *w > 0).map(|(u, _)| *u).collect()
}

/// A report's stored `players` with each `uid` replaced by `connectCode` (left as it is when unknown).
fn with_codes(detail: &Value, code: &impl Fn(&Uuid) -> Option<String>) -> Value {
    let mut players = detail.get("players").cloned().unwrap_or(Value::Array(Vec::new()));
    for p in players.as_array_mut().into_iter().flatten() {
        let Some(obj) = p.as_object_mut() else { continue };
        let uid = obj.get("uid").and_then(Value::as_str).and_then(|s| Uuid::parse_str(s).ok());
        if let Some(c) = uid.and_then(|u| code(&u)) {
            obj.remove("uid");
            obj.insert("connectCode".into(), Value::String(c));
        }
    }
    players
}

/// `GET /v1/t/games?codes=&since=[&cursor=]`: the Direct and room matches (2-4 players) whose
/// players are all among `codes`, made or reported on at or after `since`, oldest `updatedAt`
/// first, at most [`PAGE`] a page, each with all its games' reports; and which named players are
/// in a room now. Ranked, Unranked and the 2v2 queue are never listed.
pub async fn games(
    _auth: TournamentAuth,
    State(state): State<AppState>,
    q: Result<Query<GamesQuery>, QueryRejection>,
) -> ApiResult<Json<GamesResponse>> {
    let Query(q) = q.map_err(|e| ApiError::bad_request("invalid_query", e.body_text()))?;
    let as_of = Utc::now();
    let since = q
        .since
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s.trim()).ok())
        .ok_or_else(|| ApiError::bad_request("invalid_since", "since is required, an RFC 3339 time"))?
        .with_timezone(&Utc);
    if since < as_of - Duration::hours(SINCE_WINDOW_HOURS) {
        let msg = format!("since may be at most {SINCE_WINDOW_HOURS} hours ago");
        return Err(ApiError::bad_request("since_too_old", msg));
    }
    let after = match q.cursor.as_deref().filter(|c| !c.is_empty()) {
        None => None,
        Some(c) => Some(
            decode_cursor(c)
                .filter(|(at, _)| *at >= since)
                .ok_or_else(|| ApiError::bad_request("invalid_cursor", "Not a cursor of this query"))?,
        ),
    };
    let codes = parse_codes(q.codes.as_deref())?;
    let found: Vec<(Uuid, String)> = sqlx::query_as("SELECT uid, connect_code FROM users WHERE connect_code = ANY($1)")
        .bind(&codes)
        .fetch_all(&state.pool)
        .await?;
    let code_of: HashMap<Uuid, String> = found.into_iter().collect();
    let unknown_codes = codes.iter().filter(|c| !code_of.values().any(|v| v == *c)).cloned().collect();
    let uids: Vec<Uuid> = code_of.keys().copied().collect();
    let code = |u: &Uuid| code_of.get(u).cloned();

    // One snapshot for the page and its reports.
    let mut tx = state.pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    // A match's updated_at is its newest player report, or when it was made. Reports older than
    // `since` are left out of the max, which changes nothing: it is at or after `since` either way.
    // The page is cut in (updated_at, match_id) order, so equal times are never skipped.
    let mut matches: Vec<MatchRow> = sqlx::query_as(
        "SELECT m.match_id, m.mode, m.game, m.created_at, m.players, m.ports, m.teams, m.room_code, m.room_mode,
                m.ruleset_code, m.ruleset_name, m.ruleset_version, m.room_set_id, m.room_set_best_of,
                GREATEST(m.created_at, max(r.created_at)) AS updated_at
           FROM mm_matches m
           LEFT JOIN game_reports r ON r.match_id = m.match_id AND r.reporter = ANY(m.players) AND r.created_at >= $3
          WHERE m.players <@ $1::uuid[] AND cardinality(m.players) BETWEEN 2 AND 4 AND m.mode = ANY($2)
            AND m.created_at >= $3 - make_interval(hours => $7)
          GROUP BY m.match_id
         HAVING GREATEST(m.created_at, max(r.created_at)) >= $3
            AND ($4::text IS NULL OR (GREATEST(m.created_at, max(r.created_at)), m.match_id) > ($5, $4))
          ORDER BY updated_at, m.match_id
          LIMIT $6",
    )
    .bind(&uids)
    .bind([MODE_DIRECT, MODE_ROOM])
    .bind(since)
    .bind(after.as_ref().map(|(_, id)| id.as_str()))
    .bind(after.as_ref().map(|(at, _)| *at))
    .bind(PAGE + 1)
    .bind(MATCH_AGE_HOURS)
    .fetch_all(&mut *tx)
    .await?;
    let more = matches.len() as i64 > PAGE;
    matches.truncate(PAGE as usize);
    let ids: Vec<&str> = matches.iter().map(|m| m.match_id.as_str()).collect();
    let reports: Vec<ReportRow> = sqlx::query_as(
        "SELECT r.match_id, r.game_index, r.reporter, r.winner, r.stage_id, r.duration_frames, r.detail, r.created_at
           FROM game_reports r JOIN mm_matches m USING (match_id)
          WHERE r.match_id = ANY($1) AND r.reporter = ANY(m.players)
          ORDER BY r.created_at, r.reporter",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let mut by_game: BTreeMap<(&str, i32), Vec<&ReportRow>> = BTreeMap::new();
    for r in &reports {
        by_game.entry((r.match_id.as_str(), r.game_index)).or_default().push(r);
    }
    let base = state.cfg.public_base_url.trim_end_matches('/');
    let next_cursor = more.then(|| matches.last().map(|m| encode_cursor(m.updated_at, &m.match_id))).flatten();
    let views = matches
        .iter()
        .map(|m| MatchView {
            match_id: m.match_id.clone(),
            mode: mode_name(m.mode),
            game: Some(m.game.clone()).filter(|g| !g.is_empty()),
            created_at: m.created_at,
            updated_at: m.updated_at,
            codes: m.players.iter().map(|u| code(u).unwrap_or_default()).collect(),
            ports: m.ports.clone(),
            teams: m.teams.clone().filter(|t| t.iter().any(|n| *n >= 0)),
            room: room_of(m, base),
            games: by_game
                .range((m.match_id.as_str(), i32::MIN)..=(m.match_id.as_str(), i32::MAX))
                .map(|((_, index), rs)| GameView {
                    id: format!("{}/{index}", m.match_id),
                    game_index: *index,
                    winner_codes: winners(m, *index, rs).iter().filter_map(code).collect(),
                    reports: rs
                        .iter()
                        .map(|r| ReportView {
                            by: code(&r.reporter).unwrap_or_default(),
                            at: r.created_at,
                            winner_code: r.winner.and_then(|w| code(&w)),
                            stage_id: r.stage_id,
                            duration_frames: r.duration_frames,
                            players: with_codes(&r.detail, &code),
                        })
                        .collect(),
                })
                .collect(),
        })
        .collect();

    // Who is in a room now: mm's snapshot of every room player (never 2v2 queue parties).
    let in_rooms = match state.mm_status.get().await {
        Ok(s) => Some(
            s.members
                .into_iter()
                .filter(|r| !r.twos)
                .filter_map(|r| {
                    let c = code(&Uuid::parse_str(&r.uid).ok()?)?;
                    Some(Presence { connect_code: c, room_code: r.code, status: r.status, host: r.host })
                })
                .collect(),
        ),
        Err(e) => {
            tracing::warn!("tournament API: mm status unavailable: {e}");
            None
        }
    };
    Ok(Json(GamesResponse { as_of, unknown_codes, matches: views, next_cursor, in_rooms }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursors_round_trip_and_refuse_others() {
        let at = Utc::now();
        let (back, id) = decode_cursor(&encode_cursor(at, "mode.direct:ab")).unwrap();
        assert_eq!((back.timestamp_micros(), id.as_str()), (at.timestamp_micros(), "mode.direct:ab"));
        assert!(decode_cursor("nonsense").is_none());
        assert!(decode_cursor(&cursor::encode("h1", &["1", "x"])).is_none(), "the history's cursor");
    }

    #[test]
    fn code_lists_and_stored_players() {
        assert_eq!(parse_codes(None).unwrap(), Vec::<String>::new());
        assert_eq!(parse_codes(Some("abcd#7, ABCD#007,,efg#1")).unwrap(), ["ABCD#7", "EFG#1"]);
        assert_eq!(parse_codes(Some("nonsense")).unwrap_err().code, "invalid_code");
        let many: Vec<String> = (1..=MAX_CODES + 1).map(|i| format!("ABCD#{i}")).collect();
        assert_eq!(parse_codes(Some(&many.join(","))).unwrap_err().code, "too_many_codes");
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let detail =
            serde_json::json!({"players": [{"uid": a.to_string(), "place": 1}, {"uid": b.to_string(), "left": true}]});
        let code = |u: &Uuid| (*u == a).then(|| "A#1".to_string());
        assert_eq!(
            with_codes(&detail, &code),
            serde_json::json!([{"connectCode": "A#1", "place": 1}, {"uid": b.to_string(), "left": true}])
        );
    }
}
