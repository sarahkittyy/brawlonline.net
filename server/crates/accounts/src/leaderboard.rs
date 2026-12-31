//! The ranked leaderboard (`GET /v1/ranked/leaderboard`) and a player's position on it
//! (`rank.position` of `GET /user/{uid}`), and the players per rank (`GET /v1/ranked/ranks`).
//!
//! The leaderboard lists every placed player ([`ranked::PLACEMENT_SETS`] rated sets), by rating
//! (highest first), ties by uid; a player still placing is not on it and has no position (the
//! user's, 2026-10-21: the launcher shows their rating as `????` until they place). Pages are keyset-paginated: the cursor is the last row's (rating, uid), so a
//! deep page costs the same index range scan as the first and no row is skipped or repeated
//! while ratings change between requests. Positions are counted (rows ahead of the cursor) in
//! the same snapshot as the page, so they are right on every page; the count is one pass over
//! the placed players, which is cheap at this scale.
//!
//! Each row also says how far its player moved in the last [`CHANGE_WINDOW`]: the leaderboard as
//! it stood then is rebuilt from `rating_events` (each player's rating and sets after their last
//! rated set before then), so a voided set (`pp-admin ranked void`, which deletes its events and
//! re-rates the later ones) changes the old positions too and no snapshot goes stale. That last
//! set is one index lookup per player on the game's ladder (`rating_events_uid_idx`), so the cost
//! follows the number of players, not of sets ever played: reading the whole history for it took
//! about 72 ms at 1,800 players and 160k events, the lookups about 10 ms (2026-12-10). Every
//! player with an event has a `ratings` row for that game (the settle creates it first). With
//! `changes=false` (the website, which doesn't show the moves) that query is skipped and
//! `positionChange` is null.
//!
//! `from=<position>` starts the page at that place on the board instead of after a cursor
//! (2026-12-31, bug report #1188): the launcher's list has its whole height from the start and
//! loads only the pages the player stops at, so the last of 6,000 players is one request away and
//! not 120. A page at the end takes about 20 ms (6,200 players).
//!
//! With `q`, the pages hold only the players whose display name or connect code contains it
//! (case-insensitive; the launcher's search box, Sarah's board 2026-11-09), still in leaderboard
//! order and with their positions on the whole leaderboard. A search page counts against the
//! same per-IP limit as any page; the launcher debounces and spaces its searches.

use std::collections::HashMap;
use std::net::SocketAddr;

use axum::extract::{ConnectInfo, Query, State};
use axum::http::HeaderMap;
use axum::Json;
use common::net::ip_key;
use common::ranked::{self, Standing};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::{client_ip, limit};
use crate::cursor;
use crate::error::{ApiError, ApiResult};
use crate::ranked::{stored_tier, RankView};
use crate::AppState;

pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 100;
/// Longest search text taken (longer is cut), as long as a display name can be.
pub const MAX_QUERY_CHARS: usize = 64;

/// How far back `positionChange` compares, as a Postgres interval.
pub const CHANGE_WINDOW: &str = "24 hours";

/// Where a page starts: after this row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub rating: f64,
    pub uid: Uuid,
}

impl Key {
    /// The opaque cursor. The rating goes in as its exact bits, so the next page starts
    /// exactly after this row even between two ratings that print the same.
    pub fn cursor(&self) -> String {
        cursor::encode("l1", &[&format!("{:016x}", self.rating.to_bits()), &self.uid.to_string()])
    }

    pub fn parse(c: &str) -> Option<Key> {
        let f = cursor::decode("l1", c, 2)?;
        if f[0].len() != 16 {
            return None;
        }
        let rating = f64::from_bits(u64::from_str_radix(&f[0], 16).ok()?);
        if !rating.is_finite() {
            return None;
        }
        Some(Key { rating, uid: Uuid::parse_str(&f[1]).ok()? })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// 1-based. Ties (same rating) are ordered by uid and still get their own positions.
    pub position: u64,
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: String,
    pub rating: f64,
    pub sets_played: u32,
    /// Sets won and lost.
    pub wins: u32,
    pub losses: u32,
    /// The rank held (docs/design/ranked-tiers.md).
    pub rank: Option<RankView>,
    /// Rated sets left before the player places: always 0 here (only placed players are listed),
    /// kept for older launchers.
    pub sets_to_place: u32,
    /// Places moved up (positive) or down (negative) since [`CHANGE_WINDOW`] ago; null if the
    /// player was not on the leaderboard then (placed since).
    pub position_change: Option<i64>,
    /// The player's flag and primary main, when they show them beside their name.
    #[serde(flatten)]
    pub tag: crate::profile::NameTag,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Entry>,
    /// The cursor for the next page (`after`), or null on the last page.
    pub next: Option<String>,
    /// Placed players (all of them, with a search too).
    pub total: u64,
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    uid: Uuid,
    display_name: String,
    connect_code: Option<String>,
    rating: f64,
    sets_played: i32,
    wins: i32,
    losses: i32,
    rank: Option<i16>,
    rd: Option<f64>,
}

/// The rated sets that place a player. It goes into the SQL as a literal, so the planner can
/// prove it implies `ratings_leaderboard_idx`'s `sets_played > 0` and keep reading the index.
const PLACED: u32 = ranked::PLACEMENT_SETS;

fn page_sql() -> String {
    format!(
        "SELECT r.uid, u.display_name, u.connect_code, r.rating, r.sets_played, r.wins, r.losses, r.rank, r.rd
           FROM ratings r JOIN users u ON u.uid = r.uid
          WHERE r.sets_played >= {PLACED} AND r.game = $2"
    )
}

/// One page of `game`'s leaderboard ([`crate::ranked::PPLUS`] or a mod's id): `limit` rows after
/// `after` (from the top without it); with `search`, only the players whose display name or
/// connect code contains it, ignoring case.
pub async fn page(
    pool: &PgPool,
    game: &str,
    after: Option<Key>,
    limit: u32,
    search: Option<&str>,
    changes: bool,
) -> sqlx::Result<Page> {
    page_of(pool, game, after.map_or(Start::Top, Start::After), limit, search, None, changes).await
}

/// `limit` rows of `game`'s leaderboard from the 1-based position `from` on (none past its end).
pub async fn page_from(pool: &PgPool, game: &str, from: u32, limit: u32, changes: bool) -> sqlx::Result<Page> {
    page_of(pool, game, Start::At(from.max(1)), limit, None, None, changes).await
}

/// Where a page starts.
#[derive(Debug, Clone, Copy)]
enum Start {
    Top,
    After(Key),
    /// At this position on the whole leaderboard, from 1 (not with a search).
    At(u32),
}

/// [`page`], with `only`: only these players' rows (each with its position on the whole
/// leaderboard). Without `changes`, every `position_change` is null (its query is skipped).
async fn page_of(
    pool: &PgPool,
    game: &str,
    start: Start,
    limit: u32,
    search: Option<&str>,
    only: Option<&[Uuid]>,
    changes: bool,
) -> sqlx::Result<Page> {
    let limit = i64::from(limit);
    let (after, skip) = match start {
        Start::Top => (None, 0),
        Start::After(key) => (Some(key), 0),
        Start::At(from) => (None, i64::from(from) - 1),
    };
    let mut tx = pool.begin().await?;
    // The page and the counts from one snapshot, so the positions match the rows.
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    // The cursor's condition only with a cursor, so a deep page stays an index range scan, and
    // the search with strpos rather than LIKE, so `%` and `_` in it are just characters.
    let mut sql = page_sql();
    let mut n = 2;
    if after.is_some() {
        sql.push_str(" AND (r.rating < $3 OR (r.rating = $3 AND r.uid > $4))");
        n = 4;
    }
    if search.is_some() {
        n += 1;
        sql.push_str(&format!(
            " AND (strpos(lower(u.display_name), lower(${n})) > 0
                   OR strpos(lower(COALESCE(u.connect_code, '')), lower(${n})) > 0)"
        ));
    }
    if only.is_some() {
        n += 1;
        sql.push_str(&format!(" AND r.uid = ANY(${n})"));
    }
    sql.push_str(" ORDER BY r.rating DESC, r.uid LIMIT $1");
    if skip > 0 {
        n += 1;
        sql.push_str(&format!(" OFFSET ${n}"));
    }
    let mut query = sqlx::query_as(&sql).bind(limit + 1).bind(game);
    if let Some(k) = after {
        query = query.bind(k.rating).bind(k.uid);
    }
    if let Some(text) = search {
        query = query.bind(text);
    }
    if let Some(uids) = only {
        query = query.bind(uids);
    }
    if skip > 0 {
        query = query.bind(skip);
    }
    let mut rows: Vec<Row> = query.fetch_all(&mut *tx).await?;
    // Rows up to and including the cursor's (none without one; `skip` of them without a cursor),
    // and everyone.
    let (ahead, total): (i64, i64) = sqlx::query_as(&format!(
        "SELECT count(*) FILTER (WHERE rating > $1 OR (rating = $1 AND uid <= $2)), count(*)
           FROM ratings WHERE sets_played >= {PLACED} AND game = $3"
    ))
    .bind(after.map(|k| k.rating))
    .bind(after.map(|k| k.uid))
    .bind(game)
    .fetch_one(&mut *tx)
    .await?;
    let page_uids: Vec<Uuid> = rows.iter().take(limit as usize).map(|r| r.uid).collect();
    // A search's rows (and `only`'s) are not consecutive: each one's position on the whole
    // leaderboard.
    let positions: HashMap<Uuid, i64> = if search.is_some() || only.is_some() {
        sqlx::query_as::<_, (Uuid, i64)>(&format!(
            "SELECT uid, pos FROM (
                 SELECT uid, row_number() OVER (ORDER BY rating DESC, uid) AS pos
                   FROM ratings WHERE sets_played >= {PLACED} AND game = $2) board
              WHERE uid = ANY($1)"
        ))
        .bind(&page_uids)
        .bind(game)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect()
    } else {
        HashMap::new()
    };
    // The board as it stood CHANGE_WINDOW ago: each player's last rated set before then, found
    // through the (uid, game, created_at) index rather than by reading every event.
    let before: HashMap<Uuid, i64> = if changes {
        sqlx::query_as::<_, (Uuid, i64)>(&format!(
            "SELECT uid, pos FROM (
                 SELECT uid, row_number() OVER (ORDER BY rating DESC, uid) AS pos FROM (
                     SELECT r.uid, e.rating_after AS rating, e.sets_before + 1 AS sets
                       FROM ratings r CROSS JOIN LATERAL (
                            SELECT ev.rating_after, ev.sets_before FROM rating_events ev
                             WHERE ev.uid = r.uid AND ev.game = $2
                               AND ev.created_at <= now() - interval '{CHANGE_WINDOW}'
                             ORDER BY ev.created_at DESC, ev.id DESC LIMIT 1) e
                      WHERE r.game = $2) last
                  WHERE sets >= {PLACED}) board
              WHERE uid = ANY($1)"
        ))
        .bind(&page_uids)
        .bind(game)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect()
    } else {
        HashMap::new()
    };
    let mut tags = crate::profile::name_tags(&mut *tx, &page_uids).await?;
    tx.commit().await?;

    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next = if more { rows.last().map(|r| Key { rating: r.rating, uid: r.uid }.cursor()) } else { None };
    let entries = rows
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            let position = match positions.get(&r.uid) {
                Some(&p) => p.max(1) as u64,
                None => (ahead.max(0) + skip) as u64 + 1 + i as u64,
            };
            let tier = stored_tier(r.rank, r.rd);
            let sets_played = r.sets_played.max(0) as u32;
            Entry {
                position,
                position_change: before.get(&r.uid).map(|&was| was - position as i64),
                uid: r.uid,
                display_name: r.display_name,
                connect_code: r.connect_code.unwrap_or_default(),
                rating: r.rating,
                sets_played,
                wins: r.wins.max(0) as u32,
                losses: r.losses.max(0) as u32,
                rank: RankView::of(tier.rank),
                sets_to_place: ranked::sets_to_place(sets_played),
                tag: tags.remove(&r.uid).unwrap_or_default(),
            }
        })
        .collect();
    Ok(Page { entries, next, total: total.max(0) as u64 })
}

/// A player's position on `game`'s leaderboard (`None` while placing) and the number of players
/// on it.
pub async fn placement(pool: &PgPool, uid: Uuid, game: &str, standing: Standing) -> sqlx::Result<(Option<u64>, u64)> {
    let (ahead, total): (i64, i64) = sqlx::query_as(&format!(
        "SELECT count(*) FILTER (WHERE rating > $1 OR (rating = $1 AND uid < $2)), count(*)
           FROM ratings WHERE sets_played >= {PLACED} AND game = $3"
    ))
    .bind(standing.rating)
    .bind(uid)
    .bind(game)
    .fetch_one(pool)
    .await?;
    let position = ranked::placed(standing.sets_played).then_some(ahead.max(0) as u64 + 1);
    Ok((position, total.max(0) as u64))
}

#[derive(Debug, Deserialize)]
pub struct LeaderboardQuery {
    pub limit: Option<u32>,
    pub after: Option<String>,
    /// The position (from 1) the page starts at, on the whole leaderboard; not read with `after`
    /// or a search.
    pub from: Option<u32>,
    /// Search text (trimmed, at most [`MAX_QUERY_CHARS`]); empty is no search.
    pub q: Option<String>,
    /// The game ([`crate::ranked::GameQuery`]); P+'s without it.
    pub game: Option<String>,
    /// `false`: no `positionChange` (null on every row), which saves its query. On without it.
    pub changes: Option<bool>,
}

/// `GET /v1/ranked/leaderboard?limit=&after=&from=&q=&game=&changes=`. Public; limited per client IP
/// ([`common::ratelimit::LEADERBOARD_IP_WINDOWS`]), searches included.
pub async fn leaderboard(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<LeaderboardQuery>,
) -> ApiResult<Json<Page>> {
    let ip = ip_key(client_ip(&state, &headers, peer));
    limit(&state, |l, now| l.leaderboard_ip.check(&ip, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let after = match q.after.as_deref().filter(|a| !a.is_empty()) {
        None => None,
        Some(a) => Some(Key::parse(a).ok_or_else(|| ApiError::bad_request("invalid_cursor", "Invalid cursor"))?),
    };
    let n = cursor::page_limit(q.limit, DEFAULT_LIMIT, MAX_LIMIT);
    let search = search_text(q.q.as_deref());
    let game = crate::ranked::game_param(q.game.as_deref())?;
    let changes = q.changes.unwrap_or(true);
    if let (Some(from), None, None) = (q.from, after, &search) {
        return Ok(Json(page_from(&state.pool, &game, from, n, changes).await?));
    }
    Ok(Json(page(&state.pool, &game, after, n, search.as_deref(), changes).await?))
}

/// `GET /v1/me/friends/leaderboard`: the caller's and their friends' rows of the leaderboard
/// (positions on the whole leaderboard), best first, as one page (`next` null, `total` the rows).
/// Only those placed: a friend still placing is not on the leaderboard. Session auth; limited per
/// account as the match history ([`common::ratelimit::HISTORY_WINDOWS`]).
pub async fn friends_leaderboard(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<crate::ranked::GameQuery>,
) -> ApiResult<Json<Page>> {
    let game = crate::ranked::game_param(q.game.as_deref())?;
    let user = crate::api::current_user(&state, &headers).await?;
    limit(&state, |l, now| l.history.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let friends = state.friend_cache.get(&state.pool, user.uid).await?;
    let mut uids: Vec<Uuid> = friends.iter().copied().collect();
    uids.push(user.uid);
    Ok(Json(friends_page(&state.pool, &game, &uids).await?))
}

/// The rows of `uids` that are on `game`'s leaderboard, as [`friends_leaderboard`] serves them.
pub async fn friends_page(pool: &PgPool, game: &str, uids: &[Uuid]) -> sqlx::Result<Page> {
    let mut page =
        page_of(pool, game, Start::Top, uids.len().min(u32::MAX as usize) as u32, None, Some(uids), true).await?;
    page.next = None;
    page.total = page.entries.len() as u64;
    Ok(page)
}

/// One rank of [`Ranks`]: its floor (the lowest rating that reaches it, null for Bronze 3) and how
/// many placed players hold it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankCount {
    pub rank: RankView,
    pub floor: Option<f64>,
    pub players: u64,
}

/// `GET /v1/ranked/ranks`: every rank, Bronze 3 first, with the placed players holding it (the
/// stored rank players see, demotion buffer included), and those players in all. The launcher's
/// rank chart (the leaderboard's "?" by Rank) draws the cutoffs from it and works out each
/// rank's "top %".
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ranks {
    pub ranks: Vec<RankCount>,
    pub total: u64,
}

/// `GET /v1/ranked/ranks?game=`. Public; counts against the leaderboard's per-IP limit.
pub async fn ranks(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Query(q): Query<crate::ranked::GameQuery>,
) -> ApiResult<Json<Ranks>> {
    let ip = ip_key(client_ip(&state, &headers, peer));
    limit(&state, |l, now| l.leaderboard_ip.check(&ip, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let game = crate::ranked::game_param(q.game.as_deref())?;
    Ok(Json(rank_counts(&state.pool, &game).await?))
}

/// [`Ranks`] of `game`'s placed players. A placed row without a stored rank (none since the
/// backfill) is left out of the counts and the total alike.
pub async fn rank_counts(pool: &PgPool, game: &str) -> sqlx::Result<Ranks> {
    let rows: Vec<(i16, i64)> = sqlx::query_as(&format!(
        "SELECT rank, count(*) FROM ratings
          WHERE sets_played >= {PLACED} AND game = $1 AND rank IS NOT NULL GROUP BY rank"
    ))
    .bind(game)
    .fetch_all(pool)
    .await?;
    let mut counts = vec![0u64; ranked::RANK_FLOORS.len()];
    for (rank, n) in rows {
        if let Some(r) = ranked::Rank::from_index(rank) {
            counts[r.index() as usize] += n.max(0) as u64;
        }
    }
    let ranks: Vec<RankCount> = counts
        .iter()
        .enumerate()
        .filter_map(|(i, &players)| {
            let r = ranked::Rank::from_index(i as i16)?;
            Some(RankCount { rank: RankView::of(Some(r))?, floor: r.floor().is_finite().then_some(r.floor()), players })
        })
        .collect();
    Ok(Ranks { total: counts.iter().sum(), ranks })
}

/// The search text taken from `q`: trimmed and cut to [`MAX_QUERY_CHARS`]; `None` when empty.
fn search_text(q: Option<&str>) -> Option<String> {
    q.map(|t| t.trim().chars().take(MAX_QUERY_CHARS).collect::<String>()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_text_is_trimmed_and_cut() {
        assert_eq!(search_text(None), None);
        assert_eq!(search_text(Some("  ")), None);
        assert_eq!(search_text(Some(" Beef#5 ")).as_deref(), Some("Beef#5"));
        let long = "é".repeat(MAX_QUERY_CHARS + 5);
        assert_eq!(search_text(Some(&long)).unwrap().chars().count(), MAX_QUERY_CHARS);
    }

    #[test]
    fn cursors_keep_the_exact_rating() {
        let k = Key { rating: 1400.0 + 1e-10, uid: Uuid::from_bytes([7; 16]) };
        let back = Key::parse(&k.cursor()).unwrap();
        assert_eq!(back, k);
        assert_eq!(back.rating.to_bits(), k.rating.to_bits());
        assert!(Key::parse(&cursor::encode("l1", &["7ff0000000000000", &k.uid.to_string()])).is_none(), "inf");
        assert!(Key::parse(&cursor::encode("l1", &["40", &k.uid.to_string()])).is_none());
        assert!(Key::parse(&cursor::encode("l1", &["4095e00000000000", "nope"])).is_none());
        assert!(Key::parse(&cursor::encode("h1", &["4095e00000000000", &k.uid.to_string()])).is_none());
    }
}
