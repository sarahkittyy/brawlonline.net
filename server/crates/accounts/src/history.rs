//! A player's match history (`GET /v1/me/matches`): their Ranked, Unranked and Direct matches and
//! their rooms' games (1v1, free-for-all, teams), newest first, with the score from the game
//! reports and, for ranked sets, the rating change.
//!
//! mm records every match it makes (`mm_matches`), including the many that never start (a
//! failed P2P connect requeues with a new match). The history shows a match once something
//! was played or decided in it: it has a game report, or it is a ranked set that was settled
//! and either changed a rating or has a leave report (an abandoned set with no game). A ranked
//! set that went silent without any report (`ORPHANED`, nobody rated) is left out.
//!
//! A room's game (mode 3, `migrations/0007_room_matches.sql`) is reported by every player's game
//! with each player's place (1 = first, shared by a tie and by a team). The places count when
//! more than half of the players' reports of that game agree on them ([`room_places`]).
//!
//! Keyset pagination on (`created_at`, `match_id`), newest first; the cursor is the last row's.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, Utc};
use common::ranked::{self, GameReport, Leave, LeaveReport, Timing, HIGH_PING_NOT_PLAYED, LEFT_BEFORE_STAGE_SELECT};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::{current_user, limit};
use crate::cursor;
use crate::error::{ApiError, ApiResult};
use crate::ranked::MODE_RANKED;
use crate::tournaments::played::{self, PlayedSet};
use crate::twos::MODE_TWOS;
use crate::AppState;

pub const DEFAULT_LIMIT: u32 = 20;
pub const MAX_LIMIT: u32 = 50;

/// `mm_matches.mode` of a room's game (Slippi's Teams, the room ticket's mode).
pub const MODE_ROOM: i16 = 3;

/// The `mode` query parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeFilter {
    All,
    Ranked,
    /// Unranked and Direct.
    Unranked,
    /// Rooms' games, but a tournament's sets.
    Rooms,
    /// Tournaments' sets (docs/design/tournaments.md §10.2).
    Tournaments,
    /// 2v2 matches (docs/design/2v2.md).
    Twos,
}

impl ModeFilter {
    pub fn parse(s: Option<&str>) -> Option<ModeFilter> {
        match s.map(str::trim).unwrap_or("") {
            "" | "all" => Some(ModeFilter::All),
            "ranked" => Some(ModeFilter::Ranked),
            "unranked" => Some(ModeFilter::Unranked),
            "rooms" => Some(ModeFilter::Rooms),
            "tournaments" => Some(ModeFilter::Tournaments),
            "twos" => Some(ModeFilter::Twos),
            _ => None,
        }
    }

    fn sql(self) -> &'static str {
        match self {
            ModeFilter::All => "",
            ModeFilter::Ranked => " AND m.mode = 0",
            ModeFilter::Unranked => " AND m.mode IN (1, 2)",
            ModeFilter::Rooms => " AND m.mode = 3 AND m.tournament IS NULL",
            ModeFilter::Tournaments => " AND m.mode = 3 AND m.tournament IS NOT NULL",
            ModeFilter::Twos => " AND m.mode = 5",
        }
    }
}

/// `mm_matches.mode` as the API names it (Slippi's mode numbers: 0 Ranked, 1 Unranked,
/// 2 Direct, 3 a room's game).
pub fn mode_name(mode: i16) -> &'static str {
    match mode {
        0 => "ranked",
        2 => "direct",
        MODE_ROOM => "room",
        MODE_TWOS => "twos",
        _ => "unranked",
    }
}

/// One player's report of one room game: each player's place (1 = first).
#[derive(Debug, Clone, PartialEq)]
pub struct PlaceReport {
    pub game_index: u32,
    pub reporter: Uuid,
    pub places: BTreeMap<Uuid, u32>,
}

impl PlaceReport {
    /// The places in a report's `players` (`[{uid, place, ...}]`): entries whose uid is one of
    /// `players` and whose place is 1-4. A player who left the game has none.
    pub fn parse(game_index: u32, reporter: Uuid, detail_players: &serde_json::Value, players: &[Uuid]) -> PlaceReport {
        let places = detail_players
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let uid = Uuid::parse_str(p.get("uid")?.as_str()?).ok().filter(|u| players.contains(u))?;
                let place = p.get("place")?.as_u64().filter(|n| (1..=4).contains(n))?;
                Some((uid, place as u32))
            })
            .collect();
        PlaceReport { game_index, reporter, places }
    }
}

/// The places of each game of a room's match, by game index: what more than half of the players'
/// reports of that game say. Reports from anyone but the players, and reports with no places,
/// count for nothing; a game whose reports split evenly has no places.
pub fn room_places(players: &[Uuid], reports: &[PlaceReport]) -> BTreeMap<u32, BTreeMap<Uuid, u32>> {
    let mut by_game: BTreeMap<u32, Vec<&BTreeMap<Uuid, u32>>> = BTreeMap::new();
    for r in reports.iter().filter(|r| players.contains(&r.reporter) && !r.places.is_empty()) {
        by_game.entry(r.game_index).or_default().push(&r.places);
    }
    by_game
        .into_iter()
        .filter_map(|(game, all)| {
            let agreed = all.iter().find(|p| all.iter().filter(|q| q == p).count() * 2 > all.len())?;
            Some((game, (*agreed).clone()))
        })
        .collect()
}

/// Games won per player of a room's match (in the order of `players`): a first place in a game
/// where someone placed lower (a draw, everyone first, counts for nobody, as in a 1v1).
pub fn room_wins(players: &[Uuid], games: &BTreeMap<u32, BTreeMap<Uuid, u32>>) -> Vec<u32> {
    players
        .iter()
        .map(|p| games.values().filter(|g| g.get(p) == Some(&1) && g.values().any(|place| *place > 1)).count() as u32)
        .collect()
}

/// Games won per player, in the order of `players`: [`ranked::resolve`]'s count for a ranked
/// set (the rules that settle it, without what mm saw: a lone report counts after the grace
/// period here, or at once when the other player's game said it left: `leaves`),
/// [`ranked::count_wins`] for the other modes.
pub fn wins(
    mode: i16,
    players: &[Uuid],
    created: DateTime<Utc>,
    games: &[GameReport],
    leaves: &[LeaveReport],
    now: DateTime<Utc>,
    timing: Timing,
) -> Vec<u32> {
    if mode == MODE_RANKED {
        if let Ok(p) = <[Uuid; 2]>::try_from(players) {
            return ranked::resolve(p, created, games, leaves, &Default::default(), now, timing).wins().to_vec();
        }
    }
    ranked::count_wins(players, games)
}

/// A 2v2 match's wins (`players` order) and its rated games, from each game's winning team and
/// players (`twos_rated_games`): a player wins the games their team won, except one who left with
/// stocks left (their loss whatever the team did, docs/design/2v2.md).
pub fn twos_wins(players: &[Uuid], games: &[(i16, serde_json::Value)]) -> (Vec<u32>, u32) {
    let mut wins = vec![0u32; players.len()];
    let mut count = 0;
    for (winner_team, seats) in games {
        let Some(seats) = seats.as_array() else { continue };
        count += 1;
        for seat in seats {
            let uid = seat.get("uid").and_then(|u| u.as_str()).and_then(|u| Uuid::parse_str(u).ok());
            let team = seat.get("team").and_then(serde_json::Value::as_i64);
            let left = seat.get("left").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let eliminated = seat.get("eliminated").and_then(serde_json::Value::as_bool).unwrap_or(false);
            let (Some(uid), Some(team)) = (uid, team) else { continue };
            if team != i64::from(*winner_team) || (left && !eliminated) {
                continue;
            }
            if let Some(i) = players.iter().position(|p| *p == uid) {
                wins[i] += 1;
            }
        }
    }
    (wins, count)
}

/// Where a page starts: after (older than) this match.
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub created_at: DateTime<Utc>,
    pub match_id: String,
}

impl Key {
    pub fn cursor(&self) -> String {
        cursor::encode("h1", &[&self.created_at.timestamp_micros().to_string(), &self.match_id])
    }

    pub fn parse(c: &str) -> Option<Key> {
        let f = cursor::decode("h1", c, 2)?;
        let created_at = DateTime::from_timestamp_micros(f[0].parse().ok()?)?;
        Some(Key { created_at, match_id: f[1].clone() })
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPlayer {
    pub uid: Uuid,
    /// Empty for a deleted account.
    pub display_name: String,
    pub connect_code: String,
    /// Games won in this match.
    pub wins: u32,
    /// The rating change this set caused; null for Unranked and Direct, and for a set that
    /// did not change this player's rating (undecided, void, or abandoned by the opponent
    /// before the first game). Also null while the player is still placing (fewer than
    /// [`common::ranked::PLACEMENT_SETS`] rated sets now), whose rating nobody sees yet.
    pub rating_before: Option<f64>,
    pub rating_after: Option<f64>,
    pub rating_change: Option<f64>,
    /// The set changed this player's rating, but they are still placing, so it is not shown
    /// (the launcher shows `????`).
    pub rating_hidden: bool,
    /// The player's rank when the match was made (their last rating change before it; the
    /// one going into a ranked set), for the badge beside the name; null while they were
    /// placing or had not played Ranked.
    pub rank: Option<crate::ranked::RankView>,
    /// A room's game: the player's slot (1-4, the in-game port); null for the other modes.
    pub port: Option<u8>,
    /// A room's team battle: 0 red, 1 blue, 2 green.
    pub team: Option<u8>,
    /// A room's game: the place in its last game whose reports agree (1 = first, shared by a tie
    /// and by a team); null until then, and for a player who left the game.
    pub place: Option<u32>,
}

/// The room a game was played in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchRoom {
    pub code: String,
    /// `1v1`, `ffa` or `teams`.
    pub mode: String,
    /// The published ruleset it played (its page: `/r/<code>`); null for P+'s default, custom
    /// rules and games from before rulesets were recorded.
    pub ruleset: Option<MatchRuleset>,
    /// The room's set it was a game of (bug report #387): the launcher shows a set's games as one
    /// row. Absent for a single game and for games from before sets were recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub set: Option<MatchRoomSet>,
    /// A tournament set's game: the tournament, its event and the set. Left out for other rooms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tournament: Option<PlayedSet>,
}

/// A room set: its games share `id` (the first game's match id).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchRoomSet {
    pub id: String,
    pub best_of: u8,
}

/// A room game's published ruleset, as it was when played.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchRuleset {
    pub code: String,
    pub name: String,
    pub version: u32,
    /// Its page on the website (`<PUBLIC_BASE_URL>/r/<code>`).
    pub link: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchItem {
    pub match_id: String,
    /// `ranked`, `unranked`, `direct` or `room`.
    pub mode: &'static str,
    pub created_at: DateTime<Utc>,
    /// The `mm_matches` status: `ASSIGNED` while a ranked set is undecided (and always for
    /// Unranked and Direct), then `COMPLETE`, `ABANDONED`, `TERMINATED`, `ERROR` or `ORPHANED`.
    pub status: String,
    pub ranked: bool,
    pub players: Vec<MatchPlayer>,
    /// The set's winner (ranked only).
    pub winner: Option<Uuid>,
    pub end_reason: Option<String>,
    /// A room's game: the room; null for the other modes.
    pub room: Option<MatchRoom>,
    /// The build of the game it was played on when that is a mod of P+ (mm's id: `cobalt-1.34`):
    /// its characters and stages are that build's, not P+'s. Absent for P+.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub game: String,
    /// A 2v2 match: its rated games (each player's `wins` are the ones their team won). Absent for
    /// the other modes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub games: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchPage {
    pub matches: Vec<MatchItem>,
    /// The cursor for the next (older) page (`before`), or null on the last page.
    pub next: Option<String>,
}

/// A `game_reports` row: match, game, reporter, winner, time.
type ReportRow = (String, i32, Uuid, Option<Uuid>, DateTime<Utc>);

#[derive(Debug, sqlx::FromRow)]
struct Row {
    match_id: String,
    mode: i16,
    created_at: DateTime<Utc>,
    status: String,
    players: Vec<Uuid>,
    winner: Option<Uuid>,
    end_reason: Option<String>,
    room_code: Option<String>,
    room_mode: Option<String>,
    ports: Option<Vec<i16>>,
    teams: Option<Vec<i16>>,
    ruleset_code: Option<String>,
    ruleset_name: Option<String>,
    ruleset_version: Option<i32>,
    tournament: Option<String>,
    room_set_id: Option<String>,
    room_set_best_of: Option<i16>,
    game: String,
}

/// One page of `uid`'s matches older than `before` (newest first); with `players`, only those
/// every one of them played in too; with `only`, only these match ids and the other games of their
/// sets (a room's, a tournament's).
#[allow(clippy::too_many_arguments)]
pub async fn matches(
    pool: &PgPool,
    uid: Uuid,
    mode: ModeFilter,
    players: &[Uuid],
    only: Option<&[String]>,
    before: Option<&Key>,
    limit: u32,
    now: DateTime<Utc>,
    timing: Timing,
) -> sqlx::Result<MatchPage> {
    let limit = i64::from(limit);
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    let sql = format!(
        "SELECT m.match_id, m.mode, m.created_at, m.status, m.players, m.winner, m.end_reason,
                m.room_code, m.room_mode, m.ports, m.teams, m.ruleset_code, m.ruleset_name, m.ruleset_version,
                m.room_set_id, m.room_set_best_of, m.game, m.tournament
           FROM mm_matches m
          WHERE m.players @> ARRAY[$1]::uuid[]{}
            AND m.players @> $5::uuid[]
            AND ($6::text[] IS NULL OR m.match_id = ANY($6)
                 OR m.room_set_id IN (SELECT s.room_set_id FROM mm_matches s
                                       WHERE s.match_id = ANY($6) AND s.room_set_id IS NOT NULL)
                 OR m.tournament IN (SELECT s.tournament FROM mm_matches s
                                      WHERE s.match_id = ANY($6) AND s.tournament IS NOT NULL))
            AND ($2::timestamptz IS NULL OR (m.created_at, m.match_id) < ($2, $3))
            AND (EXISTS (SELECT 1 FROM game_reports g WHERE g.match_id = m.match_id)
                 OR (m.mode = {MODE_RANKED} AND m.status <> 'ASSIGNED'
                     AND m.end_reason IS DISTINCT FROM '{LEFT_BEFORE_STAGE_SELECT}'
                     AND m.end_reason IS DISTINCT FROM '{HIGH_PING_NOT_PLAYED}'
                     AND (EXISTS (SELECT 1 FROM rating_events e WHERE e.match_id = m.match_id)
                          OR EXISTS (SELECT 1 FROM leave_reports l WHERE l.match_id = m.match_id))))
          ORDER BY m.created_at DESC, m.match_id DESC
          LIMIT $4",
        mode.sql()
    );
    let mut rows: Vec<Row> = sqlx::query_as(&sql)
        .bind(uid)
        .bind(before.map(|k| k.created_at))
        .bind(before.map(|k| k.match_id.clone()))
        .bind(limit + 1)
        .bind(players)
        .bind(only)
        .fetch_all(&mut *tx)
        .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next = if more {
        rows.last().map(|r| Key { created_at: r.created_at, match_id: r.match_id.clone() }.cursor())
    } else {
        None
    };

    let ids: Vec<String> = rows.iter().map(|r| r.match_id.clone()).collect();
    let keys: Vec<&str> = rows.iter().filter_map(|r| r.tournament.as_deref()).collect();
    let tournaments = played::sets(&mut tx, &keys).await?;
    let reports: Vec<ReportRow> = sqlx::query_as(
        "SELECT match_id, game_index, reporter, winner, created_at FROM game_reports WHERE match_id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    // Ranked: each player's own "left" (a lone report of the other's counts at once, as in the
    // settle; bug report #519).
    let ranked_ids: Vec<&str> = rows.iter().filter(|r| r.mode == MODE_RANKED).map(|r| r.match_id.as_str()).collect();
    let lefts: Vec<(String, Uuid, DateTime<Utc>, bool)> = if ranked_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            "SELECT match_id, reporter, created_at, before_stage_select FROM leave_reports
              WHERE match_id = ANY($1) AND kind = 'left'",
        )
        .bind(&ranked_ids)
        .fetch_all(&mut *tx)
        .await?
    };
    let room_ids: Vec<&str> = rows.iter().filter(|r| r.mode == MODE_ROOM).map(|r| r.match_id.as_str()).collect();
    let room_reports: Vec<(String, i32, Uuid, Option<serde_json::Value>)> = if room_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as(
            "SELECT match_id, game_index, reporter, detail -> 'players' FROM game_reports WHERE match_id = ANY($1)",
        )
        .bind(&room_ids)
        .fetch_all(&mut *tx)
        .await?
    };
    // 2v2: each rated game's winning team and players (accounts::twos), for the wins.
    let twos_ids: Vec<&str> = rows.iter().filter(|r| r.mode == MODE_TWOS).map(|r| r.match_id.as_str()).collect();
    let twos_games: Vec<(String, i16, serde_json::Value)> = if twos_ids.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as("SELECT match_id, winner_team, players FROM twos_rated_games WHERE match_id = ANY($1)")
            .bind(&twos_ids)
            .fetch_all(&mut *tx)
            .await?
    };
    let events: Vec<(String, Uuid, f64, f64)> =
        sqlx::query_as("SELECT match_id, uid, rating_before, rating_after FROM rating_events WHERE match_id = ANY($1)")
            .bind(&ids)
            .fetch_all(&mut *tx)
            .await?;
    // Each player's rank as the match was made: their last rating change before it, in the
    // match's game (a mod's Ranked has ranks of its own).
    let (mut seat_matches, mut seat_uids, mut seat_times, mut seat_games) = (vec![], vec![], vec![], vec![]);
    for r in &rows {
        for p in &r.players {
            seat_matches.push(r.match_id.clone());
            seat_uids.push(*p);
            seat_times.push(r.created_at);
            seat_games.push(r.game.clone());
        }
    }
    let ranks: Vec<(String, Uuid, Option<i16>)> = sqlx::query_as(
        "SELECT s.match_id, s.uid, e.rank_after
           FROM unnest($1::text[], $2::uuid[], $3::timestamptz[], $4::text[]) AS s (match_id, uid, at, game)
           JOIN LATERAL (SELECT rank_after FROM rating_events
                          WHERE uid = s.uid AND game = s.game AND created_at < s.at
                          ORDER BY created_at DESC LIMIT 1) e ON true",
    )
    .bind(&seat_matches)
    .bind(&seat_uids)
    .bind(&seat_times)
    .bind(&seat_games)
    .fetch_all(&mut *tx)
    .await?;
    let mut uids: Vec<Uuid> = rows.iter().flat_map(|r| r.players.iter().copied()).collect();
    uids.sort();
    uids.dedup();
    let users: Vec<(Uuid, String, Option<String>)> =
        sqlx::query_as("SELECT uid, display_name, connect_code FROM users WHERE uid = ANY($1)")
            .bind(&uids)
            .fetch_all(&mut *tx)
            .await?;
    // Rated sets by player and game: a rating change shows once its player placed in that game.
    let sets: HashMap<(Uuid, String), i32> =
        sqlx::query_as::<_, (Uuid, String, i32)>("SELECT uid, game, sets_played FROM ratings WHERE uid = ANY($1)")
            .bind(&uids)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|(u, g, n)| ((u, g), n))
            .collect();
    tx.commit().await?;

    let mut games: HashMap<String, Vec<GameReport>> = HashMap::new();
    for (id, g, reporter, winner, at) in reports {
        games.entry(id).or_default().push(GameReport { game_index: g.max(0) as u32, reporter, winner, at });
    }
    let mut leaves: HashMap<String, Vec<LeaveReport>> = HashMap::new();
    for (id, reporter, at, before_stage_select) in lefts {
        let l = LeaveReport { reporter, kind: Leave::Left, at, before_stage_select, early: None, cause: None };
        leaves.entry(id).or_default().push(l);
    }
    let mut place_reports: HashMap<String, Vec<(u32, Uuid, serde_json::Value)>> = HashMap::new();
    for (id, g, reporter, players) in room_reports {
        place_reports.entry(id).or_default().push((g.max(0) as u32, reporter, players.unwrap_or_default()));
    }
    let mut twos_by_match: HashMap<String, Vec<(i16, serde_json::Value)>> = HashMap::new();
    for (id, winner_team, players) in twos_games {
        twos_by_match.entry(id).or_default().push((winner_team, players));
    }
    let ranks: HashMap<(String, Uuid), Option<i16>> = ranks.into_iter().map(|(m, u, r)| ((m, u), r)).collect();
    let events: HashMap<(String, Uuid), (f64, f64)> =
        events.into_iter().map(|(id, u, before, after)| ((id, u), (before, after))).collect();
    let users: HashMap<Uuid, (String, Option<String>)> =
        users.into_iter().map(|(u, name, code)| (u, (name, code))).collect();

    let matches = rows
        .into_iter()
        .map(|r| {
            let is_room = r.mode == MODE_ROOM;
            let places = if is_room {
                let reports: Vec<PlaceReport> = place_reports
                    .get(&r.match_id)
                    .map_or(&[][..], Vec::as_slice)
                    .iter()
                    .map(|(g, reporter, players)| PlaceReport::parse(*g, *reporter, players, &r.players))
                    .collect();
                room_places(&r.players, &reports)
            } else {
                BTreeMap::new()
            };
            let twos = (r.mode == MODE_TWOS)
                .then(|| twos_wins(&r.players, twos_by_match.get(&r.match_id).map_or(&[][..], Vec::as_slice)));
            let won = if is_room {
                room_wins(&r.players, &places)
            } else if let Some((wins, _)) = &twos {
                wins.clone()
            } else {
                let games = games.get(&r.match_id).map_or(&[][..], Vec::as_slice);
                let leaves = leaves.get(&r.match_id).map_or(&[][..], Vec::as_slice);
                wins(r.mode, &r.players, r.created_at, games, leaves, now, timing)
            };
            let last = places.values().next_back();
            // The room's slots and teams, one per player.
            let nth = |v: &Option<Vec<i16>>, i: usize| v.as_ref()?.get(i).and_then(|n| u8::try_from(*n).ok());
            let players = r
                .players
                .iter()
                .zip(won)
                .enumerate()
                .map(|(i, (p, wins))| {
                    // A deleted account keeps its rating changes, as before.
                    let (name, code, placed) = match users.get(p) {
                        Some((name, code)) => {
                            let n = sets.get(&(*p, r.game.clone())).copied().unwrap_or(0);
                            (name.clone(), code.clone(), ranked::placed(n.max(0) as u32))
                        }
                        None => (String::new(), None, true),
                    };
                    let rated = events.get(&(r.match_id.clone(), *p)).copied();
                    let event = rated.filter(|_| placed);
                    MatchPlayer {
                        uid: *p,
                        display_name: name,
                        connect_code: code.unwrap_or_default(),
                        wins,
                        rating_before: event.map(|e| e.0),
                        rating_after: event.map(|e| e.1),
                        rating_change: event.map(|(before, after)| after - before),
                        rating_hidden: rated.is_some() && !placed,
                        rank: crate::profile::rank_view_of_index(
                            ranks.get(&(r.match_id.clone(), *p)).copied().flatten(),
                        ),
                        port: nth(&r.ports, i),
                        team: nth(&r.teams, i),
                        place: last.and_then(|g| g.get(p).copied()),
                    }
                })
                .collect();
            let room = match (is_room, r.room_code) {
                (true, Some(code)) => Some(MatchRoom {
                    code,
                    mode: r.room_mode.unwrap_or_default(),
                    ruleset: r.ruleset_code.map(|code| MatchRuleset {
                        code,
                        name: r.ruleset_name.unwrap_or_default(),
                        version: r.ruleset_version.and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
                        link: String::new(),
                    }),
                    tournament: r.tournament.as_deref().and_then(|key| tournaments.get(key).cloned()),
                    set: r.room_set_id.map(|id| MatchRoomSet {
                        id,
                        best_of: r.room_set_best_of.and_then(|n| u8::try_from(n).ok()).unwrap_or(0),
                    }),
                }),
                _ => None,
            };
            MatchItem {
                mode: mode_name(r.mode),
                ranked: r.mode == MODE_RANKED,
                match_id: r.match_id,
                created_at: r.created_at,
                status: r.status,
                players,
                winner: r.winner,
                end_reason: r.end_reason,
                room,
                game: r.game,
                games: twos.map(|(_, games)| games),
            }
        })
        .collect();
    Ok(MatchPage { matches, next })
}

#[derive(Debug, Deserialize)]
pub struct MatchesQuery {
    pub mode: Option<String>,
    pub limit: Option<u32>,
    pub before: Option<String>,
    /// Uids, comma-separated (at most [`MAX_FILTER_PLAYERS`]): only the matches every one of them
    /// played in (Match history's player filter, docs/design/launcher-redesign.md §10).
    pub opponent: Option<String>,
    /// Match ids, comma-separated (at most [`MAX_LIMIT`]): only these matches and the other games of
    /// their room sets (the launcher's character filter, which finds them in the player's replays).
    pub matches: Option<String>,
}

/// Players Match history filters by at once.
pub const MAX_FILTER_PLAYERS: usize = 4;

/// The players of `opponent`: comma-separated uids, blanks skipped. None when one isn't a uid or
/// there are more than [`MAX_FILTER_PLAYERS`].
pub fn parse_players(opponent: Option<&str>) -> Option<Vec<Uuid>> {
    let mut out: Vec<Uuid> = Vec::new();
    for part in opponent.unwrap_or("").split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let uid = Uuid::parse_str(part).ok()?;
        if !out.contains(&uid) {
            out.push(uid);
        }
    }
    (out.len() <= MAX_FILTER_PLAYERS).then_some(out)
}

/// The match ids of `matches`: comma-separated, blanks skipped. `Ok(None)` without the parameter, `Err`
/// for more than [`MAX_LIMIT`].
pub fn parse_match_ids(matches: Option<&str>) -> Result<Option<Vec<String>>, ()> {
    let Some(matches) = matches else { return Ok(None) };
    let out: Vec<String> = matches.split(',').map(str::trim).filter(|m| !m.is_empty()).map(str::to_string).collect();
    if out.len() > MAX_LIMIT as usize {
        return Err(());
    }
    Ok(Some(out))
}

/// `GET /v1/me/matches?mode=all|ranked|unranked|rooms|tournaments|twos&limit=&before=&opponent=&matches=`. Session
/// auth; limited per account ([`common::ratelimit::HISTORY_WINDOWS`]). 400 `invalid_opponent`
/// when `opponent` is not comma-separated uids (at most [`MAX_FILTER_PLAYERS`]), `invalid_matches`
/// for more than [`MAX_LIMIT`] `matches`.
pub async fn my_matches(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<MatchesQuery>,
) -> ApiResult<Json<MatchPage>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.history.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let mode = ModeFilter::parse(q.mode.as_deref()).ok_or_else(|| {
        ApiError::bad_request("invalid_mode", "mode must be all, ranked, unranked, rooms, tournaments or twos")
    })?;
    let before = match q.before.as_deref().filter(|b| !b.is_empty()) {
        None => None,
        Some(b) => Some(Key::parse(b).ok_or_else(|| ApiError::bad_request("invalid_cursor", "Invalid cursor"))?),
    };
    let players = parse_players(q.opponent.as_deref())
        .ok_or_else(|| ApiError::bad_request("invalid_opponent", "opponent must be players' uids"))?;
    let only = parse_match_ids(q.matches.as_deref())
        .map_err(|()| ApiError::bad_request("invalid_matches", format!("matches takes at most {MAX_LIMIT} ids")))?;
    let n = cursor::page_limit(q.limit, DEFAULT_LIMIT, MAX_LIMIT);
    let timing = state.cfg.ranked_timing();
    let (only, before) = (only.as_deref(), before.as_ref());
    let mut page = matches(&state.pool, user.uid, mode, &players, only, before, n, Utc::now(), timing).await?;
    let base = state.cfg.public_base_url.trim_end_matches('/');
    for r in page.matches.iter_mut().filter_map(|m| m.room.as_mut()?.ruleset.as_mut()) {
        r.link = format!("{base}/r/{}", r.code);
    }
    Ok(Json(page))
}

/// A player the caller has played with (Match history's player filter suggestions).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Opponent {
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    #[serde(flatten)]
    pub tag: crate::profile::NameTag,
}

#[derive(Debug, Deserialize)]
pub struct OpponentsQuery {
    pub q: Option<String>,
}

/// Suggestions a request returns.
const OPPONENT_SUGGESTIONS: i64 = 8;

/// `GET /v1/me/opponents?q=`: the players the caller has played with whose name or connect code
/// contains `q` (any case), the most recent first, at most [`OPPONENT_SUGGESTIONS`]. Banned and
/// deleted accounts are left out. Session auth; the match history's limit.
pub async fn my_opponents(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<OpponentsQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.history.check(&user.uid, now)).map_err(|wait| {
        ApiError::rate_limited(wait)
            .with_message(format!("Too many requests. Try again in {} s.", wait.as_secs().max(1)))
    })?;
    let needle: String = q.q.as_deref().unwrap_or("").trim().to_lowercase().chars().take(64).collect();
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT u.uid, u.display_name, u.connect_code
           FROM mm_matches m
           CROSS JOIN LATERAL unnest(m.players) AS p(uid)
           JOIN users u ON u.uid = p.uid
          WHERE m.players @> ARRAY[$1]::uuid[] AND p.uid <> $1
            AND u.connect_code IS NOT NULL AND u.display_name <> ''
            AND (u.banned_until IS NULL OR u.banned_until <= now())
            AND ($2 = '' OR strpos(lower(u.display_name), $2) > 0 OR strpos(lower(u.connect_code), $2) > 0)
          GROUP BY u.uid, u.display_name, u.connect_code
          ORDER BY max(m.created_at) DESC
          LIMIT $3",
    )
    .bind(user.uid)
    .bind(&needle)
    .bind(OPPONENT_SUGGESTIONS)
    .fetch_all(&state.pool)
    .await?;
    let uids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let tags = crate::profile::name_tags(&state.pool, &uids).await?;
    let players: Vec<Opponent> = rows
        .into_iter()
        .map(|(uid, display_name, connect_code)| Opponent {
            uid: uid.to_string(),
            display_name,
            connect_code,
            tag: tags.get(&uid).cloned().unwrap_or_default(),
        })
        .collect();
    Ok(Json(serde_json::json!({ "players": players })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_players_are_up_to_four_distinct_uids() {
        let a = "00000000-0000-0000-0000-000000000001";
        let b = "00000000-0000-0000-0000-000000000002";
        assert_eq!(parse_players(None), Some(vec![]));
        assert_eq!(parse_players(Some(" ")), Some(vec![]));
        assert_eq!(parse_players(Some(&format!("{a}, {b},{a}"))).map(|v| v.len()), Some(2));
        assert_eq!(parse_players(Some("nope")), None);
        let five: Vec<String> = (1..=5).map(|i| format!("00000000-0000-0000-0000-00000000000{i}")).collect();
        assert_eq!(parse_players(Some(&five.join(","))), None);
    }

    #[test]
    fn filter_matches_are_up_to_a_page_of_ids() {
        assert_eq!(parse_match_ids(None), Ok(None));
        assert_eq!(parse_match_ids(Some("")), Ok(Some(vec![])));
        assert_eq!(parse_match_ids(Some("a, b,")), Ok(Some(vec!["a".into(), "b".into()])));
        assert_eq!(parse_match_ids(Some(&["m"; 51].join(","))), Err(()));
    }

    #[test]
    fn modes() {
        assert_eq!(ModeFilter::parse(None), Some(ModeFilter::All));
        assert_eq!(ModeFilter::parse(Some("all")), Some(ModeFilter::All));
        assert_eq!(ModeFilter::parse(Some("ranked")), Some(ModeFilter::Ranked));
        assert_eq!(ModeFilter::parse(Some("unranked")), Some(ModeFilter::Unranked));
        assert_eq!(ModeFilter::parse(Some("rooms")), Some(ModeFilter::Rooms));
        assert_eq!(ModeFilter::parse(Some("tournaments")), Some(ModeFilter::Tournaments));
        assert_eq!(ModeFilter::parse(Some("direct")), None);
        assert_eq!((mode_name(0), mode_name(1), mode_name(2), mode_name(3)), ("ranked", "unranked", "direct", "room"));
        assert_eq!(ModeFilter::parse(Some("twos")), Some(ModeFilter::Twos));
        assert_eq!(mode_name(5), "twos");
    }

    #[test]
    fn twos_wins_count_the_team_except_a_leaver_with_stocks() {
        let u: Vec<Uuid> = (1..=4).map(Uuid::from_u128).collect();
        let game = |winner: i16, teams: [i64; 4], left: Option<(usize, bool)>| {
            let seats: Vec<serde_json::Value> = (0..4)
                .map(|i| {
                    let mut o = serde_json::json!({"uid": u[i], "team": teams[i]});
                    if let Some((who, eliminated)) = left {
                        if who == i {
                            o["left"] = true.into();
                            o["eliminated"] = eliminated.into();
                        }
                    }
                    o
                })
                .collect();
            (winner, serde_json::Value::Array(seats))
        };
        let games = [
            game(0, [0, 0, 1, 1], None),
            game(1, [0, 1, 0, 1], None),
            // Team 0 wins, but its player 3 left with stocks: no win for them; player 1 (team 0)
            // was out of stocks when they left: the team's win.
            game(0, [1, 0, 0, 1], Some((2, false))),
            game(0, [0, 1, 1, 0], Some((0, true))),
        ];
        assert_eq!(twos_wins(&u, &games), (vec![2, 3, 0, 2], 4));
        assert_eq!(twos_wins(&u, &[]), (vec![0, 0, 0, 0], 0));
    }

    fn uids(n: u8) -> Vec<Uuid> {
        (1..=n).map(|i| Uuid::from_bytes([i; 16])).collect()
    }

    fn report(game: u32, reporter: Uuid, places: &[(Uuid, u32)]) -> PlaceReport {
        PlaceReport { game_index: game, reporter, places: places.iter().copied().collect() }
    }

    #[test]
    fn room_reports_give_the_players_places_only() {
        let p = uids(3);
        let stranger = Uuid::from_bytes([9; 16]);
        let detail = serde_json::json!([
            {"uid": p[0].to_string(), "port": 1, "place": 2, "characterId": 3},
            {"uid": p[1].to_string(), "port": 2, "place": 1},
            {"uid": p[2].to_string(), "port": 3, "left": true},
            {"uid": stranger.to_string(), "place": 3},
            {"uid": p[2].to_string(), "place": 7},
            "junk",
        ]);
        let r = PlaceReport::parse(1, p[0], &detail, &p);
        assert_eq!(r.places, [(p[0], 2), (p[1], 1)].into_iter().collect());
        assert!(PlaceReport::parse(1, p[0], &serde_json::json!({"x": 1}), &p).places.is_empty());
        assert!(PlaceReport::parse(1, p[0], &serde_json::Value::Null, &p).places.is_empty());
    }

    #[test]
    fn room_places_take_what_most_reports_say() {
        let p = uids(4);
        let a = [(p[0], 1), (p[1], 2), (p[2], 3), (p[3], 4)];
        let b = [(p[0], 2), (p[1], 1), (p[2], 3), (p[3], 4)];
        let want: BTreeMap<Uuid, u32> = a.into_iter().collect();
        // One report is enough; agreeing reports too.
        assert_eq!(room_places(&p, &[report(1, p[0], &a)])[&1], want);
        let mut all: Vec<_> = p.iter().map(|r| report(1, *r, &a)).collect();
        assert_eq!(room_places(&p, &all)[&1], want);
        // Three against one: the three. Two against two: nothing.
        all[3] = report(1, p[3], &b);
        assert_eq!(room_places(&p, &all)[&1], want);
        all[2] = report(1, p[2], &b);
        assert!(room_places(&p, &all).is_empty());
        // A stranger's reports and an empty one count for nothing.
        let stranger = Uuid::from_bytes([9; 16]);
        let r = [report(1, p[0], &a), report(1, stranger, &b), report(1, stranger, &b), report(1, p[1], &[])];
        assert_eq!(room_places(&p, &r)[&1], want);
        // Games are separate.
        let r = [report(1, p[0], &a), report(2, p[0], &b)];
        assert_eq!(room_places(&p, &r).len(), 2);
    }

    #[test]
    fn room_wins_count_first_places_someone_placed_under() {
        let p = uids(4);
        let mut games = BTreeMap::new();
        // Free-for-all: p0 first.
        games.insert(1, [(p[0], 1), (p[1], 3), (p[2], 2), (p[3], 4)].into_iter().collect());
        assert_eq!(room_wins(&p, &games), vec![1, 0, 0, 0]);
        // Teams: p1 and p3 share first place, both won.
        games.insert(2, [(p[0], 2), (p[1], 1), (p[2], 2), (p[3], 1)].into_iter().collect());
        assert_eq!(room_wins(&p, &games), vec![1, 1, 0, 1]);
        // A draw (everyone left first) counts for nobody; p3 left and has no place.
        games.insert(3, [(p[0], 1), (p[1], 1), (p[2], 1)].into_iter().collect());
        assert_eq!(room_wins(&p, &games), vec![1, 1, 0, 1]);
    }

    #[test]
    fn cursors_keep_the_microseconds() {
        let t = DateTime::from_timestamp_micros(1_791_460_800_123_456).unwrap();
        let k = Key { created_at: t, match_id: "mode.ranked-1791460800-7".into() };
        assert_eq!(Key::parse(&k.cursor()).unwrap(), k);
        assert!(Key::parse(&cursor::encode("h1", &["soon", "x"])).is_none());
        assert!(Key::parse(&cursor::encode("l1", &["1", "x"])).is_none());
    }

    #[test]
    fn ranked_wins_wait_for_both_reports_and_others_do_not() {
        let p = [Uuid::from_bytes([1; 16]), Uuid::from_bytes([2; 16])];
        let t0 = DateTime::from_timestamp(1_791_460_800, 0).unwrap();
        let lone = [GameReport { game_index: 1, reporter: p[0], winner: Some(p[0]), at: t0 }];
        let timing = Timing::default();
        // Ranked: a lone report waits for the grace period.
        assert_eq!(wins(0, &p, t0, &lone, &[], t0, timing), vec![0, 0]);
        assert_eq!(wins(0, &p, t0, &lone, &[], t0 + timing.report_grace, timing), vec![1, 0]);
        // Or not, when the other player's game said it left (bug report #519).
        let left = [LeaveReport {
            reporter: p[1],
            kind: Leave::Left,
            at: t0,
            before_stage_select: false,
            early: None,
            cause: None,
        }];
        assert_eq!(wins(0, &p, t0, &lone, &left, t0, timing), vec![1, 0]);
        // Unranked and Direct count it at once.
        assert_eq!(wins(1, &p, t0, &lone, &[], t0, timing), vec![1, 0]);
        assert_eq!(wins(2, &p, t0, &lone, &[], t0, timing), vec![1, 0]);
    }
}
