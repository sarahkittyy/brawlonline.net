//! Ranked sets: the clients' reports, settling a set and the rating change, and what the game
//! and launcher read back. The rules are in [`common::ranked`].
//!
//! Dolphin reports every ranked game from both sides (`POST /v1/ranked/report-game`, Slippi's
//! `reportOnlineGame`) and a set that ends early (`POST /v1/ranked/report-leave`, Slippi's
//! `reportOnlineMatchStatus` with `abandoned`). Both authenticate with the play key, as the mm
//! ticket does. After every report the set is settled: [`common::ranked::resolve`] decides it
//! and, once decided, both ratings change in the same transaction that closes the
//! `mm_matches` row, so a set is rated exactly once. Sets that wait on a grace period or go
//! silent are settled by [`sweep`], which runs in the background.
//!
//! A game only one player reported is checked against what mm saw of the set (2026-10-21): mm
//! records whether each player's game is connected to it (`ranked_presence`) and how each game
//! ended as each player's own game told it (`ranked_game_results`); Ranked games are always
//! streamed to mm for this. A game connected to mm but no longer running (frozen: no `game-alive`
//! for 30 s, `ranked_presence.stalled_since`, 2026-10-22) counts as gone for reports made after
//! it stopped. See [`common::ranked::resolve`].
//!
//! Unranked and Direct games, and rooms' games (with every player's place), are reported with
//! the same endpoint and stored the same way (for the match history, [`crate::history`]); they
//! are never settled. Unranked games move matchmaking's hidden Unranked rating
//! ([`crate::unranked`]).
//!
//! `GET /v1/ranked/result?matchId=&uid=` (Slippi's `getRankedMatchPersonalResult`) and
//! `GET /user/{uid}` (`rank`) give the rating back.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use common::ranked::{
    self, Cause, GameReport, Leave, LeaveReport, NetTrouble, Outcome, Rank, RatedSet, Seen, SeenGame, Standing,
    TierState, Timing, MAX_GAME_INDEX, MAX_SESSION_GAME_INDEX,
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use uuid::Uuid;

use common::cooldown;

use crate::error::{ApiError, ApiResult};
use crate::store;
use crate::AppState;

/// `mm_matches.mode` of a ranked set (Slippi's mode numbers).
pub const MODE_RANKED: i16 = 0;

// ---------------------------------------------------------------- store

/// The game of P+'s own ratings (`ratings.game`, mm_matches.game): every other is a mod of P+
/// that plays Ranked, by mm's id of it (`cobalt-1.34`; docs/design/pplus-mods.md §8).
pub const PPLUS: &str = "";

/// `?game=`: a game's Ranked, by mm's id (`cobalt-1.34`); P+'s without it.
#[derive(Debug, Default, serde::Deserialize)]
pub struct GameQuery {
    pub game: Option<String>,
}

/// The game a request names ([`GameQuery`]): [`PPLUS`] for none, else mm's id of a mod, checked
/// only for its form (lowercase letters, digits, `.` and `-`, at most 40): a game with no Ranked
/// has no rows, so it reads as a new player's and an empty leaderboard.
pub fn game_param(game: Option<&str>) -> ApiResult<String> {
    let game = game.unwrap_or(PPLUS).trim();
    let ok = game.len() <= 40
        && game.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    if !ok {
        return Err(ApiError::bad_request("invalid_game", "Invalid game"));
    }
    Ok(game.to_string())
}

/// A player's standing in a game's Ranked ([`PPLUS`] or a mod's id), or the default for one who
/// never played it.
pub async fn standing(pool: &PgPool, uid: Uuid, game: &str) -> sqlx::Result<Standing> {
    let row: Option<(f64, i32, f64)> = sqlx::query_as(
        "SELECT rating, sets_played, COALESCE(settled, sets_played) FROM ratings WHERE uid = $1 AND game = $2",
    )
    .bind(uid)
    .bind(game)
    .fetch_optional(pool)
    .await?;
    // (`last_set` only matters to a settle, which reads it itself.)
    Ok(row
        .map(|(rating, n, settled)| Standing { rating, sets_played: n.max(0) as u32, settled, last_set: None })
        .unwrap_or_default())
}

/// A player's rank state in a game's Ranked, or a new player's.
pub async fn tier_state(pool: &PgPool, uid: Uuid, game: &str) -> sqlx::Result<TierState> {
    let row: Option<(Option<i16>, Option<f64>)> =
        sqlx::query_as("SELECT rank, rd FROM ratings WHERE uid = $1 AND game = $2")
            .bind(uid)
            .bind(game)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(rank, rd)| stored_tier(rank, rd)).unwrap_or_default())
}

/// A player's ranked sets won and lost in a game (0-0 for a new player).
pub async fn record(pool: &PgPool, uid: Uuid, game: &str) -> sqlx::Result<(u32, u32)> {
    let row: Option<(i32, i32)> = sqlx::query_as("SELECT wins, losses FROM ratings WHERE uid = $1 AND game = $2")
        .bind(uid)
        .bind(game)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(w, l)| (w.max(0) as u32, l.max(0) as u32)).unwrap_or_default())
}

/// The highest rank the player has held in a game's Ranked, the one they first placed at included; `None` before
/// they place. Read from the rating history, so a voided set or a cutoff change corrects it too.
pub async fn peak_rank(pool: &PgPool, uid: Uuid, game: &str) -> sqlx::Result<Option<Rank>> {
    let peak: Option<i16> =
        sqlx::query_scalar("SELECT max(rank_after) FROM rating_events WHERE uid = $1 AND game = $2")
            .bind(uid)
            .bind(game)
            .fetch_one(pool)
            .await?;
    Ok(peak.and_then(Rank::from_index))
}

/// `ratings.rank` and `ratings.rd` as a [`TierState`] (a NULL rd: not filled yet, a new player's).
pub(crate) fn stored_tier(rank: Option<i16>, rd: Option<f64>) -> TierState {
    TierState { rd: rd.unwrap_or(ranked::RD_START), rank: rank.and_then(Rank::from_index) }
}

/// A rank as the API shows it: `{"tier": "gold", "division": 2}` (division null for Legendary).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RankView {
    pub tier: &'static str,
    pub division: Option<u8>,
}

impl RankView {
    pub fn of(rank: Option<Rank>) -> Option<RankView> {
        rank.map(|r| RankView { tier: r.tier().as_str(), division: r.division() })
    }
}

/// What [`recompute_tiers`] did.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Recomputed {
    /// Rating changes replayed.
    pub sets: usize,
    /// Players with a ratings row.
    pub players: usize,
    /// Players whose stored rank changed.
    pub ranks_changed: usize,
}

/// Recomputes every player's rank and RD, and every rating change's, by replaying `rating_events`
/// in order ([`ranked::replay`]), each game's on its own ([`replay_games`]). For the migration
/// that adds them (see [`backfill_tiers`]), a
/// change of the cutoffs, or a manual correction of the ratings. Holds `ratings` locked against
/// settles meanwhile.
pub async fn recompute_tiers(pool: &PgPool) -> sqlx::Result<Recomputed> {
    let mut tx = pool.begin().await?;
    sqlx::query("LOCK TABLE ratings IN SHARE ROW EXCLUSIVE MODE").execute(&mut *tx).await?;
    let done = recompute_tiers_in(&mut tx).await?;
    tx.commit().await?;
    Ok(done)
}

/// [`recompute_tiers`] inside the caller's transaction, which holds `ratings` locked against
/// settles (a void does it as its last step).
pub async fn recompute_tiers_in(tx: &mut PgConnection) -> sqlx::Result<Recomputed> {
    let (events, states) = replay_games(&rated_sets(&mut *tx).await?);

    let ids: Vec<i64> = events.iter().map(|e| e.id).collect();
    let before: Vec<Option<i16>> = events.iter().map(|e| e.rank_before.map(Rank::index)).collect();
    let after: Vec<Option<i16>> = events.iter().map(|e| e.rank_after.map(Rank::index)).collect();
    let rd: Vec<f64> = events.iter().map(|e| e.rd_after).collect();
    sqlx::query(
        "UPDATE rating_events e SET rank_before = v.b, rank_after = v.a, rd_after = v.rd
           FROM unnest($1::bigint[], $2::smallint[], $3::smallint[], $4::float8[]) AS v(id, b, a, rd)
          WHERE e.id = v.id",
    )
    .bind(&ids)
    .bind(&before)
    .bind(&after)
    .bind(&rd)
    .execute(&mut *tx)
    .await?;

    let old: Vec<(Uuid, String, Option<i16>)> =
        sqlx::query_as("SELECT uid, game, rank FROM ratings").fetch_all(&mut *tx).await?;
    let state = |uid: &Uuid, game: &String| states.get(&(*uid, game.clone())).copied().unwrap_or_default();
    let ranks_changed = old.iter().filter(|(uid, game, rank)| state(uid, game).rank.map(Rank::index) != *rank).count();
    let uids: Vec<Uuid> = old.iter().map(|(uid, _, _)| *uid).collect();
    let games: Vec<String> = old.iter().map(|(_, game, _)| game.clone()).collect();
    let ranks: Vec<Option<i16>> = old.iter().map(|(u, g, _)| state(u, g).rank.map(Rank::index)).collect();
    let rds: Vec<f64> = old.iter().map(|(u, g, _)| state(u, g).rd).collect();
    sqlx::query(
        "UPDATE ratings r SET rank = v.rank, rd = v.rd
           FROM unnest($1::uuid[], $2::text[], $3::smallint[], $4::float8[]) AS v(uid, game, rank, rd)
          WHERE r.uid = v.uid AND r.game = v.game",
    )
    .bind(&uids)
    .bind(&games)
    .bind(&ranks)
    .bind(&rds)
    .execute(&mut *tx)
    .await?;
    Ok(Recomputed { sets: events.len(), players: uids.len(), ranks_changed })
}

/// [`ranked::replay`] of each game's rating changes on their own (a player's rank in one game
/// never moves with another's sets), the states by (player, game).
pub(crate) fn replay_games(
    sets: &[(String, RatedSet)],
) -> (Vec<ranked::ReplayedSet>, HashMap<(Uuid, String), TierState>) {
    let mut by_game: std::collections::BTreeMap<&str, Vec<RatedSet>> = Default::default();
    for (game, set) in sets {
        by_game.entry(game.as_str()).or_default().push(set.clone());
    }
    let mut events = Vec::new();
    let mut states = HashMap::new();
    for (game, sets) in by_game {
        let (e, st) = ranked::replay(&sets);
        events.extend(e);
        states.extend(st.into_iter().map(|(uid, state)| ((uid, game.to_string()), state)));
    }
    (events, states)
}

/// Every stored rating change with its game, oldest first, as [`replay_games`] takes them.
pub(crate) async fn rated_sets(conn: &mut PgConnection) -> sqlx::Result<Vec<(String, RatedSet)>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, Uuid, String, Option<Uuid>, f64, f64, f64, i32, String)> = sqlx::query_as(
        "SELECT id, uid, match_id, opponent, rating_before, rating_after, opponent_rating, sets_before, game
           FROM rating_events ORDER BY created_at, id",
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, uid, match_id, opponent, rating_before, rating_after, opponent_rating, n, game)| {
            (
                game,
                RatedSet {
                    id,
                    uid,
                    match_id,
                    opponent,
                    rating_before,
                    rating_after,
                    opponent_rating,
                    sets_before: n.max(0) as u32,
                },
            )
        })
        .collect())
}

/// Fills ranks and RDs after the migration that adds them (any still NULL), and recomputes them
/// when a stored rank is not what replaying the rating history under today's rules gives (the
/// placement rule changed on 2026-10-16, the demotion buffer the same day), so a rule change
/// applies itself on deploy. Run after migrating, before serving.
pub async fn backfill_tiers(pool: &PgPool) -> sqlx::Result<Option<Recomputed>> {
    let mut conn = pool.acquire().await?;
    let (events, states) = replay_games(&rated_sets(&mut conn).await?);
    #[allow(clippy::type_complexity)]
    let stored_events: Vec<(i64, Option<i16>, Option<i16>, Option<f64>)> =
        sqlx::query_as("SELECT id, rank_before, rank_after, rd_after FROM rating_events").fetch_all(&mut *conn).await?;
    let stored_ratings: Vec<(Uuid, String, Option<i16>, Option<f64>)> =
        sqlx::query_as("SELECT uid, game, rank, rd FROM ratings").fetch_all(&mut *conn).await?;
    drop(conn);
    let replayed: HashMap<i64, (Option<i16>, Option<i16>)> =
        events.iter().map(|e| (e.id, (e.rank_before.map(Rank::index), e.rank_after.map(Rank::index)))).collect();
    let events_differ = stored_events.iter().any(|(id, before, after, rd)| {
        rd.is_none() || replayed.get(id).is_some_and(|&ranks| ranks != (*before, *after))
    });
    let ratings_differ = stored_ratings.iter().any(|(uid, game, rank, rd)| {
        rd.is_none() || states.get(&(*uid, game.clone())).copied().unwrap_or_default().rank.map(Rank::index) != *rank
    });
    if !events_differ && !ratings_differ {
        return Ok(None);
    }
    let done = recompute_tiers(pool).await?;
    tracing::info!(
        sets = done.sets,
        players = done.players,
        ranks_changed = done.ranks_changed,
        "ranked tiers filled from the rating history"
    );
    Ok(Some(done))
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct MatchRow {
    mode: i16,
    players: Vec<Uuid>,
    created_at: DateTime<Utc>,
    status: String,
    winner: Option<Uuid>,
    end_reason: Option<String>,
    /// The build of the game it was played on: empty for P+ (`migrations/0054_match_game.sql`).
    game: String,
    /// The Ranked ladder it counts on: the game's, or an older release's (`migrations/0059_match_ladder.sql`;
    /// empty: the game's).
    ladder: String,
}

async fn match_row(pool: &PgPool, match_id: &str) -> sqlx::Result<Option<MatchRow>> {
    sqlx::query_as(
        "SELECT mode, players, created_at, status, winner, end_reason, game, ladder FROM mm_matches WHERE match_id = $1",
    )
    .bind(match_id)
    .fetch_optional(pool)
    .await
}

async fn reports(
    tx: &mut Transaction<'_, Postgres>,
    match_id: &str,
) -> sqlx::Result<(Vec<GameReport>, Vec<LeaveReport>)> {
    let games: Vec<(i32, Uuid, Option<Uuid>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT game_index, reporter, winner, created_at FROM game_reports WHERE match_id = $1 ORDER BY game_index",
    )
    .bind(match_id)
    .fetch_all(&mut **tx)
    .await?;
    #[allow(clippy::type_complexity)]
    let leaves: Vec<(Uuid, String, DateTime<Utc>, bool, Option<bool>, Option<String>)> = sqlx::query_as(
        "SELECT reporter, kind, created_at, before_stage_select, early, cause FROM leave_reports WHERE match_id = $1",
    )
    .bind(match_id)
    .fetch_all(&mut **tx)
    .await?;
    Ok((
        games
            .into_iter()
            .map(|(g, reporter, winner, at)| GameReport { game_index: g.max(0) as u32, reporter, winner, at })
            .collect(),
        leaves
            .into_iter()
            .filter_map(|(reporter, kind, at, before_stage_select, early, cause)| {
                Some(LeaveReport {
                    reporter,
                    kind: Leave::parse(&kind)?,
                    at,
                    before_stage_select,
                    early,
                    cause: cause.as_deref().and_then(Cause::parse),
                })
            })
            .collect(),
    ))
}

/// What mm saw of a set ([`Seen`]): its players' presence and their games' word on each game.
async fn seen(tx: &mut Transaction<'_, Postgres>, match_id: &str) -> sqlx::Result<Seen> {
    let presence: Vec<(Uuid, bool, Option<DateTime<Utc>>)> =
        sqlx::query_as("SELECT uid, online, stalled_since FROM ranked_presence WHERE match_id = $1")
            .bind(match_id)
            .fetch_all(&mut **tx)
            .await?;
    let games: Vec<(i32, Uuid, Option<Uuid>)> =
        sqlx::query_as("SELECT game_index, uid, winner FROM ranked_game_results WHERE match_id = $1")
            .bind(match_id)
            .fetch_all(&mut **tx)
            .await?;
    let trouble: Vec<(Uuid, DateTime<Utc>, DateTime<Utc>, bool)> =
        sqlx::query_as("SELECT uid, started_at, ended_at, kind = 'silence' FROM ranked_net_events WHERE match_id = $1")
            .bind(match_id)
            .fetch_all(&mut **tx)
            .await?;
    Ok(Seen {
        online: presence.iter().map(|(u, on, _)| (*u, *on)).collect(),
        stalled: presence.iter().filter_map(|(u, _, since)| Some((*u, (*since)?))).collect(),
        games: games
            .into_iter()
            .map(|(g, player, winner)| SeenGame { game_index: g.max(0) as u32, player, winner })
            .collect(),
        trouble: trouble
            .into_iter()
            .map(|(player, from, to, silence)| NetTrouble { player, from, to, silence })
            .collect(),
    })
}

/// The rating change of one player in one set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingChange {
    pub before: f64,
    pub after: f64,
    pub change: f64,
    /// Rated sets after this one (Slippi's `ratingUpdateCount`).
    pub sets_played: u32,
    /// The rank after this set (null while placing): the badge the game shows beside the rating
    /// (bug report #884), as `/user/{uid}`'s `rank.tier`.
    pub rank: Option<RankView>,
}

/// Settles a ranked set if its reports decide it: closes the `mm_matches` row and applies the
/// rating changes, all in one transaction under the row's lock. Returns the outcome (still
/// `InProgress` if undecided), or `None` for a set that was already closed or is not ranked.
pub async fn settle(
    pool: &PgPool,
    match_id: &str,
    now: DateTime<Utc>,
    timing: Timing,
) -> sqlx::Result<Option<Outcome>> {
    let mut tx = pool.begin().await?;
    let row: Option<MatchRow> = sqlx::query_as(
        "SELECT mode, players, created_at, status, winner, end_reason, game, ladder FROM mm_matches WHERE match_id = $1 FOR UPDATE",
    )
    .bind(match_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(row) = row else { return Ok(None) };
    if row.mode != MODE_RANKED || row.status != "ASSIGNED" {
        return Ok(None);
    }
    let Ok(players) = <[Uuid; 2]>::try_from(row.players.clone()) else {
        tracing::error!(match_id, "ranked match without exactly two players");
        return Ok(None);
    };
    let (games, leaves) = reports(&mut tx, match_id).await?;
    let seen = seen(&mut tx, match_id).await?;
    let outcome = ranked::resolve(players, row.created_at, &games, &leaves, &seen, now, timing);
    if matches!(outcome, Outcome::InProgress { .. }) {
        tx.commit().await?;
        return Ok(Some(outcome));
    }

    let scores = ranked::scores(players, &outcome);
    if scores.iter().any(Option::is_some) {
        // The set's game: its own ratings (P+'s are ''), on its ladder (a new release of a mod carries on its
        // older release's). Rows for first-timers, then both rows locked in uid order (no deadlock between two
        // sets that share a player).
        let game = if row.ladder.is_empty() { row.game.as_str() } else { row.ladder.as_str() };
        let mut sorted = players;
        sorted.sort();
        sqlx::query(
            "INSERT INTO ratings (uid, game, rating, rd) SELECT u, $4, $2, $3 FROM unnest($1::uuid[]) AS u
             ON CONFLICT (uid, game) DO NOTHING",
        )
        .bind(&sorted[..])
        .bind(ranked::DEFAULT_RATING)
        .bind(ranked::RD_START)
        .bind(game)
        .execute(&mut *tx)
        .await?;
        #[allow(clippy::type_complexity)]
        let rows: Vec<(Uuid, f64, i32, f64, Option<DateTime<Utc>>, Option<i16>, Option<f64>)> = sqlx::query_as(
            "SELECT uid, rating, sets_played, COALESCE(settled, sets_played),
                    (SELECT max(e.created_at) FROM rating_events e WHERE e.uid = ratings.uid AND e.game = ratings.game),
                    rank, rd
               FROM ratings WHERE uid = ANY($1) AND game = $2 ORDER BY uid FOR UPDATE",
        )
        .bind(&sorted[..])
        .bind(game)
        .fetch_all(&mut *tx)
        .await?;
        let before: HashMap<Uuid, (Standing, TierState)> = rows
            .into_iter()
            .map(|(u, rating, n, settled, last_set, rank, rd)| {
                (u, (Standing { rating, sets_played: n.max(0) as u32, settled, last_set }, stored_tier(rank, rd)))
            })
            .collect();
        let st = players.map(|p| before.get(&p).copied().unwrap_or_default());
        for i in 0..2 {
            let Some(score) = scores[i] else { continue };
            let ((me, my_tier), (opp, opp_tier)) = (st[i], st[1 - i]);
            // Both players' evidence at this set (`ranked::set_weight` per set, less after time
            // away): K follows the player's, and the result counts by the opponent's.
            let (mine, theirs) = (me.settled_at(now), opp.settled_at(now));
            let k = ranked::k_for(mine);
            let after = ranked::updated(me.rating, mine, opp.rating, theirs, score);
            let settled = mine + ranked::set_weight(me.rating, opp.rating, theirs);
            // Both players' rank states move on from the states before the set (the opponent's RD
            // as it was), as `ranked::replay` does.
            let tier = my_tier.after_set(me.sets_played, me.rating, after, (opp.rating, opp_tier.rd));
            sqlx::query(
                "UPDATE ratings SET rating = $2, sets_played = sets_played + 1,
                        wins = wins + $3, losses = losses + $4, updated_at = $5, rank = $6, rd = $7,
                        settled = $9
                  WHERE uid = $1 AND game = $8",
            )
            .bind(players[i])
            .bind(after)
            .bind(i32::from(score > 0.5))
            .bind(i32::from(score < 0.5))
            .bind(now)
            .bind(tier.rank.map(Rank::index))
            .bind(tier.rd)
            .bind(game)
            .bind(settled)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO rating_events (uid, match_id, opponent, score, rating_before, rating_after,
                                            opponent_rating, k, sets_before, created_at,
                                            rank_before, rank_after, rd_after, game, settled_before)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
            )
            .bind(players[i])
            .bind(match_id)
            .bind(players[1 - i])
            .bind(score)
            .bind(me.rating)
            .bind(after)
            .bind(opp.rating)
            .bind(k)
            .bind(me.sets_played as i32)
            .bind(now)
            .bind(my_tier.rank.map(Rank::index))
            .bind(tier.rank.map(Rank::index))
            .bind(tier.rd)
            .bind(game)
            .bind(mine)
            .execute(&mut *tx)
            .await?;
        }
    }
    let (winner, reason) = match &outcome {
        Outcome::Complete { winner, .. } => (Some(*winner), None),
        Outcome::Abandoned { leaver, other, fault: None, .. } => (Some(*other), Some(format!("abandoned by {leaver}"))),
        Outcome::Abandoned { leaver, other, fault: Some(f), .. } => {
            (Some(*other), Some(format!("abandoned by {leaver}: {}", f.as_str())))
        }
        Outcome::Void { reason, .. } => (None, Some(reason.clone())),
        Outcome::InProgress { .. } => unreachable!(),
    };
    let fault = outcome.fault();
    sqlx::query(
        "UPDATE mm_matches SET status = $2, winner = $3, ended_at = $4, end_reason = $5, fault = $6 WHERE match_id = $1",
    )
    .bind(match_id)
    .bind(outcome.status())
    .bind(winner)
    .bind(now)
    .bind(&reason)
    .bind(fault)
    .execute(&mut *tx)
    .await?;
    if reason.as_deref() == Some(ranked::DESYNCED) {
        desync_cooldowns(&mut tx, match_id, players, now).await?;
    }
    tx.commit().await?;
    tracing::info!(match_id, status = outcome.status(), wins = ?outcome.wins(), reason = ?reason, fault = ?fault, "ranked set settled");
    Ok(Some(outcome))
}

/// A set cancelled for its desyncs ([`ranked::DESYNCED`], this one included): each of its players
/// whose sets were cancelled so against [`ranked::DESYNC_OPPONENTS`] different opponents in
/// [`ranked::DESYNC_WINDOW`] gets a [`ranked::DESYNC_COOLDOWN`] Ranked cooldown, with the launcher's
/// popup asking for a bug report (Sarah's board, card 1012, 2026-11-29). Not a second one while
/// one for desyncs is still running.
async fn desync_cooldowns(
    tx: &mut Transaction<'_, Postgres>,
    match_id: &str,
    players: [Uuid; 2],
    now: DateTime<Utc>,
) -> sqlx::Result<()> {
    for p in players {
        let opponents: i64 = sqlx::query_scalar(
            "SELECT count(DISTINCT o) FROM mm_matches m CROSS JOIN LATERAL unnest(m.players) AS o
              WHERE m.mode = $1 AND m.status = 'TERMINATED' AND m.end_reason = $2 AND $3 = ANY(m.players)
                AND o <> $3 AND m.ended_at > $4",
        )
        .bind(MODE_RANKED)
        .bind(ranked::DESYNCED)
        .bind(p)
        .bind(now - ranked::DESYNC_WINDOW)
        .fetch_one(&mut **tx)
        .await?;
        if opponents < ranked::DESYNC_OPPONENTS {
            continue;
        }
        let running: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM cooldowns WHERE uid = $1 AND scope = $2 AND reason = $3 AND ends_at > $4)",
        )
        .bind(p)
        .bind(cooldown::SCOPE_RANKED)
        .bind(cooldown::REASON_DESYNC)
        .bind(now)
        .fetch_one(&mut **tx)
        .await?;
        if running {
            continue;
        }
        let note = format!("desynced against {opponents} opponents in 24 h, the last in {match_id}");
        let id = cooldown::add(
            &mut **tx,
            p,
            cooldown::SCOPE_RANKED,
            cooldown::REASON_DESYNC,
            &note,
            now,
            ranked::DESYNC_COOLDOWN,
            "server",
            true,
        )
        .await?;
        tracing::info!(match_id, uid = %p, opponents, cooldown = id, "ranked cooldown for desyncs");
    }
    Ok(())
}

/// Tells both players' launchers that a set changed their ratings (`rating`), so Home's rank card
/// reads them again at once, not only at the next start or with its refresh button (bug report #884).
/// A set that is still on, or void, changed nothing.
pub fn tell_rated(social: &crate::social::SocialHub, outcome: &Outcome) {
    let players = match outcome {
        Outcome::Complete { winner, loser, .. } => [winner, loser],
        Outcome::Abandoned { leaver, other, .. } => [leaver, other],
        Outcome::InProgress { .. } | Outcome::Void { .. } => return,
    };
    for p in players {
        social.notify(&p.to_string(), serde_json::json!({"type": "rating"}).to_string());
    }
}

/// Settles every open ranked set whose waits have run out. Returns how many it closed.
pub async fn sweep(pool: &PgPool, now: DateTime<Utc>, timing: Timing) -> sqlx::Result<usize> {
    sweep_telling(pool, None, now, timing).await
}

/// [`sweep`], telling the players of each set it rates ([`tell_rated`]).
async fn sweep_telling(
    pool: &PgPool,
    social: Option<&crate::social::SocialHub>,
    now: DateTime<Utc>,
    timing: Timing,
) -> sqlx::Result<usize> {
    let open: Vec<String> = sqlx::query_scalar(
        "SELECT match_id FROM mm_matches WHERE mode = $1 AND status = 'ASSIGNED' ORDER BY created_at",
    )
    .bind(MODE_RANKED)
    .fetch_all(pool)
    .await?;
    let mut closed = 0;
    for id in open {
        let Some(outcome) = settle(pool, &id, now, timing).await? else { continue };
        if !matches!(outcome, Outcome::InProgress { .. }) {
            closed += 1;
        }
        if let Some(social) = social {
            tell_rated(social, &outcome);
        }
    }
    Ok(closed)
}

/// Runs [`sweep`] every `every` until the process ends.
pub async fn sweeper(
    pool: PgPool,
    social: std::sync::Arc<crate::social::SocialHub>,
    timing: Timing,
    every: std::time::Duration,
) {
    let mut tick = tokio::time::interval(every.max(std::time::Duration::from_secs(1)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if let Err(e) = sweep_telling(&pool, Some(&social), Utc::now(), timing).await {
            tracing::error!("ranked sweep failed: {e}");
        }
    }
}

// ---------------------------------------------------------------- API

/// A set as the game and launcher see it, for one player.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetState {
    pub match_id: String,
    /// `ASSIGNED` while undecided, then `COMPLETE`, `ABANDONED`, `TERMINATED`, `ERROR` or
    /// `ORPHANED` (Slippi's set states).
    pub status: String,
    pub players: Vec<Uuid>,
    /// Games won, in the order of `players`.
    pub wins: Vec<u32>,
    pub winner: Option<Uuid>,
    pub reason: Option<String>,
    /// The asking player's rating change, once the set changed it.
    pub rating: Option<RatingChange>,
}

async fn set_state(pool: &PgPool, match_id: &str, uid: Uuid, timing: Timing) -> ApiResult<SetState> {
    let row = match_row(pool, match_id).await?.ok_or_else(ApiError::not_found)?;
    if row.mode != MODE_RANKED {
        return Err(ApiError::not_found());
    }
    // Wins from the reports as they stand (the same rules that settled it).
    let mut tx = pool.begin().await?;
    let (games, leaves) = reports(&mut tx, match_id).await?;
    let seen = seen(&mut tx, match_id).await?;
    tx.commit().await?;
    let wins = match <[Uuid; 2]>::try_from(row.players.clone()) {
        Ok(p) => ranked::resolve(p, row.created_at, &games, &leaves, &seen, Utc::now(), timing).wins().to_vec(),
        Err(_) => vec![0; row.players.len()],
    };
    let event: Option<(f64, f64, i32, Option<i16>)> = sqlx::query_as(
        "SELECT rating_before, rating_after, sets_before, rank_after FROM rating_events WHERE match_id = $1 AND uid = $2",
    )
    .bind(match_id)
    .bind(uid)
    .fetch_optional(pool)
    .await?;
    Ok(SetState {
        match_id: match_id.to_string(),
        status: row.status,
        players: row.players,
        wins,
        winner: row.winner,
        reason: row.end_reason,
        rating: event.map(|(before, after, n, rank)| RatingChange {
            before,
            after,
            change: after - before,
            sets_played: n.max(0) as u32 + 1,
            rank: RankView::of(rank.and_then(Rank::from_index)),
        }),
    })
}

/// The play key check of the report endpoints: the account exists, the key is its current one,
/// and it is not banned.
pub(crate) async fn reporter(state: &AppState, uid: &str, play_key: &str) -> ApiResult<Uuid> {
    let uid = Uuid::parse_str(uid.trim()).map_err(|_| ApiError::unauthorized())?;
    let user = store::user_by_uid(&state.pool, uid).await?.ok_or_else(ApiError::unauthorized)?;
    if play_key.is_empty() || play_key.len() > 128 || !state.secret.verify(uid, user.play_key_version, play_key) {
        return Err(ApiError::unauthorized());
    }
    if user.is_banned() {
        return Err(ApiError::forbidden("banned", "This account is banned"));
    }
    Ok(uid)
}

/// The ranked set `match_id` with `uid` as one of its players.
async fn players_match(pool: &PgPool, match_id: &str, uid: Uuid) -> ApiResult<MatchRow> {
    let row = match_row(pool, match_id).await?.ok_or_else(ApiError::not_found)?;
    if row.mode != MODE_RANKED || !row.players.contains(&uid) {
        return Err(ApiError::not_found());
    }
    Ok(row)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportGameReq {
    pub uid: String,
    pub play_key: String,
    pub match_id: String,
    /// 1-based, counting drawn games.
    pub game_index: u32,
    /// The winner's uid; null for a draw.
    pub winner: Option<String>,
    #[serde(default)]
    pub stage_id: Option<i32>,
    #[serde(default)]
    pub duration_frames: Option<i32>,
    /// Per player: `{uid, characterId, stocksRemaining, damage}`, and in a room's game also
    /// `{port, team, place}` (or `{uid, port, left: true}` for a player who left). Kept for
    /// review; the history reads a room game's places from it.
    #[serde(default)]
    pub players: serde_json::Value,
    /// The engine that ran the reporter's game and its version (`common::client_engine`; absent
    /// from builds before the field: our Dolphin).
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub engine_version: String,
}

/// `reportOnlineGame`. For a ranked game the set is settled after the report. Unranked, Direct
/// and room games are stored the same way and never settled (an Unranked game's first report
/// moves the hidden Unranked rating, [`crate::unranked::rate_game`]): the answer is the match's state with
/// status `ASSIGNED` and the wins counted from the reports ([`ranked::count_wins`], by winner).
/// Idempotent: the same report again is accepted; a different winner for a game already
/// reported is refused.
pub async fn report_game(State(state): State<AppState>, Json(req): Json<ReportGameReq>) -> ApiResult<Json<SetState>> {
    let uid = reporter(&state, &req.uid, &req.play_key).await?;
    let row = match_row(&state.pool, &req.match_id).await?.ok_or_else(ApiError::not_found)?;
    if !row.players.contains(&uid) {
        return Err(ApiError::not_found());
    }
    let is_ranked = row.mode == MODE_RANKED;
    let max_game = if is_ranked { MAX_GAME_INDEX } else { MAX_SESSION_GAME_INDEX };
    if !(1..=max_game).contains(&req.game_index) {
        return Err(ApiError::bad_request("invalid_game_index", "Invalid game index"));
    }
    let winner = match req.winner.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        None => None,
        Some(w) => match Uuid::parse_str(w) {
            Ok(w) if row.players.contains(&w) => Some(w),
            _ => return Err(ApiError::bad_request("invalid_winner", "The winner is not a player of this set")),
        },
    };
    let detail = serde_json::json!({ "players": req.players });
    let engine = common::client_engine::name(&req.engine);
    let engine_version = common::client_engine::version(&req.engine_version);
    let inserted = sqlx::query(
        "INSERT INTO game_reports (match_id, game_index, reporter, winner, stage_id, duration_frames, detail, created_at,
                                   engine, engine_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) ON CONFLICT DO NOTHING",
    )
    .bind(&req.match_id)
    .bind(req.game_index as i32)
    .bind(uid)
    .bind(winner)
    .bind(req.stage_id)
    .bind(req.duration_frames)
    .bind(&detail)
    .bind(Utc::now())
    .bind(&engine)
    .bind(&engine_version)
    .execute(&state.pool)
    .await?
    .rows_affected();
    if inserted == 0 {
        let earlier: Option<Uuid> = sqlx::query_scalar(
            "SELECT winner FROM game_reports WHERE match_id = $1 AND game_index = $2 AND reporter = $3",
        )
        .bind(&req.match_id)
        .bind(req.game_index as i32)
        .bind(uid)
        .fetch_one(&state.pool)
        .await?;
        if earlier != winner {
            return Err(ApiError::conflict("already_reported", "This game was already reported with another winner"));
        }
    } else {
        let engine = common::client_engine::label(&engine, &engine_version);
        tracing::info!(match_id = %req.match_id, mode = row.mode, game = req.game_index, %uid, winner = ?winner, %engine, "game reported");
    }
    if !is_ranked {
        // (Unranked's hidden rating is P+'s: a mod's games, other characters and stages, leave it.)
        if let (crate::unranked::MODE_UNRANKED, Some(w), &[a, b], true) =
            (row.mode, winner, &row.players[..], row.game.is_empty())
        {
            let loser = if w == a { b } else { a };
            let rated =
                crate::unranked::rate_game(&state.pool, &req.match_id, req.game_index as i32, w, loser, Utc::now());
            if let Err(e) = rated.await {
                // Matchmaking's hidden rating only: the report itself stands.
                tracing::warn!(match_id = %req.match_id, game = req.game_index, error = %e, "unranked rating not updated");
            }
        }
        // (2v2's hidden rating, `twos_ratings`, has no game: P+'s only, as Unranked's; games-review.md §11.)
        if let (crate::twos::MODE_TWOS, Some(w), true) = (row.mode, winner, row.game.is_empty()) {
            let rated =
                crate::twos::rate_game(&state.pool, &req.match_id, req.game_index as i32, &req.players, w, Utc::now());
            match rated.await {
                Ok(true) => {}
                Ok(false) => {
                    tracing::info!(match_id = %req.match_id, game = req.game_index, "2v2 game not rated: not 2 on 2")
                }
                // The 2v2 hidden rating only: the report itself stands.
                Err(e) => {
                    tracing::warn!(match_id = %req.match_id, game = req.game_index, error = %e, "2v2 rating not updated")
                }
            }
        }
        return Ok(Json(session_state(&state.pool, &req.match_id, row).await?));
    }
    let timing = state.cfg.ranked_timing();
    if let Some(outcome) = settle(&state.pool, &req.match_id, Utc::now(), timing).await? {
        tell_rated(&state.social, &outcome);
    }
    Ok(Json(set_state(&state.pool, &req.match_id, uid, timing).await?))
}

/// The state of an Unranked, Direct or room match: never settled or rated.
async fn session_state(pool: &PgPool, match_id: &str, row: MatchRow) -> ApiResult<SetState> {
    let mut tx = pool.begin().await?;
    let (games, _) = reports(&mut tx, match_id).await?;
    tx.commit().await?;
    Ok(SetState {
        match_id: match_id.to_string(),
        status: "ASSIGNED".into(),
        wins: ranked::count_wins(&row.players, &games),
        players: row.players,
        winner: None,
        reason: None,
        rating: None,
    })
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportLeaveReq {
    pub uid: String,
    pub play_key: String,
    pub match_id: String,
    /// `left` (this player left the set), `opponent_left` (the opponent disconnected),
    /// `match_quality` (the game was aborted for its match quality: the set is void) or
    /// `ping_declined` (the set ended in its ping check before game 1: void).
    pub kind: String,
    /// With `left`: this player's game had not been sent to the set's stage select yet (a search
    /// cancelled as the match was made). With no game played the set is not rated.
    #[serde(default)]
    pub before_stage_select: bool,
    /// With `opponent_left` and `match_quality`: it came in the first seconds of the set's first
    /// game or before it, or after a first game that was poor from its start (nobody loses the set
    /// for it). Missing: an older game, taken as early.
    #[serde(default)]
    pub early: Option<bool>,
    /// With `match_quality`: what the game says made it poor, `self` (its own PC missed its frame
    /// schedule), `peer` (the other PC said it did) or `link`. Anything else is dropped.
    #[serde(default)]
    pub cause: Option<String>,
    /// As [`ReportGameReq::engine`].
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub engine_version: String,
}

/// `reportOnlineMatchStatus(abandoned)`: the set ended before it was decided.
pub async fn report_leave(State(state): State<AppState>, Json(req): Json<ReportLeaveReq>) -> ApiResult<Json<SetState>> {
    let uid = reporter(&state, &req.uid, &req.play_key).await?;
    players_match(&state.pool, &req.match_id, uid).await?;
    let kind = Leave::parse(&req.kind).ok_or_else(|| ApiError::bad_request("invalid_kind", "Unknown leave kind"))?;
    let before_stage_select = req.before_stage_select && kind == Leave::Left;
    let early = req.early.filter(|_| matches!(kind, Leave::OpponentLeft | Leave::MatchQuality));
    let cause = req.cause.as_deref().and_then(Cause::parse).filter(|_| kind == Leave::MatchQuality);
    let engine = common::client_engine::name(&req.engine);
    let engine_version = common::client_engine::version(&req.engine_version);
    sqlx::query(
        "INSERT INTO leave_reports (match_id, reporter, kind, created_at, before_stage_select, early, cause,
                                    engine, engine_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT DO NOTHING",
    )
    .bind(&req.match_id)
    .bind(uid)
    .bind(kind.as_str())
    .bind(Utc::now())
    .bind(before_stage_select)
    .bind(early)
    .bind(cause.map(Cause::as_str))
    .bind(&engine)
    .bind(&engine_version)
    .execute(&state.pool)
    .await?;
    let engine = common::client_engine::label(&engine, &engine_version);
    tracing::info!(
        match_id = %req.match_id, %uid, kind = kind.as_str(), before_stage_select, ?early, cause = cause.map(Cause::as_str),
        %engine, "ranked leave reported"
    );
    let timing = state.cfg.ranked_timing();
    let outcome = settle(&state.pool, &req.match_id, Utc::now(), timing).await?;
    if let Some(o) = &outcome {
        tell_rated(&state.social, o);
    }
    // A set cancelled for its desyncs may have started a player's cooldown: their launchers read
    // its notice again (`account`, as after a rename: `/v1/me` and `/v1/me/cooldown`).
    if let Some(Outcome::Void { reason, .. }) = &outcome {
        if reason == ranked::DESYNCED {
            if let Some(row) = match_row(&state.pool, &req.match_id).await? {
                for p in row.players {
                    state.social.notify(&p.to_string(), serde_json::json!({"type": "account"}).to_string());
                }
            }
        }
    }
    Ok(Json(set_state(&state.pool, &req.match_id, uid, timing).await?))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultQuery {
    pub match_id: String,
    pub uid: String,
}

/// `getRankedMatchPersonalResult`: a set's state and the player's rating change. Public, like
/// the ratings themselves.
pub async fn result(State(state): State<AppState>, Query(q): Query<ResultQuery>) -> ApiResult<Json<SetState>> {
    let uid = Uuid::parse_str(q.uid.trim()).map_err(|_| ApiError::not_found())?;
    players_match(&state.pool, &q.match_id, uid).await?;
    Ok(Json(set_state(&state.pool, &q.match_id, uid, state.cfg.ranked_timing()).await?))
}
