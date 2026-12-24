//! How long a search waits (`pp-admin stats`' table and the launcher's ETA, `GET /v1/rooms`'
//! `queueEta`): mm records every Unranked, Ranked and 2v2 ticket that ends (`queue_searches`);
//! tickets are joined into searches, and each UTC hour of the day gets the wait by which half of
//! its searches were matched, with the searches given up counted as still waiting when they
//! stopped. Each game's searches are its own (`queue_searches.game`): the ETA is Project+'s.
//!
//! The ETA is that of the player's own part of the world (`queue_searches.area`, bug report #1023):
//! most of the searches are North America's, matched in 10 seconds, while in the same two weeks
//! Europe waited 30 seconds and Australia 5 minutes, all of them shown North America's number.

use std::collections::HashMap;

use chrono::Duration;
use sqlx::PgPool;

/// Tickets of one player and mode with less than this between one's end and the next one's start
/// are one search: Slippi's client requeues with a new ticket 8-9 s after a match whose P2P
/// connect failed (mm's `FAILED_REQUEUE` is 12 s), and a player who cancels and searches again
/// at once is still after the same game.
pub const QUEUE_REJOIN_SECS: f64 = 12.0;
/// A 2v2 search that started again by itself after its group broke up (`requeue`) joins the
/// search before it from this far apart: the group's ready-up came between them.
pub const TWOS_REQUEUE_JOIN_SECS: f64 = 180.0;

/// One search as `stats` counts it: from its first ticket to the end of its last.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueSearch {
    pub uid: uuid::Uuid,
    /// `unranked`, `ranked` or `twos`.
    pub mode: String,
    pub started: chrono::DateTime<chrono::Utc>,
    /// Seconds.
    pub waited: f64,
    /// The last ticket was matched; otherwise the player gave up (cancelled, closed the game).
    pub matched: bool,
}

/// A `queue_searches` row: uid, mode, waited_ms, matched, requeue, ended_at.
pub type QueueSearchRow = (uuid::Uuid, String, i32, bool, bool, chrono::DateTime<chrono::Utc>);

/// Joins tickets into searches ([`QUEUE_REJOIN_SECS`], [`TWOS_REQUEUE_JOIN_SECS`]). `rows` in any
/// order.
pub fn join_queue_searches(mut rows: Vec<QueueSearchRow>) -> Vec<QueueSearch> {
    rows.sort_by(|a, b| (a.0, &a.1, a.5).cmp(&(b.0, &b.1, b.5)));
    let mut out: Vec<QueueSearch> = Vec::new();
    // The open search: its player and mode, its start and the end of its last ticket.
    let mut open: Option<(uuid::Uuid, String, chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)> = None;
    for (uid, mode, waited_ms, matched, requeue, ended) in rows {
        let started = ended - Duration::milliseconds(i64::from(waited_ms.max(0)));
        let joins = open.as_ref().is_some_and(|(u, m, _, end)| {
            let gap = (started - *end).num_milliseconds() as f64 / 1000.0;
            *u == uid && *m == mode && gap <= if requeue { TWOS_REQUEUE_JOIN_SECS } else { QUEUE_REJOIN_SECS }
        });
        let first = match open.take() {
            Some((_, _, s, _)) if joins => {
                out.pop(); // the search goes on: its earlier ticket's end is not its end
                s.min(started)
            }
            _ => started,
        };
        out.push(QueueSearch {
            uid,
            mode: mode.clone(),
            started: first,
            waited: (ended - first).num_milliseconds() as f64 / 1000.0,
            matched,
        });
        open = Some((uid, mode, first, ended));
    }
    out
}

/// The searches of the last `days` in one game: `game` is mm's id of a build (`cobalt-1.34`) or
/// a Ranked ladder (every release of a mod), empty for Project+ (`queue_searches.game`, 0060).
pub async fn queue_searches(pool: &PgPool, days: i64, game: &str) -> anyhow::Result<Vec<QueueSearch>> {
    let rows: Vec<QueueSearchRow> = sqlx::query_as(
        "SELECT uid, mode, waited_ms, matched, requeue, ended_at FROM queue_searches
          WHERE ended_at > now() - make_interval(days => $1::int) AND (game = $2 OR ladder = $2)",
    )
    .bind(days as i32)
    .bind(game)
    .fetch_all(pool)
    .await?;
    Ok(join_queue_searches(rows))
}

/// Each player's area: that of their newest search of the last `days` that has one, in any game and
/// mode. All their searches count for it, those from before mm wrote areas too.
pub async fn player_areas(pool: &PgPool, days: i64) -> anyhow::Result<HashMap<uuid::Uuid, String>> {
    let rows: Vec<(uuid::Uuid, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (uid) uid, area FROM queue_searches
          WHERE ended_at > now() - make_interval(days => $1::int) AND area <> ''
          ORDER BY uid, ended_at DESC",
    )
    .bind(days as i32)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Each game's searches of the last `days` (tickets joined into searches), by its Ranked ladder
/// (empty for Project+), the most first: `pp-admin stats`' list of games.
pub async fn searches_by_game(pool: &PgPool, days: i64) -> anyhow::Result<Vec<(String, usize)>> {
    let ladders: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT ladder FROM queue_searches WHERE ended_at > now() - make_interval(days => $1::int)",
    )
    .bind(days as i32)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for (ladder,) in ladders {
        let n = queue_searches(pool, days, &ladder).await?.len();
        out.push((ladder, n));
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(out)
}

/// The wait by which a share `q` of `searches` (seconds waited, matched) would have been matched,
/// with the searches given up counted as still waiting when they stopped (Kaplan-Meier): an
/// average of the matched ones alone leaves out the players who waited longest and left. None
/// when the share is never reached (too many gave up).
pub fn wait_quantile(searches: &[(f64, bool)], q: f64) -> Option<f64> {
    let mut s: Vec<(f64, bool)> = searches.to_vec();
    // At the same wait, matches before give-ups (the usual Kaplan-Meier order).
    s.sort_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
    let n = s.len();
    let mut waiting = 1.0;
    for (i, (w, matched)) in s.into_iter().enumerate() {
        if matched {
            waiting *= 1.0 - 1.0 / (n - i) as f64;
            if 1.0 - waiting >= q - 1e-9 {
                return Some(w);
            }
        }
    }
    None
}

/// One hour of the day (UTC) of one mode, over the days `stats` reads.
#[derive(Debug, Clone, PartialEq)]
pub struct HourWait {
    pub searches: usize,
    pub matched: usize,
    /// The median wait ([`wait_quantile`] 0.5): the estimate.
    pub median: Option<f64>,
    /// 3 in 4 searches were matched by then.
    pub p75: Option<f64>,
}

/// `searches` of `mode` by the UTC hour they started in.
pub fn hourly_waits(searches: &[QueueSearch], mode: &str) -> Vec<HourWait> {
    use chrono::Timelike;
    (0..24)
        .map(|h| {
            let s: Vec<(f64, bool)> = searches
                .iter()
                .filter(|s| s.mode == mode && s.started.hour() == h)
                .map(|s| (s.waited, s.matched))
                .collect();
            HourWait {
                searches: s.len(),
                matched: s.iter().filter(|x| x.1).count(),
                median: wait_quantile(&s, 0.5),
                p75: wait_quantile(&s, 0.75),
            }
        })
        .collect()
}

/// A median from fewer searches than this is not an estimate (`stats` prints `-`, `queueEta` is
/// null).
pub const MIN_SEARCHES: usize = 5;
/// The launcher's ETA says "10+ min" from this wait on (`queueEta` null), in seconds.
pub const ETA_MAX_SECS: f64 = 600.0;
/// An area's hour with fewer searches than this takes the hours around it in too
/// ([`EtaTable::of_area`]): a median of a handful jumps between 1 and 9 minutes from hour to hour.
pub const AREA_MIN_SEARCHES: usize = 30;
/// The days `queueEta` reads (`stats`' default).
pub const ETA_DAYS: i64 = 14;
/// How often accounts reads the searches again for `queueEta`.
pub const ETA_EVERY: std::time::Duration = std::time::Duration::from_secs(600);

/// An hour's ETA in whole seconds, as `stats` prints its ETA column (cut to the second): `None`
/// ("10+ min") when most of its searches gave up (`stats`' "never"), the median is
/// [`ETA_MAX_SECS`] or more, or the hour had under [`MIN_SEARCHES`] searches.
pub fn hour_eta(searches: usize, median: Option<f64>) -> Option<u32> {
    if searches < MIN_SEARCHES {
        return None;
    }
    median.filter(|&s| s < ETA_MAX_SECS).map(|s| s as u32)
}

/// Unranked's and Ranked's ETA for every UTC hour of the day ([`hour_eta`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EtaTable {
    pub unranked: [Option<u32>; 24],
    pub ranked: [Option<u32>; 24],
}

impl EtaTable {
    pub fn of(searches: &[QueueSearch]) -> EtaTable {
        let hours = |mode: &str| {
            let mut v = [None; 24];
            for (h, w) in hourly_waits(searches, mode).iter().enumerate() {
                v[h] = hour_eta(w.searches, w.median);
            }
            v
        };
        EtaTable { unranked: hours("unranked"), ranked: hours("ranked") }
    }

    /// The table of one area's searches: an hour with under [`AREA_MIN_SEARCHES`] is read together
    /// with the hour before and after it, then two, and so on up to the whole day.
    pub fn of_area(searches: &[QueueSearch]) -> EtaTable {
        use chrono::Timelike;
        let hours = |mode: &str| {
            let mut by_hour: [Vec<(f64, bool)>; 24] = Default::default();
            for s in searches.iter().filter(|s| s.mode == mode) {
                by_hour[s.started.hour() as usize % 24].push((s.waited, s.matched));
            }
            std::array::from_fn(|h| {
                let mut s = by_hour[h].clone();
                for d in 1..=12 {
                    if s.len() >= AREA_MIN_SEARCHES {
                        break;
                    }
                    s.extend(&by_hour[(h + d) % 24]);
                    if d < 12 {
                        s.extend(&by_hour[(h + 24 - d) % 24]);
                    }
                }
                hour_eta(s.len(), wait_quantile(&s, 0.5))
            })
        };
        EtaTable { unranked: hours("unranked"), ranked: hours("ranked") }
    }

    /// The ETA of the UTC hour `now` is in.
    pub fn at(&self, now: chrono::DateTime<chrono::Utc>) -> common::rooms::QueueEta {
        use chrono::Timelike;
        let h = now.hour() as usize % 24;
        common::rooms::QueueEta { unranked: self.unranked[h], ranked: self.ranked[h] }
    }
}

/// Everyone's [`EtaTable`], each area's, and which area each player is in ([`player_areas`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EtaTables {
    pub all: EtaTable,
    pub areas: HashMap<String, EtaTable>,
    pub players: HashMap<uuid::Uuid, String>,
}

impl EtaTables {
    pub fn of(searches: &[QueueSearch], players: HashMap<uuid::Uuid, String>) -> EtaTables {
        let mut by_area: HashMap<&str, Vec<QueueSearch>> = HashMap::new();
        for s in searches {
            if let Some(area) = players.get(&s.uid) {
                by_area.entry(area).or_default().push(s.clone());
            }
        }
        let areas = by_area.into_iter().map(|(a, s)| (a.to_string(), EtaTable::of_area(&s))).collect();
        EtaTables { all: EtaTable::of(searches), areas, players }
    }

    /// The ETA of `uid` in the UTC hour `now` is in: their area's; everyone's for a player whose
    /// area is not known (no search in the last [`ETA_DAYS`] that mm could place).
    pub fn at(&self, uid: &uuid::Uuid, now: chrono::DateTime<chrono::Utc>) -> common::rooms::QueueEta {
        match self.players.get(uid) {
            // An area without one search of Project+: nothing to tell from, "10+ min".
            Some(area) => self.areas.get(area).map(|t| t.at(now)).unwrap_or_default(),
            None => self.all.at(now),
        }
    }
}

/// accounts' [`EtaTables`] of the last [`ETA_DAYS`], read again every [`ETA_EVERY`] by
/// [`eta_watcher`], never by a request: `GET /v1/rooms` only picks the current hour from it.
#[derive(Default)]
pub struct EtaCache {
    tables: std::sync::RwLock<Option<EtaTables>>,
}

impl EtaCache {
    /// The current hour's ETA for the player `uid`; `None` until the searches were first read.
    pub fn now(&self, uid: &uuid::Uuid, now: chrono::DateTime<chrono::Utc>) -> Option<common::rooms::QueueEta> {
        self.tables.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|t| t.at(uid, now))
    }

    pub fn set(&self, tables: EtaTables) {
        *self.tables.write().unwrap_or_else(|e| e.into_inner()) = Some(tables);
    }

    /// Reads the searches and replaces the table: Project+'s alone, so the few and long searches
    /// of the other games do not move its ETA.
    pub async fn refresh(&self, pool: &PgPool) -> anyhow::Result<()> {
        let searches = queue_searches(pool, ETA_DAYS, "").await?;
        let players = player_areas(pool, ETA_DAYS).await?;
        self.set(EtaTables::of(&searches, players));
        Ok(())
    }
}

/// Refreshes `cache` now and then every [`ETA_EVERY`]; a failed read keeps the last table.
pub async fn eta_watcher(pool: PgPool, cache: std::sync::Arc<EtaCache>) {
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(120), cache.refresh(&pool)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("reading the queue searches for queueEta failed: {e}"),
            Err(_) => tracing::warn!("reading the queue searches for queueEta timed out"),
        }
        tokio::time::sleep(ETA_EVERY).await;
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    /// A player no area is known of.
    const ANYONE: uuid::Uuid = uuid::Uuid::nil();

    fn at(secs: i64) -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 9, 20, 0, 0).unwrap() + Duration::seconds(secs)
    }

    #[test]
    fn a_failed_connect_requeue_is_one_search() {
        let a = uuid::Uuid::from_u128(1);
        let b = uuid::Uuid::from_u128(2);
        let rows = vec![
            // a: matched after 30 s at t=30, the connect failed, searched again at 39, matched at 59.
            (a, "ranked".into(), 30_000, true, false, at(30)),
            (a, "ranked".into(), 20_000, true, false, at(59)),
            // a again 10 minutes later (after a game): a new search.
            (a, "ranked".into(), 5_000, true, false, at(660)),
            // b in Unranked at the same time: its own search; gave up after 90 s.
            (b, "unranked".into(), 90_000, false, false, at(100)),
            // a 2v2 group that broke up: the requeue a minute later joins it.
            (b, "twos".into(), 40_000, true, false, at(1000)),
            (b, "twos".into(), 15_000, true, true, at(1075)),
        ];
        let s = join_queue_searches(rows);
        let got: Vec<(&str, f64, bool)> = s.iter().map(|s| (s.mode.as_str(), s.waited, s.matched)).collect();
        assert_eq!(
            got,
            vec![("ranked", 59.0, true), ("ranked", 5.0, true), ("twos", 115.0, true), ("unranked", 90.0, false)]
        );
        assert_eq!(s[0].started, at(0));
    }

    #[test]
    fn a_replaced_ticket_overlapping_the_next_is_one_search() {
        let a = uuid::Uuid::from_u128(1);
        // The newer ticket started at 50 and ended the older (started at 0) at 50.5.
        let s = join_queue_searches(vec![
            (a, "unranked".into(), 50_500, false, false, at(50) + Duration::milliseconds(500)),
            (a, "unranked".into(), 20_000, true, false, at(70)),
        ]);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].waited, s[0].matched), (70.0, true));
    }

    #[test]
    fn give_ups_count_as_still_waiting() {
        // Matched at 10, 20, 30; two left at 5 s and two at 100 s.
        let s = [(10.0, true), (20.0, true), (30.0, true), (5.0, false), (5.0, false), (100.0, false), (100.0, false)];
        // Of the 5 still there after 5 s, 3 are matched by 30 s: 60%.
        assert_eq!(wait_quantile(&s, 0.2), Some(10.0));
        assert_eq!(wait_quantile(&s, 0.5), Some(30.0));
        assert_eq!(wait_quantile(&s, 0.75), None);
        assert_eq!(wait_quantile(&[], 0.5), None);
        // The matched alone would say 20 s.
        assert_eq!(wait_quantile(&[(10.0, true), (20.0, true), (30.0, true)], 0.5), Some(20.0));
    }

    #[test]
    fn the_eta_is_the_hours_median_unless_most_gave_up_or_it_is_long_or_few() {
        let hour = |h: u32, secs: i64| Utc.with_ymd_and_hms(2026, 11, 9, h, 0, 0).unwrap() + Duration::seconds(secs);
        let search = |mode: &str, h: u32, waited: f64, matched: bool| QueueSearch {
            uid: ANYONE,
            mode: mode.into(),
            started: hour(h, 0),
            waited,
            matched,
        };
        let mut s = Vec::new();
        // 21 UTC: Unranked matched at 10..50 s (median 30); in Ranked 3 of 5 gave up ("never").
        for w in [10.0, 20.0, 30.0, 40.0, 50.0] {
            s.push(search("unranked", 21, w, true));
        }
        for (w, m) in [(10.0, true), (20.0, true), (30.0, false), (40.0, false), (50.0, false)] {
            s.push(search("ranked", 21, w, m));
        }
        // 3 UTC: Unranked has under 5 searches; Ranked's median is 10 minutes.
        for w in [5.0, 6.0, 7.0, 8.0] {
            s.push(search("unranked", 3, w, true));
        }
        for w in [500.0, 550.0, 600.0, 650.0, 700.0] {
            s.push(search("ranked", 3, w, true));
        }
        // 4 UTC: Ranked's median just under 10 minutes, cut to the second.
        for w in [590.0, 599.9, 599.9, 650.0, 700.0] {
            s.push(search("ranked", 4, w, true));
        }
        let t = EtaTable::of(&s);
        let at = |h: u32| t.at(hour(h, 1800));
        assert_eq!(at(21), common::rooms::QueueEta { unranked: Some(30), ranked: None });
        assert_eq!(at(3), common::rooms::QueueEta { unranked: None, ranked: None });
        assert_eq!(at(4).ranked, Some(599));
        assert_eq!(at(12), common::rooms::QueueEta::default(), "no searches");
        assert_eq!(serde_json::to_value(at(21)).unwrap(), serde_json::json!({"unranked": 30, "ranked": null}));

        let cache = EtaCache::default();
        assert_eq!(cache.now(&ANYONE, hour(21, 0)), None, "not read yet");
        cache.set(EtaTables::of(&s, HashMap::new()));
        assert_eq!(cache.now(&ANYONE, hour(21, 0)).unwrap().unranked, Some(30));
    }

    #[test]
    fn each_player_gets_the_eta_of_their_own_area() {
        let hour = |h: u32| Utc.with_ymd_and_hms(2026, 12, 24, h, 0, 0).unwrap();
        let [na, sydney, perth, lagos, new] = [1, 2, 3, 4, 5].map(uuid::Uuid::from_u128);
        let search = |uid, mode: &str, h, waited, matched| QueueSearch {
            uid,
            mode: mode.into(),
            started: hour(h),
            waited,
            matched,
        };
        let mut s = Vec::new();
        for i in 0..200 {
            s.push(search(na, "unranked", 8, 5.0 + f64::from(i % 10), true));
            s.push(search(na, "ranked", 8, 5.0 + f64::from(i % 10), true));
        }
        // Oceania at 08: 30 searches of 5 minutes, enough for the hour alone.
        for i in 0..30 {
            s.push(search(if i % 2 == 0 { sydney } else { perth }, "unranked", 8, 300.0, true));
        }
        // At 20 only 4, of 10 s: read with the hours around until there are 30.
        for _ in 0..4 {
            s.push(search(perth, "unranked", 20, 10.0, true));
        }
        // In Ranked most of them gave up.
        for i in 0..9 {
            s.push(search(sydney, "ranked", 8, 200.0, i < 2));
        }
        let areas = [(na, "na"), (sydney, "oceania"), (perth, "oceania"), (lagos, "africa")];
        let t = EtaTables::of(&s, areas.map(|(u, a)| (u, a.to_string())).into());
        assert_eq!(t.at(&na, hour(8)), common::rooms::QueueEta { unranked: Some(9), ranked: Some(9) });
        for player in [sydney, perth] {
            assert_eq!(t.at(&player, hour(8)), common::rooms::QueueEta { unranked: Some(300), ranked: None });
            assert_eq!(t.at(&player, hour(20)).unranked, Some(300));
        }
        // Nobody of the area has searched in Project+: "10+ min", not North America's.
        assert_eq!(t.at(&lagos, hour(8)), common::rooms::QueueEta::default());
        // Never searched: everyone's.
        assert_eq!(t.at(&new, hour(8)), t.all.at(hour(8)));
        assert!(t.at(&new, hour(8)).unranked.unwrap() < 20);
    }
}
