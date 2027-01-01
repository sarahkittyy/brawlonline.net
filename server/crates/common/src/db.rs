//! Database access shared between services: the embedded migrations, the read the mm server
//! does to validate a ticket, and what mm writes (matches, chat identity keys, chat reports).

use chrono::{DateTime, Utc};
use uuid::Uuid;

/// All migrations in `server/migrations`, embedded at build time.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

/// What the mm server needs to know about a ticket's account.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MmUser {
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: Option<String>,
    pub play_key_version: i32,
    pub banned_until: Option<DateTime<Utc>>,
    pub email_verified: bool,
    /// Elo rating ([`crate::ranked::DEFAULT_RATING`] before the first ranked set).
    pub rating: f64,
    /// Rated ranked sets played.
    pub ranked_sets: i32,
    /// Unranked's hidden rating ([`crate::unranked`]); the Ranked [`Self::rating`] before the
    /// first rated Unranked game.
    pub unranked_rating: f64,
    /// The 2v2 queue's hidden rating ([`crate::twos`]); [`Self::unranked_rating`] before the first
    /// rated 2v2 game.
    pub twos_rating: f64,
    /// Chat shadowban (`pp-admin mute`): mm drops the account's chat messages without a word.
    pub chat_muted: bool,
    /// The name of the P+ rooms the account hosts (`users.room_name`); `None`: "alice's room".
    pub room_name: Option<String>,
    /// The same for its Brawl Mods (Other Games) rooms (`users.mods_room_name`).
    pub mods_room_name: Option<String>,
    /// Until when a Ranked search is refused: [`crate::ranked::COOLDOWN_FAULTS`] sets ended on this
    /// player's own end in [`crate::ranked::COOLDOWN_WINDOW`] (`mm_matches.fault`, 0027), for
    /// [`crate::ranked::COOLDOWN`] after the last, or a running Ranked `cooldowns` row (0050),
    /// whichever ends later. `None`: no cooldown.
    pub ranked_cooldown_until: Option<DateTime<Utc>>,
    /// Which of those it is: the row's reason ([`crate::cooldown::REASON_DESYNC`],
    /// [`crate::cooldown::REASON_ADMIN`]) or [`crate::cooldown::REASON_FAULTS`].
    pub ranked_cooldown_reason: Option<String>,
    /// The Ranked rating and rated sets of each mod of P+ the player has played Ranked in, by
    /// mm's id of it (`ratings.game`, migrations/0056); [`Self::rating`] and
    /// [`Self::ranked_sets`] are P+'s. See [`Self::ranked_standing`].
    pub mod_ratings: sqlx::types::Json<std::collections::BTreeMap<String, (f64, i32)>>,
    /// P+'s held rank (`ratings.rank`, [`crate::ranked::Rank::index`]); `None` while placing.
    pub ranked_rank: Option<i16>,
    /// The same for each mod of P+, by mm's id of it (placed ones only).
    pub mod_ranks: sqlx::types::Json<std::collections::BTreeMap<String, i16>>,
}

impl MmUser {
    pub fn is_banned(&self, now: DateTime<Utc>) -> bool {
        self.banned_until.is_some_and(|t| t > now)
    }

    /// The Ranked rating and rated sets in `game` (`""`: P+), the default rating and none for a
    /// game not played yet.
    pub fn ranked_standing(&self, game: &str) -> (f64, i32) {
        if game.is_empty() {
            return (self.rating, self.ranked_sets);
        }
        self.mod_ratings.get(game).copied().unwrap_or((crate::ranked::DEFAULT_RATING, 0))
    }

    /// The held rank in `game` (`""`: P+) as [`crate::ranked::Rank::index`]; `None` while placing.
    pub fn ranked_rank(&self, game: &str) -> Option<i16> {
        if game.is_empty() {
            return self.ranked_rank;
        }
        self.mod_ranks.get(game).copied()
    }

    /// The Ranked cooldown left at `now`, if any.
    pub fn ranked_cooldown(&self, now: DateTime<Utc>) -> Option<chrono::Duration> {
        self.ranked_cooldown_until.map(|t| t - now).filter(|left| *left > chrono::Duration::zero())
    }
}

/// $2: the default rating; $3: the Ranked cooldown's window and $5 its length (seconds), $4 the
/// faults it takes.
const MM_USER_SELECT: &str = "SELECT u.uid, u.display_name, u.connect_code, u.play_key_version, u.banned_until,
        u.email_verified_at IS NOT NULL AS email_verified,
        COALESCE(r.rating, $2) AS rating, COALESCE(r.sets_played, 0) AS ranked_sets, r.rank AS ranked_rank,
        COALESCE(ur.rating, r.rating, $2) AS unranked_rating,
        COALESCE(tr.rating, ur.rating, r.rating, $2) AS twos_rating,
        u.chat_muted_at IS NOT NULL AS chat_muted, u.room_name, u.mods_room_name,
        GREATEST(f.until, c.ends_at) AS ranked_cooldown_until,
        CASE WHEN c.ends_at IS NOT NULL AND (f.until IS NULL OR c.ends_at >= f.until) THEN c.reason
             WHEN f.until IS NOT NULL THEN 'faults' END AS ranked_cooldown_reason,
        COALESCE((SELECT jsonb_object_agg(g.game, jsonb_build_array(g.rating, g.sets_played))
                    FROM ratings g WHERE g.uid = u.uid AND g.game <> ''), '{}'::jsonb) AS mod_ratings,
        COALESCE((SELECT jsonb_object_agg(g.game, g.rank)
                    FROM ratings g WHERE g.uid = u.uid AND g.game <> '' AND g.rank IS NOT NULL), '{}'::jsonb) AS mod_ranks
   FROM users u LEFT JOIN ratings r ON r.uid = u.uid AND r.game = ''
   LEFT JOIN unranked_ratings ur ON ur.uid = u.uid
   LEFT JOIN twos_ratings tr ON tr.uid = u.uid
   LEFT JOIN LATERAL (SELECT CASE WHEN count(*) >= $4 THEN max(m.ended_at) + make_interval(secs => $5) END AS until
                        FROM mm_matches m
                       WHERE m.fault = u.uid AND m.ended_at > now() - make_interval(secs => $3)) f ON true
   LEFT JOIN LATERAL (SELECT cd.ends_at, cd.reason FROM cooldowns cd
                       WHERE cd.uid = u.uid AND cd.scope = 'ranked' AND cd.ends_at > now()
                       ORDER BY cd.ends_at DESC LIMIT 1) c ON true";

type MmUserQuery<'q> = sqlx::query::QueryAs<'q, sqlx::Postgres, MmUser, sqlx::postgres::PgArguments>;

/// Binds [`MM_USER_SELECT`]'s $2..$5 after a query's $1.
fn bind_mm_user(q: MmUserQuery<'_>) -> MmUserQuery<'_> {
    q.bind(crate::ranked::DEFAULT_RATING)
        .bind(crate::ranked::COOLDOWN_WINDOW.num_seconds() as f64)
        .bind(crate::ranked::COOLDOWN_FAULTS)
        .bind(crate::ranked::COOLDOWN.num_seconds() as f64)
}

pub async fn fetch_mm_user(pool: &sqlx::PgPool, uid: Uuid) -> sqlx::Result<Option<MmUser>> {
    let sql = format!("{MM_USER_SELECT} WHERE u.uid = $1");
    bind_mm_user(sqlx::query_as::<_, MmUser>(&sql).bind(uid)).fetch_optional(pool).await
}

/// How often mm and accounts look for changed accounts ([`changed_users`]).
pub const ACCOUNT_POLL: std::time::Duration = std::time::Duration::from_secs(3);
/// How far back each look reaches before the previous one's time: a change whose transaction
/// began before that look but committed after it still has an older `updated_at`. Changes are
/// seen more than once; the services act only on what differs from what they hold.
pub const ACCOUNT_POLL_OVERLAP: chrono::Duration = chrono::Duration::seconds(30);

/// The accounts whose row changed (`users.updated_at`) after `since`, and the database's time
/// now (the next look's `since`, less [`ACCOUNT_POLL_OVERLAP`]). A ban, a rename or a mute is
/// carried to connected players this way (`pp-admin` writes only the database).
pub async fn changed_users(pool: &sqlx::PgPool, since: DateTime<Utc>) -> sqlx::Result<(Vec<MmUser>, DateTime<Utc>)> {
    let now: DateTime<Utc> = sqlx::query_scalar("SELECT now()").fetch_one(pool).await?;
    let sql = format!("{MM_USER_SELECT} WHERE u.updated_at > $1");
    let users = bind_mm_user(sqlx::query_as::<_, MmUser>(&sql).bind(since)).fetch_all(pool).await?;
    Ok((users, now))
}

/// How often mm reads the published games tables ([`latest_games_table`]).
pub const GAMES_TABLE_POLL: std::time::Duration = std::time::Duration::from_secs(30);

/// The published games table of the highest version (`migrations/0063_games_tables.sql`, `pp-admin games publish`):
/// its version and the file as published; None when none is.
pub async fn latest_games_table(pool: &sqlx::PgPool) -> sqlx::Result<Option<(i64, String)>> {
    sqlx::query_as("SELECT version, body FROM games_tables ORDER BY version DESC LIMIT 1").fetch_optional(pool).await
}

/// A room's game (`migrations/0007_room_matches.sql`): the room and, in the order of the
/// match's players, each one's slot and team.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchRoom {
    pub code: String,
    /// A tournament set's room: the set's key, `<tournament code>/<event>/<set>`
    /// (`migrations/0041_match_tournament.sql`).
    pub tournament: Option<String>,
    /// `1v1`, `ffa` or `teams`.
    pub mode: String,
    /// 1-4.
    pub ports: Vec<i16>,
    /// 0 red, 1 blue, 2 green; `None` unless the room played a team battle.
    pub teams: Option<Vec<i16>>,
    /// The published ruleset it played (`migrations/0009_match_rulesets.sql`); `None` for P+'s
    /// default and custom rules.
    pub ruleset: Option<MatchRuleset>,
    /// The room's set it was a game of (`migrations/0049_room_sets.sql`); `None` for a single game.
    pub set: Option<MatchRoomSet>,
}

/// A room set as its games record it.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchRoomSet {
    /// The set's first game's match id.
    pub id: String,
    pub best_of: i16,
}

/// A published ruleset as a room's match records it.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchRuleset {
    pub code: String,
    pub name: String,
    pub version: i32,
    /// `Ruleset::hash`.
    pub hash: String,
}

/// Records a pairing (best effort; mm does not wait for it).
#[allow(clippy::too_many_arguments)]
pub async fn insert_match(
    pool: &sqlx::PgPool,
    match_id: &str,
    mode: i16,
    players: &[Uuid],
    is_host: Uuid,
    stages: &[i16],
    region: &str,
    room: Option<&MatchRoom>,
) -> sqlx::Result<()> {
    insert_match_of(pool, match_id, mode, players, is_host, stages, region, room, "", "").await
}

/// [`insert_match`] of a match played on the build `game` of the game (mm's id of a mod of P+,
/// `migrations/0054_match_game.sql`; empty for P+), counting on the Ranked ladder `ladder`
/// (`migrations/0059_match_ladder.sql`: the game's own id, or an older release's).
#[allow(clippy::too_many_arguments)]
pub async fn insert_match_of(
    pool: &sqlx::PgPool,
    match_id: &str,
    mode: i16,
    players: &[Uuid],
    is_host: Uuid,
    stages: &[i16],
    region: &str,
    room: Option<&MatchRoom>,
    game: &str,
    ladder: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO mm_matches (match_id, mode, players, is_host, stages, region, room_code, room_mode, ports, teams,
                                 ruleset_code, ruleset_name, ruleset_version, ruleset_hash, room_set_id, room_set_best_of, game,
                                 ladder, tournament)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)
         ON CONFLICT (match_id) DO NOTHING",
    )
    .bind(match_id)
    .bind(mode)
    .bind(players)
    .bind(is_host)
    .bind(stages)
    .bind(region)
    .bind(room.map(|r| r.code.as_str()))
    .bind(room.map(|r| r.mode.as_str()))
    .bind(room.map(|r| r.ports.as_slice()))
    .bind(room.and_then(|r| r.teams.as_deref()))
    .bind(room.and_then(|r| r.ruleset.as_ref()).map(|s| s.code.as_str()))
    .bind(room.and_then(|r| r.ruleset.as_ref()).map(|s| s.name.as_str()))
    .bind(room.and_then(|r| r.ruleset.as_ref()).map(|s| s.version))
    .bind(room.and_then(|r| r.ruleset.as_ref()).map(|s| s.hash.as_str()))
    .bind(room.and_then(|r| r.set.as_ref()).map(|s| s.id.as_str()))
    .bind(room.and_then(|r| r.set.as_ref()).map(|s| s.best_of))
    .bind(game)
    .bind(ladder)
    .bind(room.and_then(|r| r.tournament.as_deref()))
    .execute(pool)
    .await
    .map(|_| ())
}

/// Records a 2v2 match (best effort, as [`insert_match`]) with each player's pair (`pairs`, in
/// `players` order: 0 searched alone, else the same number for two who queued together;
/// `migrations/0029_twos.sql`), which the 2v2 rating reads.
pub async fn insert_twos_match(
    pool: &sqlx::PgPool,
    match_id: &str,
    players: &[Uuid],
    is_host: Uuid,
    stages: &[i16],
    region: &str,
    pairs: &[i16],
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO mm_matches (match_id, mode, players, is_host, stages, region, pairs)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (match_id) DO NOTHING",
    )
    .bind(match_id)
    .bind(crate::proto::Mode::Twos.as_u8() as i16)
    .bind(players)
    .bind(is_host)
    .bind(stages)
    .bind(region)
    .bind(pairs)
    .execute(pool)
    .await
    .map(|_| ())
}

/// A match mm made, as mm reads it back when it starts ([`recent_matches`]).
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RecentMatch {
    pub match_id: String,
    /// `Mode::as_u8`.
    pub mode: i16,
    pub players: Vec<Uuid>,
    pub is_host: Uuid,
    /// A room's game: the room.
    pub room_code: Option<String>,
    /// How long ago it was made, by the database's clock.
    pub age_ms: i64,
    /// The build of the game it is played on (empty for P+).
    pub game: String,
}

/// The matches made in the last `within` (oldest first): mm keeps its matches in memory, so after
/// a restart it reads back the ones whose sets may still be going on (`migrations/0020`).
pub async fn recent_matches(pool: &sqlx::PgPool, within: std::time::Duration) -> sqlx::Result<Vec<RecentMatch>> {
    sqlx::query_as(
        "SELECT match_id, mode, players, is_host, room_code,
                (extract(epoch FROM now() - created_at) * 1000)::bigint AS age_ms, game
           FROM mm_matches WHERE created_at > now() - make_interval(secs => $1)
          ORDER BY created_at",
    )
    .bind(within.as_secs_f64())
    .fetch_all(pool)
    .await
}

/// Saves the rooms mm had when it was stopped (`migrations/0025_mm_saved_rooms.sql`), for the next
/// mm to put back ([`take_saved_rooms`]).
pub async fn save_rooms(pool: &sqlx::PgPool, rooms: &serde_json::Value) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO mm_saved_rooms (id, saved_at, rooms) VALUES (1, now(), $1)
         ON CONFLICT (id) DO UPDATE SET saved_at = EXCLUDED.saved_at, rooms = EXCLUDED.rooms",
    )
    .bind(sqlx::types::Json(rooms))
    .execute(pool)
    .await?;
    Ok(())
}

/// The rooms the last mm saved ([`save_rooms`]) if it saved them in the last `within`, taken (one
/// mm puts them back once).
pub async fn take_saved_rooms(
    pool: &sqlx::PgPool,
    within: std::time::Duration,
) -> sqlx::Result<Option<serde_json::Value>> {
    let row: Option<(sqlx::types::Json<serde_json::Value>, bool)> = sqlx::query_as(
        "DELETE FROM mm_saved_rooms WHERE id = 1
         RETURNING rooms, saved_at > now() - make_interval(secs => $1) AS fresh",
    )
    .bind(within.as_secs_f64())
    .fetch_optional(pool)
    .await?;
    Ok(row.filter(|(_, fresh)| *fresh).map(|(rooms, _)| rooms.0))
}

/// Identity keys kept per account: older ones are deleted when a new one is recorded.
pub const CHAT_KEYS_KEPT: i64 = 20;

/// Records that `uid` used the chat identity key `key` (`hello.chatKey`): a new key is added, a
/// known one gets a new `last_seen`, and only the [`CHAT_KEYS_KEPT`] most recent stay.
/// Whether a Ranked set's player's game is connected to mm (`migrations/0016_ranked_seen.sql`) and,
/// if it stopped running while connected, since when (`stalled_since`, 0021): an older `at` than
/// the stored one changes nothing.
pub async fn record_ranked_presence(
    pool: &sqlx::PgPool,
    match_id: &str,
    uid: Uuid,
    online: bool,
    stalled_since: Option<DateTime<Utc>>,
    at: DateTime<Utc>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ranked_presence (match_id, uid, online, stalled_since, changed_at) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (match_id, uid) DO UPDATE
           SET online = EXCLUDED.online, stalled_since = EXCLUDED.stalled_since, changed_at = EXCLUDED.changed_at
          WHERE ranked_presence.changed_at < EXCLUDED.changed_at",
    )
    .bind(match_id)
    .bind(uid)
    .bind(online)
    .bind(stalled_since)
    .bind(at)
    .execute(pool)
    .await?;
    Ok(())
}

/// What a [`record_ranked_net_event`] records (`ranked_net_events`, 0027).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetEventKind {
    /// Nothing came from the player's game for a while.
    Silence,
    /// The round trip to the player's game jumped.
    Lag,
}

impl NetEventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NetEventKind::Silence => "silence",
            NetEventKind::Lag => "lag",
        }
    }
}

/// Trouble on a Ranked set's player's own connection to mm (`ranked_net_events`, 0027;
/// [`crate::ranked::NetTrouble`]). `peak_ms`/`base_ms`: a lag's highest and usual round trips.
#[allow(clippy::too_many_arguments)]
pub async fn record_ranked_net_event(
    pool: &sqlx::PgPool,
    match_id: &str,
    uid: Uuid,
    kind: NetEventKind,
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
    peak_ms: Option<i32>,
    base_ms: Option<i32>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ranked_net_events (match_id, uid, kind, started_at, ended_at, peak_ms, base_ms)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(match_id)
    .bind(uid)
    .bind(kind.as_str())
    .bind(started_at)
    .bind(ended_at)
    .bind(peak_ms)
    .bind(base_ms)
    .execute(pool)
    .await?;
    Ok(())
}

/// How a Ranked set's game ended as one player's own game said it (`ranked_game_results`): a later
/// word on the same game replaces it.
pub async fn record_ranked_game_result(
    pool: &sqlx::PgPool,
    match_id: &str,
    game_index: u32,
    uid: Uuid,
    winner: Option<Uuid>,
    end_method: &str,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO ranked_game_results (match_id, game_index, uid, winner, end_method, created_at)
         VALUES ($1, $2, $3, $4, $5, now())
         ON CONFLICT (match_id, game_index, uid)
         DO UPDATE SET winner = EXCLUDED.winner, end_method = EXCLUDED.end_method, created_at = EXCLUDED.created_at",
    )
    .bind(match_id)
    .bind(game_index as i32)
    .bind(uid)
    .bind(winner)
    .bind(end_method)
    .execute(pool)
    .await?;
    Ok(())
}

/// One player's game's word on its speed over an online game (`speed_reports`,
/// `crate::speed`). A second word on the same game from the same player is ignored.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedReportRecord {
    pub uid: Uuid,
    pub match_id: String,
    /// The match's mode (`ranked`, `unranked`, `direct`, ...), `room` for a room's game.
    pub mode: String,
    pub game_uid: String,
    pub set_game: Option<u32>,
    pub end_method: String,
    pub perf: crate::speed::GamePerf,
    pub app_version: String,
    pub platform: String,
    /// [`crate::client_engine::name`] and [`crate::client_engine::version`].
    pub engine: String,
    pub engine_version: String,
}

pub async fn record_speed_report(pool: &sqlx::PgPool, r: &SpeedReportRecord) -> sqlx::Result<()> {
    let d = r.perf.delay.as_ref();
    sqlx::query(
        "INSERT INTO speed_reports (uid, match_id, mode, game_uid, set_game, end_method, frames, fps, own_late,
                                    followed, peer_fps, slow, peer_slow, app_version, platform,
                                    delay, delay_profile, delay_asked, delay_fixed, rtt_start, ping, jitter,
                                    rollbacks, depth, rollback_ms, late_after_rollback, hitches, waits, wait_ms,
                                    resim_ms, engine, engine_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15,
                 $16, $17, $18, $19, $20, $21, $22, $23, $24, $25, $26, $27, $28, $29, $30, $31, $32)
         ON CONFLICT (game_uid, uid) DO NOTHING",
    )
    .bind(r.uid)
    .bind(&r.match_id)
    .bind(&r.mode)
    .bind(&r.game_uid)
    .bind(r.set_game.map(|g| g as i32))
    .bind(&r.end_method)
    .bind(r.perf.frames as i32)
    .bind(r.perf.fps as f32)
    .bind(r.perf.own_late as f32)
    .bind(r.perf.followed as f32)
    .bind(r.perf.peer_fps.map(|f| f as f32))
    .bind(r.perf.slow)
    .bind(r.perf.peer_slow)
    .bind(&r.app_version)
    .bind(&r.platform)
    .bind(d.map(|d| d.delay as i16))
    .bind(d.map(|d| d.delay_profile.as_str()))
    .bind(d.map(|d| d.delay_asked.as_str()))
    .bind(d.map(|d| d.delay_fixed))
    .bind(d.map(|d| d.rtt_start as f32))
    .bind(d.map(|d| d.ping as f32))
    .bind(d.map(|d| d.jitter as f32))
    .bind(d.map(|d| d.rollbacks as f32))
    .bind(d.map(|d| d.depth as f32))
    .bind(d.map(|d| d.rollback_ms as f32))
    .bind(d.map(|d| d.late_after_rollback as f32))
    .bind(d.map(|d| d.hitches as f32))
    .bind(d.map(|d| d.waits as i32))
    .bind(d.map(|d| d.wait_ms as f32))
    .bind(d.map(|d| d.resim_ms as f32))
    .bind(&r.engine)
    .bind(&r.engine_version)
    .execute(pool)
    .await?;
    Ok(())
}

/// An Unranked, Ranked or 2v2 ticket that ended (`queue_searches`, `pp-admin stats`).
#[derive(Debug, Clone, PartialEq)]
pub struct QueueSearchRecord {
    pub uid: Uuid,
    /// `Mode::name`: `unranked`, `ranked` or `twos`.
    pub mode: &'static str,
    /// From the ticket to its end.
    pub waited_ms: u32,
    pub matched: bool,
    /// 2v2: the search started again by itself after its group broke up.
    pub requeue: bool,
    /// mm's id of the ticket's build, as `mm_matches.game`: empty for Project+.
    pub game: String,
    /// Its Ranked ladder, as `mm_matches.ladder` (the same across a mod's releases): empty for P+.
    pub ladder: String,
    /// The part of the world the ticket came from (mm's `Loc::area`): empty when not known.
    pub area: &'static str,
}

/// Stored with the time it is written as its end (`ended_at`), a few milliseconds after it ended.
pub async fn record_queue_search(pool: &sqlx::PgPool, r: &QueueSearchRecord) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO queue_searches (uid, mode, waited_ms, matched, requeue, game, ladder, area)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(r.uid)
    .bind(r.mode)
    .bind(r.waited_ms.min(i32::MAX as u32) as i32)
    .bind(r.matched)
    .bind(r.requeue)
    .bind(&r.game)
    .bind(&r.ladder)
    .bind(r.area)
    .execute(pool)
    .await?;
    Ok(())
}

/// A waiting-room speed check (`speed_checks`, `crate::speed`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpeedCheckRecord {
    pub uid: Uuid,
    pub check: crate::speed::SpeedCheck,
    pub app_version: String,
    pub platform: String,
    /// As [`SpeedReportRecord::engine`].
    pub engine: String,
    pub engine_version: String,
}

pub async fn record_speed_check(pool: &sqlx::PgPool, r: &SpeedCheckRecord) -> sqlx::Result<()> {
    let windows: Vec<f32> = r.check.windows.iter().map(|w| *w as f32).collect();
    sqlx::query(
        "INSERT INTO speed_checks (uid, mode, windows, gaps, backend, app_version, platform, engine, engine_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(r.uid)
    .bind(&r.check.mode)
    .bind(&windows)
    .bind(r.check.gaps as i32)
    .bind(&r.check.backend)
    .bind(&r.app_version)
    .bind(&r.platform)
    .bind(&r.engine)
    .bind(&r.engine_version)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn record_chat_key(pool: &sqlx::PgPool, uid: Uuid, key: &[u8; 32]) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO chat_identity_keys (uid, public_key) VALUES ($1, $2)
         ON CONFLICT (uid, public_key) DO UPDATE SET last_seen = now()",
    )
    .bind(uid)
    .bind(&key[..])
    .execute(pool)
    .await?;
    sqlx::query(
        "DELETE FROM chat_identity_keys WHERE uid = $1 AND public_key NOT IN (
             SELECT public_key FROM chat_identity_keys WHERE uid = $1
              ORDER BY last_seen DESC, first_seen DESC LIMIT $2)",
    )
    .bind(uid)
    .bind(CHAT_KEYS_KEPT)
    .execute(pool)
    .await
    .map(|_| ())
}

/// The chat identity keys recorded for `uid`, most recent first.
pub async fn fetch_chat_keys(pool: &sqlx::PgPool, uid: Uuid) -> sqlx::Result<Vec<[u8; 32]>> {
    let rows: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT public_key FROM chat_identity_keys WHERE uid = $1 ORDER BY last_seen DESC")
            .bind(uid)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().filter_map(|k| k.try_into().ok()).collect())
}

/// A `chat-report` as mm stores it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewChatReport {
    pub reporter: Uuid,
    pub reported: Uuid,
    pub group_id: String,
    /// Cleaned (`chat::clean_text`).
    pub reason: String,
    /// `[{seq, text, raw, sig, verified}]` (`migrations/0006_chat.sql`).
    pub messages: serde_json::Value,
    pub verified: i32,
    pub total: i32,
}

/// Stores a report. A reporter or reported uid that is no account (any more) is stored as NULL
/// (the uid of a report comes from a peer).
pub async fn insert_chat_report(pool: &sqlx::PgPool, r: &NewChatReport) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO chat_reports (reporter, reported, group_id, reason, messages, verified, total)
         VALUES ((SELECT uid FROM users WHERE uid = $1), (SELECT uid FROM users WHERE uid = $2), $3, $4, $5, $6, $7)",
    )
    .bind(r.reporter)
    .bind(r.reported)
    .bind(&r.group_id)
    .bind(&r.reason)
    .bind(&r.messages)
    .bind(r.verified)
    .bind(r.total)
    .execute(pool)
    .await
    .map(|_| ())
}

// ---------------------------------------------------------------- rulesets

/// Rulesets kept on an account's recent list (`ruleset_recent`, `migrations/0008_rulesets.sql`).
pub const RECENT_RULESETS_KEPT: i64 = 10;

/// A published ruleset (`rulesets`): the ruleset with `version` and `by` filled (`by` is the
/// publisher's current display name, or the name they had when publishing once the account is
/// gone).
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedRuleset {
    pub code: String,
    pub owner: Option<Uuid>,
    pub lineage: Uuid,
    pub ruleset: crate::rules::Ruleset,
    pub hash: String,
    pub hidden: bool,
    pub created_at: DateTime<Utc>,
    /// Games played with this version (`ruleset_plays`).
    pub games: i64,
}

#[derive(sqlx::FromRow)]
struct RulesetRow {
    code: String,
    owner: Option<Uuid>,
    lineage: Uuid,
    version: i32,
    by: String,
    json: String,
    hash: String,
    hidden: bool,
    created_at: DateTime<Utc>,
    games: i64,
}

impl RulesetRow {
    fn into_published(self) -> sqlx::Result<PublishedRuleset> {
        let mut ruleset: crate::rules::Ruleset =
            serde_json::from_str(&self.json).map_err(|e| sqlx::Error::Decode(Box::new(e)))?;
        ruleset.version = self.version as u32;
        ruleset.by = self.by;
        Ok(PublishedRuleset {
            code: self.code,
            owner: self.owner,
            lineage: self.lineage,
            ruleset,
            hash: self.hash,
            hidden: self.hidden,
            created_at: self.created_at,
            games: self.games,
        })
    }
}

/// The columns of [`RulesetRow`], for `FROM rulesets r LEFT JOIN users u ON u.uid = r.owner`.
pub const RULESET_COLS: &str = "r.code, r.owner, r.lineage, r.version, \
     COALESCE(u.display_name, r.publisher_name) AS by, r.json, r.hash, r.hidden, r.created_at, \
     COALESCE((SELECT p.games FROM ruleset_plays p WHERE p.code = r.code), 0) AS games";

/// A published ruleset by its code (already normalized: [`crate::rules::parse_ruleset_code`]).
pub async fn fetch_ruleset(pool: &sqlx::PgPool, code: &str) -> sqlx::Result<Option<PublishedRuleset>> {
    let row: Option<RulesetRow> = sqlx::query_as(&format!(
        "SELECT {RULESET_COLS} FROM rulesets r LEFT JOIN users u ON u.uid = r.owner WHERE r.code = $1"
    ))
    .bind(code)
    .fetch_optional(pool)
    .await?;
    row.map(RulesetRow::into_published).transpose()
}

/// Rows of a `SELECT {RULESET_COLS} FROM rulesets r LEFT JOIN users u ...` query.
pub async fn fetch_rulesets_where(pool: &sqlx::PgPool, tail: &str, uid: Uuid) -> sqlx::Result<Vec<PublishedRuleset>> {
    let rows: Vec<RulesetRow> =
        sqlx::query_as(&format!("SELECT {RULESET_COLS} FROM rulesets r LEFT JOIN users u ON u.uid = r.owner {tail}"))
            .bind(uid)
            .fetch_all(pool)
            .await?;
    rows.into_iter().map(RulesetRow::into_published).collect()
}

/// The newest version of `lineage` after `version` that is not hidden: (code, version).
pub async fn newer_ruleset_version(
    pool: &sqlx::PgPool,
    lineage: Uuid,
    version: u32,
) -> sqlx::Result<Option<(String, i32)>> {
    sqlx::query_as(
        "SELECT code, version FROM rulesets WHERE lineage = $1 AND version > $2 AND NOT hidden
          ORDER BY version DESC LIMIT 1",
    )
    .bind(lineage)
    .bind(version as i32)
    .fetch_optional(pool)
    .await
}

/// The account's remembered ruleset (decision 11), `None` for P+ default.
pub async fn remembered_ruleset(pool: &sqlx::PgPool, uid: Uuid) -> sqlx::Result<Option<PublishedRuleset>> {
    let code: Option<String> = sqlx::query_scalar("SELECT code FROM remembered_rulesets WHERE uid = $1")
        .bind(uid)
        .fetch_optional(pool)
        .await?;
    match code {
        Some(code) => fetch_ruleset(pool, &code).await,
        None => Ok(None),
    }
}

/// Sets the remembered ruleset (`None`: P+ default). A code also goes to the top of the recent
/// list, which keeps the newest [`RECENT_RULESETS_KEPT`]. The code must exist (foreign key).
pub async fn set_remembered_ruleset(pool: &sqlx::PgPool, uid: Uuid, code: Option<&str>) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    match code {
        None => {
            sqlx::query("DELETE FROM remembered_rulesets WHERE uid = $1").bind(uid).execute(&mut *tx).await?;
        }
        Some(code) => {
            sqlx::query(
                "INSERT INTO remembered_rulesets (uid, code) VALUES ($1, $2)
                 ON CONFLICT (uid) DO UPDATE SET code = EXCLUDED.code, updated_at = now()",
            )
            .bind(uid)
            .bind(code)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO ruleset_recent (uid, code) VALUES ($1, $2)
                 ON CONFLICT (uid, code) DO UPDATE SET used_at = clock_timestamp()",
            )
            .bind(uid)
            .bind(code)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM ruleset_recent WHERE uid = $1 AND code NOT IN (
                     SELECT code FROM ruleset_recent WHERE uid = $1 ORDER BY used_at DESC LIMIT $2)",
            )
            .bind(uid)
            .bind(RECENT_RULESETS_KEPT)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await
}

/// The account's recently used rulesets, newest first, with when each was last used.
pub async fn recent_rulesets(pool: &sqlx::PgPool, uid: Uuid) -> sqlx::Result<Vec<(PublishedRuleset, DateTime<Utc>)>> {
    #[derive(sqlx::FromRow)]
    struct Row {
        #[sqlx(flatten)]
        r: RulesetRow,
        used_at: DateTime<Utc>,
    }
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {RULESET_COLS}, x.used_at FROM ruleset_recent x
           JOIN rulesets r ON r.code = x.code LEFT JOIN users u ON u.uid = r.owner
          WHERE x.uid = $1 ORDER BY x.used_at DESC"
    ))
    .bind(uid)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(|row| Ok((row.r.into_published()?, row.used_at))).collect()
}

/// Escapes `%`, `_` and `\` for a `LIKE` pattern (with the default `\` escape).
fn like_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The public list of rulesets (`GET /v1/rulesets`): of every ruleset (lineage) its newest version
/// that is not hidden, the most played first (that version's own games), then newest (`created_at`,
/// then `code`, both descending). `query` matches the name, the publisher's name and the code,
/// case-insensitively, anywhere in them. `game` keeps the rulesets of one game (`Ruleset::game`,
/// "" for Project+'s). `after` is the last row of the previous page (its games, `created_at` and
/// code); at most `limit` rows.
pub async fn browse_rulesets(
    pool: &sqlx::PgPool,
    query: Option<&str>,
    game: Option<&str>,
    after: Option<(i64, DateTime<Utc>, &str)>,
    limit: i64,
) -> sqlx::Result<Vec<PublishedRuleset>> {
    let pattern = query.map(|q| format!("%{}%", like_escape(q)));
    let rows: Vec<RulesetRow> = sqlx::query_as(&format!(
        "WITH latest AS (
             SELECT DISTINCT ON (lineage) code FROM rulesets WHERE NOT hidden ORDER BY lineage, version DESC),
         listed AS (
             SELECT {RULESET_COLS} FROM latest l
               JOIN rulesets r ON r.code = l.code LEFT JOIN users u ON u.uid = r.owner
              WHERE ($1::text IS NULL OR r.name ILIKE $1 OR COALESCE(u.display_name, r.publisher_name) ILIKE $1
                     OR r.code ILIKE $1)
                AND ($6::text IS NULL OR COALESCE(r.json::jsonb ->> 'game', '') = $6))
         SELECT * FROM listed
          WHERE $2::bigint IS NULL OR (games, created_at, code) < ($2, $3, $4)
          ORDER BY games DESC, created_at DESC, code DESC
          LIMIT $5"
    ))
    .bind(pattern)
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(after.map(|a| a.2.to_string()).unwrap_or_default())
    .bind(limit)
    .bind(game)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(RulesetRow::into_published).collect()
}

/// One more game played with the published ruleset `code` (mm, best effort): a version deleted
/// since (pp-admin) has no row and counts nothing.
pub async fn count_ruleset_game(pool: &sqlx::PgPool, code: &str) -> sqlx::Result<()> {
    sqlx::query("UPDATE ruleset_plays SET games = games + 1 WHERE code = $1").bind(code).execute(pool).await.map(|_| ())
}

/// How long a launcher search's pair holds its two players for each other on mm (docs/design/every-game.md §6): both
/// games boot and their players pick a character in that time; after it they search as anyone does.
pub const SEARCH_PAIR_HOLD: std::time::Duration = std::time::Duration::from_secs(180);

/// A pair of launcher searches accounts made (`migrations/0057_search_pairs.sql`): mm pairs their games'
/// searches with each other first, for [`SEARCH_PAIR_HOLD`] after it was made or until it ends.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct SearchPair {
    pub id: i64,
    pub uid_a: uuid::Uuid,
    pub uid_b: uuid::Uuid,
    /// `unranked` or `ranked`.
    pub mode: String,
    /// mm's id of the build, empty for Project+.
    pub game: String,
    /// Seconds since accounts made it (the database's clock).
    pub age_secs: f64,
    /// Ended early (`migrations/0058_search_pair_ends.sql`): a player cancelled, or their launcher could not hand
    /// the game off.
    pub ended: bool,
}

/// accounts: records a pair of launcher searches.
pub async fn insert_search_pair(
    pool: &sqlx::PgPool,
    uid_a: uuid::Uuid,
    uid_b: uuid::Uuid,
    mode: &str,
    game: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar("INSERT INTO search_pairs (uid_a, uid_b, mode, game) VALUES ($1, $2, $3, $4) RETURNING id")
        .bind(uid_a)
        .bind(uid_b)
        .bind(mode)
        .bind(game)
        .fetch_one(pool)
        .await
}

/// mm: the pairs made in the last [`SEARCH_PAIR_HOLD`] (the ones that still hold, or ended early), oldest first. A
/// restarted mm holds these for what is left of their hold, never older ones again.
pub async fn search_pairs_holding(pool: &sqlx::PgPool) -> sqlx::Result<Vec<SearchPair>> {
    sqlx::query_as::<_, SearchPair>(
        "SELECT id, uid_a, uid_b, mode, game, EXTRACT(EPOCH FROM now() - created_at)::float8 AS age_secs,          ended_at IS NOT NULL AS ended FROM search_pairs          WHERE created_at > now() - make_interval(secs => $1) ORDER BY id",
    )
    .bind(SEARCH_PAIR_HOLD.as_secs_f64())
    .fetch_all(pool)
    .await
}

/// accounts: ends the pairs of `uid` that still hold (the player cancelled, or the hand-off failed); how many.
pub async fn end_search_pairs(pool: &sqlx::PgPool, uid: uuid::Uuid) -> sqlx::Result<u64> {
    sqlx::query(
        "UPDATE search_pairs SET ended_at = now() WHERE (uid_a = $1 OR uid_b = $1) AND ended_at IS NULL          AND created_at > now() - make_interval(secs => $2)",
    )
    .bind(uid)
    .bind(SEARCH_PAIR_HOLD.as_secs_f64())
    .execute(pool)
    .await
    .map(|r| r.rows_affected())
}

/// accounts: deletes the pairs older than a day (mm reads only the last [`SEARCH_PAIR_HOLD`]).
pub async fn prune_search_pairs(pool: &sqlx::PgPool) -> sqlx::Result<u64> {
    sqlx::query("DELETE FROM search_pairs WHERE created_at < now() - interval '1 day'")
        .execute(pool)
        .await
        .map(|r| r.rows_affected())
}
