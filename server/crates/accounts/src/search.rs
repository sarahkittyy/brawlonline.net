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
//! [`MAX_WAIT`], or whose launcher is gone for [`GONE_GRACE`], ends.
//!
//! The launcher asks `GET /v1/me/search` now and then and when its social stream comes back, so a `search-found` or
//! `search-ended` sent while the stream was down is not lost. `DELETE /v1/me/search` (a cancel, or a launcher that
//! could not hand its game off) also ends the player's pair on mm (`search_pairs.ended_at`): both search with anyone.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use common::rooms::RankedBand;

use crate::api::current_user;
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// The most games a search names.
pub const MAX_GAMES: usize = 16;
/// How long a search waits at most.
pub const MAX_WAIT: Duration = Duration::from_secs(15 * 60);
/// How long a search outlives its launcher's social stream (a blip, a reconnect). Meanwhile it is not paired: its
/// launcher would not hear of it.
pub const GONE_GRACE: Duration = Duration::from_secs(30);
/// How long a pair's `search-found` is kept for `GET /v1/me/search`.
pub const FOUND_KEPT: Duration = Duration::from_secs(60);
/// How often old `search_pairs` rows are deleted.
const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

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
    /// Since when its launcher's social stream has been gone, if it is.
    pub gone_since: Option<Instant>,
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
    /// Each paired player's `search-found`, for [`FOUND_KEPT`] (`GET /v1/me/search`).
    found: Mutex<HashMap<Uuid, (Instant, serde_json::Value)>>,
}

/// A player's search as `GET /v1/me/search` tells it.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchState {
    Searching,
    /// Paired lately: the `search-found` event.
    Found(serde_json::Value),
    None,
}

impl SearchBook {
    /// Starts (or replaces) a player's search.
    pub fn start(&self, e: Entry) {
        let mut v = self.entries.lock().unwrap();
        v.retain(|x| x.uid != e.uid);
        self.found.lock().unwrap().remove(&e.uid);
        v.push(e);
    }

    /// Ends a player's search (and forgets their last pair); whether there was a search.
    pub fn cancel(&self, uid: Uuid) -> bool {
        let mut v = self.entries.lock().unwrap();
        let n = v.len();
        v.retain(|x| x.uid != uid);
        self.found.lock().unwrap().remove(&uid);
        v.len() != n
    }

    /// Keeps a paired player's `search-found` for [`FOUND_KEPT`].
    pub fn found(&self, uid: Uuid, now: Instant, event: serde_json::Value) {
        let mut f = self.found.lock().unwrap();
        f.retain(|_, (at, _)| now.saturating_duration_since(*at) < FOUND_KEPT);
        f.insert(uid, (now, event));
    }

    /// A player's search now: searching, paired lately (its event), or neither.
    pub fn state(&self, uid: Uuid, now: Instant) -> SearchState {
        if self.entries.lock().unwrap().iter().any(|e| e.uid == uid) {
            return SearchState::Searching;
        }
        match self.found.lock().unwrap().get(&uid) {
            Some((at, ev)) if now.saturating_duration_since(*at) < FOUND_KEPT => SearchState::Found(ev.clone()),
            _ => SearchState::None,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Notes whose launchers are connected, and ends the searches that waited too long or whose launcher has been
    /// gone for [`GONE_GRACE`]; their players.
    pub fn sweep(&self, now: Instant, connected: impl Fn(Uuid) -> bool) -> Vec<Uuid> {
        let mut v = self.entries.lock().unwrap();
        for e in v.iter_mut() {
            e.gone_since = if connected(e.uid) { None } else { Some(e.gone_since.unwrap_or(now)) };
        }
        let (gone, kept): (Vec<Entry>, Vec<Entry>) = v.drain(..).partition(|e| {
            now.saturating_duration_since(e.since) >= MAX_WAIT
                || e.gone_since.is_some_and(|t| now.saturating_duration_since(t) >= GONE_GRACE)
        });
        *v = kept;
        gone.into_iter().map(|e| e.uid).collect()
    }

    /// Pairs the searches until no pair is possible: oldest first; with it the later search that has one of its games
    /// (its first such) and, in Ranked, the closest rating within mm's band. A search whose launcher is gone waits.
    pub fn pair(&self, now: Instant, band: RankedBand) -> Vec<Pair> {
        let mut v = self.entries.lock().unwrap();
        let mut out = Vec::new();
        'again: loop {
            for i in 0..v.len() {
                if v[i].gone_since.is_some() {
                    continue;
                }
                let mut best: Option<(usize, String, f64)> = None;
                for j in i + 1..v.len() {
                    let (a, b) = (&v[i], &v[j]);
                    if a.mode != b.mode || a.uid == b.uid || b.gone_since.is_some() {
                        continue;
                    }
                    let Some(game) = a.games.iter().find(|g| b.games.contains(g)) else { continue };
                    let gap = if a.mode == "ranked" { (a.rating(game) - b.rating(game)).abs() } else { 0.0 };
                    if a.mode == "ranked" {
                        let longer = now.saturating_duration_since(a.since.min(b.since));
                        let steps =
                            if band.step_secs > 0.0 { (longer.as_secs_f64() / band.step_secs).floor() } else { 0.0 };
                        if gap > band.band + band.step * steps {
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
/// `games` mm's ids, `pplus` for Project+). 400 for another mode, no game or too many; 409 without a connect code,
/// and for Ranked during a Ranked cooldown (`cooldown`, as mm refuses a Ranked search then). The player's earlier
/// pair, if it still holds on mm, ends.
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
        let now = chrono::Utc::now();
        let mm_user = common::db::fetch_mm_user(&state.pool, user.uid).await?;
        if let Some(left) = mm_user.as_ref().and_then(|u| u.ranked_cooldown(now)) {
            let text = format!("Ranked cooldown: {}.", common::cooldown::left_in_words(left));
            return Err(ApiError::new(axum::http::StatusCode::CONFLICT, "cooldown", text));
        }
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
        gone_since: None,
    });
    end_pairs(&state, user.uid).await;
    pair_now(&state).await;
    Ok(Json(json!({"ok": true})))
}

/// `DELETE /v1/me/search`: ends the player's search, and their pair on mm if it still holds (a cancel right as it
/// was paired, or a launcher that could not hand its game off): both then search with anyone.
pub async fn cancel(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    let had = state.search.cancel(user.uid);
    let ended = end_pairs(&state, user.uid).await;
    Ok(Json(json!({"ok": true, "cancelled": had, "pairEnded": ended > 0})))
}

/// `GET /v1/me/search`: the player's search now, `{"state": "searching"}`, `{"state": "found", "found": <the
/// search-found event>}` (paired in the last minute) or `{"state": "none"}`. The launcher asks it now and then, so
/// a `search-found` or `search-ended` sent while its social stream was down is not lost.
pub async fn status(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    Ok(Json(match state.search.state(user.uid, Instant::now()) {
        SearchState::Searching => json!({"state": "searching"}),
        SearchState::Found(ev) => json!({"state": "found", "found": ev}),
        SearchState::None => json!({"state": "none"}),
    }))
}

/// Ends the player's pairs that still hold on mm; how many.
async fn end_pairs(state: &AppState, uid: Uuid) -> u64 {
    match common::db::end_search_pairs(&state.pool, uid).await {
        Ok(n) => {
            if n > 0 {
                tracing::info!(%uid, "launcher search pair ended");
            }
            n
        }
        Err(e) => {
            tracing::warn!("ending a search pair failed: {e}");
            0
        }
    }
}

/// mm's Ranked band (its status), mm's defaults while it does not answer.
async fn ranked_band(state: &AppState) -> RankedBand {
    match state.mm_status.get().await {
        Ok(s) => s.ranked_band.unwrap_or_default(),
        Err(_) => RankedBand::default(),
    }
}

/// Pairs what can be paired: records each pair for mm and tells both launchers (`search-found`).
pub async fn pair_now(state: &AppState) {
    if state.search.is_empty() {
        return;
    }
    let band = ranked_band(state).await;
    let now = Instant::now();
    for p in state.search.pair(now, band) {
        let game = if p.game == "pplus" { "" } else { p.game.as_str() };
        let id = match common::db::insert_search_pair(&state.pool, p.a.uid, p.b.uid, &p.a.mode, game).await {
            Ok(id) => id,
            Err(e) => {
                // Not recorded: mm would not hold them together. Both search again as before.
                tracing::warn!("recording a search pair failed: {e}");
                state.search.start(p.a);
                state.search.start(p.b);
                continue;
            }
        };
        tracing::info!(a = %p.a.uid, b = %p.b.uid, mode = %p.a.mode, game = %p.game, "launcher search paired");
        for (me, them) in [(&p.a, &p.b), (&p.b, &p.a)] {
            let event = json!({
                "type": "search-found",
                "pair": id,
                "mode": me.mode,
                "game": p.game,
                "opponent": {"uid": them.uid, "displayName": them.display_name, "connectCode": them.connect_code},
            });
            state.social.notify(&me.uid.to_string(), event.to_string());
            state.search.found(me.uid, now, event);
        }
    }
}

/// Every second: pairs, and ends the searches that waited too long or whose launcher left (`search-ended`). Every
/// hour: deletes the old `search_pairs` rows.
pub async fn ticker(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut pruned: Option<Instant> = None;
    loop {
        every.tick().await;
        if pruned.is_none_or(|t| t.elapsed() >= PRUNE_EVERY) {
            pruned = Some(Instant::now());
            match common::db::prune_search_pairs(&state.pool).await {
                Ok(n) if n > 0 => tracing::info!(n, "old search pairs deleted"),
                Ok(_) => {}
                Err(e) => tracing::warn!("deleting old search pairs failed: {e}"),
            }
        }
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
            gone_since: None,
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
        let pairs = book.pair(t0, RankedBand::default());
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
        assert!(book.pair(t0, RankedBand::default()).is_empty(), "300 apart");
        assert!(book.pair(t0 + Duration::from_secs(25), RankedBand::default()).is_empty(), "band 250 after 20 s");
        assert_eq!(book.pair(t0 + Duration::from_secs(31), RankedBand::default()).len(), 1, "band 300 after 30 s");
    }

    #[test]
    fn a_search_ends_after_its_wait_or_without_its_launcher() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("unranked", &["pplus"], &[], t0);
        let b = entry("unranked", &["rex-0.5"], &[], t0);
        book.start(a.clone());
        book.start(b.clone());
        // b's launcher is gone: not paired, and its search ends after the grace.
        assert!(book.sweep(t0, |u| u == a.uid).is_empty());
        assert!(book.pair(t0, RankedBand::default()).is_empty());
        assert_eq!(book.sweep(t0 + GONE_GRACE, |u| u == a.uid), vec![b.uid]);
        assert_eq!(book.sweep(t0 + MAX_WAIT, |_| true), vec![a.uid]);
        assert!(book.is_empty());
        // Another search of the same player replaces the first.
        book.start(a.clone());
        book.start(Entry { games: vec!["rex-0.5".into()], ..a.clone() });
        assert_eq!(book.len(), 1);
        assert!(book.cancel(a.uid) && !book.cancel(a.uid));
    }

    /// A launcher back on its stream keeps its search; mm's band, not a copy of it, decides Ranked.
    #[test]
    fn a_blip_keeps_the_search_and_the_band_is_mms() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("ranked", &["pplus"], &[1400.0], t0);
        let b = entry("ranked", &["pplus"], &[1600.0], t0);
        book.start(a.clone());
        book.start(b.clone());
        assert!(book.sweep(t0, |u| u == a.uid).is_empty());
        assert!(book.sweep(t0 + GONE_GRACE / 2, |_| true).is_empty(), "back in time");
        assert!(book.pair(t0, RankedBand::default()).is_empty(), "200 apart");
        let wide = RankedBand { band: 250.0, step: 0.0, step_secs: 10.0 };
        assert_eq!(book.pair(t0, wide).len(), 1);
    }

    /// `GET /v1/me/search`'s answer: searching, then the pair's event for a minute, then nothing.
    #[test]
    fn a_found_search_is_told_for_a_minute() {
        let t0 = Instant::now();
        let book = SearchBook::default();
        let a = entry("unranked", &["pplus"], &[], t0);
        book.start(a.clone());
        assert_eq!(book.state(a.uid, t0), SearchState::Searching);
        book.cancel(a.uid);
        assert_eq!(book.state(a.uid, t0), SearchState::None);
        book.found(a.uid, t0, json!({"type": "search-found", "pair": 7}));
        assert_eq!(
            book.state(a.uid, t0 + FOUND_KEPT / 2),
            SearchState::Found(json!({"type": "search-found", "pair": 7}))
        );
        assert_eq!(book.state(a.uid, t0 + FOUND_KEPT), SearchState::None);
        // A new search forgets it.
        book.found(a.uid, t0, json!({}));
        book.start(a.clone());
        book.cancel(a.uid);
        assert_eq!(book.state(a.uid, t0), SearchState::None);
    }
}
