//! A search of several games from the launcher (docs/design/every-game.md §5; Sarah's board, 2026-12-07: "i like
//! (a), where you just wait in the launcher and you're brought into the first game that succeeds. if you queue just
//! one game, or if you're just queuing from the in-game UI, nothing changes").
//!
//! The launcher asks for Unranked or Ranked in a list of games (`POST /v1/me/search`) and waits in the launcher, its
//! game closed. accounts pairs two searches whose lists meet: the first game of the older search's list that the
//! other has, and in Ranked a rating gap the band allows (Ranked's own rule, mm's `ranked_band`: 150 points, 50 more
//! every 10 s of the longer wait). The pair goes into `search_pairs` (`migrations/0057_search_pairs.sql`) and both
//! launchers are told (`search-found` on the social stream): each starts that game's search, its player picks a
//! character on its CSS, and mm pairs the two with each other first (its reserved pair). A search that waits
//! [`MAX_WAIT`], or whose launcher is gone, ends.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::api::current_user;
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// The most games a search names.
pub const MAX_GAMES: usize = 16;
/// How long a search waits at most.
pub const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
/// Ranked's band: points apart at first, more each step of the longer wait (mm's `ranked_band`).
const RANKED_BAND: f64 = 150.0;
const RANKED_BAND_STEP: f64 = 50.0;
const RANKED_BAND_INTERVAL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct Entry {
    pub uid: Uuid,
    pub display_name: String,
    pub connect_code: String,
    /// `unranked` or `ranked`.
    pub mode: String,
    /// mm's ids of the games, the player's order (`pplus` for Project+).
    pub games: Vec<String>,
    /// Ranked: the player's rating in each of `games`.
    pub ratings: Vec<f64>,
    pub since: Instant,
}

impl Entry {
    fn rating(&self, game: &str) -> f64 {
        self.games.iter().position(|g| g == game).and_then(|i| self.ratings.get(i).copied()).unwrap_or(1500.0)
    }
}

/// Two searches paired, and the game they play.
#[derive(Debug, Clone)]
pub struct Pair {
    pub a: Entry,
    pub b: Entry,
    pub game: String,
}

#[derive(Default)]
pub struct SearchBook {
    entries: Mutex<Vec<Entry>>,
}

impl SearchBook {
    /// Starts (or replaces) a player's search.
    pub fn start(&self, e: Entry) {
        let mut v = self.entries.lock().unwrap();
        v.retain(|x| x.uid != e.uid);
        v.push(e);
    }

    /// Ends a player's search; whether there was one.
    pub fn cancel(&self, uid: Uuid) -> bool {
        let mut v = self.entries.lock().unwrap();
        let n = v.len();
        v.retain(|x| x.uid != uid);
        v.len() != n
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ends the searches that waited too long or whose launcher is not connected; their players.
    pub fn sweep(&self, now: Instant, connected: impl Fn(Uuid) -> bool) -> Vec<Uuid> {
        let mut v = self.entries.lock().unwrap();
        let (gone, kept): (Vec<Entry>, Vec<Entry>) =
            v.drain(..).partition(|e| now.saturating_duration_since(e.since) >= MAX_WAIT || !connected(e.uid));
        *v = kept;
        gone.into_iter().map(|e| e.uid).collect()
    }

    /// Pairs the searches until no pair is possible: oldest first; with it the later search that has one of its games
    /// (its first such) and, in Ranked, the closest rating within the band.
    pub fn pair(&self, now: Instant) -> Vec<Pair> {
        let mut v = self.entries.lock().unwrap();
        let mut out = Vec::new();
        'again: loop {
            for i in 0..v.len() {
                let mut best: Option<(usize, String, f64)> = None;
                for j in i + 1..v.len() {
                    let (a, b) = (&v[i], &v[j]);
                    if a.mode != b.mode || a.uid == b.uid {
                        continue;
                    }
                    let Some(game) = a.games.iter().find(|g| b.games.contains(g)) else { continue };
                    let gap = if a.mode == "ranked" { (a.rating(game) - b.rating(game)).abs() } else { 0.0 };
                    if a.mode == "ranked" {
                        let longer = now.saturating_duration_since(a.since.min(b.since));
                        let steps = (longer.as_secs_f64() / RANKED_BAND_INTERVAL.as_secs_f64()).floor();
                        if gap > RANKED_BAND + RANKED_BAND_STEP * steps {
                            continue;
                        }
                    }
                    if best.as_ref().is_none_or(|(_, _, g)| gap < *g) {
                        best = Some((j, game.clone(), gap));
                    }
                }
                if let Some((j, game, _)) = best {
                    let b = v.remove(j);
                    let a = v.remove(i);
                    out.push(Pair { a, b, game });
                    continue 'again;
                }
            }
            break;
        }
        out
    }
}

#[derive(Debug, Deserialize)]
pub struct SearchReq {
    pub mode: String,
    pub games: Vec<String>,
}

/// `POST /v1/me/search {mode, games}`: starts the player's search of several games (`mode` `unranked` or `ranked`,
/// `games` mm's ids, `pplus` for Project+). 400 for another mode, no game or too many; 409 without a connect code.
pub async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SearchReq>,
) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    if req.mode != "unranked" && req.mode != "ranked" {
        return Err(ApiError::bad_request("invalid", "A search is Unranked or Ranked."));
    }
    let mut games: Vec<String> = Vec::new();
    for g in req.games {
        let ok = !g.is_empty() && g.len() <= 64 && g.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c));
        if ok && !games.contains(&g) {
            games.push(g);
        }
    }
    if games.is_empty() || games.len() > MAX_GAMES {
        return Err(ApiError::bad_request("invalid", "A search names 1 to 16 games."));
    }
    let Some(code) = user.connect_code.clone() else {
        return Err(ApiError::new(axum::http::StatusCode::CONFLICT, "no_code", "Set up online play first."));
    };
    let mut ratings = Vec::new();
    if req.mode == "ranked" {
        for g in &games {
            let game = if g == "pplus" { crate::ranked::PPLUS } else { g.as_str() };
            ratings.push(crate::ranked::standing(&state.pool, user.uid, game).await?.rating);
        }
    }
    state.search.start(Entry {
        uid: user.uid,
        display_name: user.display_name.clone(),
        connect_code: code,
        mode: req.mode,
        games,
        ratings,
        since: Instant::now(),
    });
    pair_now(&state).await;
    Ok(Json(json!({"ok": true})))
}

/// `DELETE /v1/me/search`: ends the player's search.
pub async fn cancel(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    let had = state.search.cancel(user.uid);
    Ok(Json(json!({"ok": true, "cancelled": had})))
}

/// Pairs what can be paired: records each pair for mm and tells both launchers (`search-found`).
pub async fn pair_now(state: &AppState) {
    for p in state.search.pair(Instant::now()) {
        let game = if p.game == "pplus" { "" } else { p.game.as_str() };
        if let Err(e) = common::db::insert_search_pair(&state.pool, p.a.uid, p.b.uid, &p.a.mode, game).await {
            // Not recorded: mm would not hold them together. Both search again as before.
            tracing::warn!("recording a search pair failed: {e}");
            state.search.start(p.a);
            state.search.start(p.b);
            continue;
        }
        tracing::info!(a = %p.a.uid, b = %p.b.uid, mode = %p.a.mode, game = %p.game, "launcher search paired");
        for (me, them) in [(&p.a, &p.b), (&p.b, &p.a)] {
            let event = json!({
                "type": "search-found",
                "mode": me.mode,
                "game": p.game,
                "opponent": {"uid": them.uid, "displayName": them.display_name, "connectCode": them.connect_code},
            });
            state.social.notify(&me.uid.to_string(), event.to_string());
        }
    }
}

/// Every second: pairs, and ends the searches that waited too long or whose launcher left (`search-ended`).
pub async fn ticker(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        every.tick().await;
        if state.search.is_empty() {
            continue;
        }
        let social = state.social.clone();
        for uid in state.search.sweep(Instant::now(), |u| !social.connected(&[u]).is_empty()) {
            social.notify(&uid.to_string(), json!({"type": "search-ended"}).to_string());
        }
        pair_now(&state).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(mode: &str, games: &[&str], ratings: &[f64], since: Instant) -> Entry {
        Entry {
            uid: Uuid::new_v4(),
            display_name: "p".into(),
            connect_code: "P#1".into(),
            mode: mode.into(),
            games: games.iter().map(|g| g.to_string()).collect(),
            ratings: ratings.to_vec(),
            since,
        }
    }

    #[test]
    fn pairs_searches_whose_games_meet_in_the_older_ones_order() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("unranked", &["pplus", "rex-0.5"], &[], t0);
        let b = entry("unranked", &["cobalt-1.34"], &[], t0);
        let c = entry("unranked", &["rex-0.5", "pplus"], &[], t0);
        let d = entry("ranked", &["pplus"], &[1500.0], t0);
        for e in [&a, &b, &c, &d] {
            book.start(e.clone());
        }
        let pairs = book.pair(t0);
        assert_eq!(pairs.len(), 1);
        assert_eq!((pairs[0].a.uid, pairs[0].b.uid, pairs[0].game.as_str()), (a.uid, c.uid, "pplus"));
        // Cobalt alone and Ranked alone wait.
        assert_eq!(book.len(), 2);
    }

    #[test]
    fn ranked_pairs_within_the_band_widening_with_the_wait() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("ranked", &["rex-0.5"], &[1400.0], t0);
        let b = entry("ranked", &["rex-0.5"], &[1700.0], t0);
        book.start(a.clone());
        book.start(b.clone());
        assert!(book.pair(t0).is_empty(), "300 apart");
        assert!(book.pair(t0 + Duration::from_secs(25)).is_empty(), "band 250 after 20 s");
        assert_eq!(book.pair(t0 + Duration::from_secs(31)).len(), 1, "band 300 after 30 s");
    }

    #[test]
    fn a_search_ends_after_its_wait_or_without_its_launcher() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("unranked", &["pplus"], &[], t0);
        let b = entry("unranked", &["rex-0.5"], &[], t0);
        book.start(a.clone());
        book.start(b.clone());
        assert_eq!(book.sweep(t0, |u| u == a.uid), vec![b.uid]);
        assert_eq!(book.sweep(t0 + MAX_WAIT, |_| true), vec![a.uid]);
        assert!(book.is_empty());
        // Another search of the same player replaces the first.
        book.start(a.clone());
        book.start(Entry { games: vec!["rex-0.5".into()], ..a.clone() });
        assert_eq!(book.len(), 1);
        assert!(book.cancel(a.uid) && !book.cancel(a.uid));
    }
}
