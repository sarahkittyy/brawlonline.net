//! Tells launchers that something in a tournament changed, on their social streams, so that none
//! of them asks again and again (docs/design/tournaments.md §16.1).
//!
//! A launcher says what it has open ([`watch`]: a tournament's page, the list), for as long as its
//! stream lasts. Whatever changes a tournament [`mark`]s it, and [`sender`] tells those who have
//! it open to read it again:
//!
//! - `{"type": "tournament", "code", "event": 0, "change": "changed"}`: the tournament's page;
//! - `{"type": "tournament", "code": "", "event": 0, "change": "list"}`: the list;
//! - `{"type": "tournament", "code": "", "event": 0, "change": "access"}`: whether tournaments are
//!   there for this account, or whether it may create them, changed ([`super::access`]).
//!
//! Page or no page, a tournament is told of too to those whose own it is: to the players of a set
//! that changed ([`mark_player`]; being called to one has a notice of its own), and to its staff when
//! which sets need a TO did ([`needs`]: `"change": "needs"`).

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use serde_json::json;
use tournament::SetId;
use uuid::Uuid;

use super::{access, chat, code_of};
use crate::api::current_user;
use crate::error::ApiResult;
use crate::AppState;

/// How often [`sender`] looks.
const EVERY: Duration = Duration::from_millis(250);
/// A tournament that keeps changing is told of at most this often (the first change at once).
const AT_MOST: Duration = Duration::from_secs(3);
/// How often [`access_watcher`] looks (`pp-admin` writes only the database).
const ACCESS_EVERY: Duration = Duration::from_secs(2);

/// What changed and was not told yet, and when each was told last.
#[derive(Default)]
pub struct Changes(Mutex<Inner>);

#[derive(Default)]
struct Inner {
    due: HashSet<What>,
    told: HashMap<What, Instant>,
    /// The sets of each running event that need a TO, as its staff know it.
    needs: HashMap<(String, i16), Vec<(SetId, &'static str)>>,
}

/// A tournament's code (`LIST`: the list), and the one account to tell; None: who has it open.
type What = (String, Option<Uuid>);

/// The list's place beside the codes.
const LIST: &str = "";

impl Changes {
    fn mark(&self, code: &str, player: Option<Uuid>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).due.insert((code.to_string(), player));
    }

    /// What is to be told at `now`.
    fn take(&self, now: Instant) -> Vec<What> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Inner { due, told, .. } = &mut *inner;
        told.retain(|_, at| now.saturating_duration_since(*at) < AT_MOST);
        let ready: Vec<What> = due.iter().filter(|what| !told.contains_key(*what)).cloned().collect();
        for what in &ready {
            due.remove(what);
            told.insert(what.clone(), now);
        }
        ready
    }

    /// Which sets of an event need a TO now; whether that is news.
    fn need(&self, code: &str, event: i16, needs: Vec<(SetId, &'static str)>) -> bool {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let key = (code.to_string(), event);
        if needs.is_empty() {
            return inner.needs.remove(&key).is_some();
        }
        inner.needs.insert(key, needs.clone()).is_none_or(|before| before != needs)
    }
}

/// Something in the tournament changed; `list` when what the list shows of it may have.
pub fn mark(state: &AppState, code: &str, list: bool) {
    state.tournament_changes.mark(code, None);
    if list {
        state.tournament_changes.mark(LIST, None);
    }
}

/// Something the list shows changed.
pub fn mark_list(state: &AppState) {
    state.tournament_changes.mark(LIST, None);
}

/// A set of this player's changed: their launcher shows where they stand on every page.
pub fn mark_player(state: &AppState, code: &str, player: Uuid) {
    state.tournament_changes.mark(code, Some(player));
}

/// After any look at an event being played: its staff hear when which of its sets need a TO
/// changed (a player who does not come needs one by time alone).
pub async fn needs(
    state: &AppState,
    code: &str,
    event: i16,
    run: &tournament::Run,
    rules: tournament::Rules,
    at: u64,
) -> sqlx::Result<()> {
    if !state.tournament_changes.need(code, event, chat::needs_of(run, rules, at)) {
        return Ok(());
    }
    mark(state, code, false);
    let staff: Vec<(Uuid,)> =
        sqlx::query_as("SELECT uid FROM tournament_staff WHERE code = $1").bind(code).fetch_all(&state.pool).await?;
    let told = json!({"type": "tournament", "code": code, "event": event, "change": "needs"}).to_string();
    for (uid,) in staff {
        state.social.notify(&uid.to_string(), told.clone());
    }
    Ok(())
}

/// Tells the launchers that have what changed open.
pub async fn sender(state: AppState) {
    let mut every = tokio::time::interval(EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        for (code, player) in state.tournament_changes.take(Instant::now()) {
            match player {
                None => state.social.tournament_changed(&code),
                Some(uid) => {
                    let told = json!({"type": "tournament", "code": code, "event": 0, "change": "changed"});
                    state.social.notify(&uid.to_string(), told.to_string());
                }
            }
        }
    }
}

/// The tournament a call changes, and whether the list may show it: None for a call that only
/// reads, and for the chats (their lines are told by themselves).
fn changed_by(method: &Method, path: &str) -> Option<(String, bool)> {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return None;
    }
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let (code, rest) = match parts.as_slice() {
        ["v1", "tournaments"] => return Some((LIST.to_string(), true)),
        ["v1", "tournaments", code, rest @ ..] => (*code, rest),
        ["v1", "admin", "tournaments", code, rest @ ..] => (*code, rest),
        _ => return None,
    };
    match rest {
        ["chat" | "threads" | "read", ..] => None,
        ["events", _, "sets", _, "chat"] => None,
        // A set's acts change the run, which marks itself.
        ["events", _, "sets", ..] => None,
        _ => Some((code_of(code).ok()?, true)),
    }
}

/// Behind every tournaments route: a call that changed a tournament marks it.
pub async fn note(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let changes = changed_by(req.method(), req.uri().path());
    let response = next.run(req).await;
    if let Some((code, list)) = changes {
        if response.status().is_success() {
            mark(&state, &code, list);
        }
    }
    response
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WatchReq {
    /// The tournament whose page is open.
    #[serde(default)]
    pub code: Option<String>,
    /// The list is open.
    #[serde(default)]
    pub list: bool,
}

/// `POST /v1/tournaments/watch {code?, list?}` → 204: what of tournaments this launcher has open,
/// in place of what it said before. It lasts as long as the launcher's social stream: a launcher
/// says it again after each `welcome`. 409 `not_connected` without a stream.
pub async fn watch(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<WatchReq>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let code = req.code.as_deref().map(code_of).transpose()?;
    state.social.watch_tournaments(&user.uid.to_string(), code, req.list)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tells the accounts whose place in the beta changed (added, taken off, made a TO, or the
/// switches for everyone), whoever changed it.
pub async fn access_watcher(state: AppState) {
    let mut before: Option<(access::Access, HashSet<(Uuid, bool)>)> = None;
    loop {
        tokio::time::sleep(ACCESS_EVERY).await;
        let read = async { Ok::<_, sqlx::Error>((access::get(&state.pool).await?, access::listed(&state.pool).await?)) };
        let now = match read.await {
            Ok(now) => now,
            Err(e) => {
                tracing::warn!("tournaments: reading the beta's lists: {e}");
                continue;
            }
        };
        if let Some((switches, listed)) = &before {
            if *switches != now.0 {
                state.social.tournament_access(None);
            } else if *listed != now.1 {
                let changed: HashSet<Uuid> = listed.symmetric_difference(&now.1).map(|(uid, _)| *uid).collect();
                state.social.tournament_access(Some(&changed));
            }
        }
        before = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_told_at_once_and_a_busy_tournament_now_and_then() {
        let changes = Changes::default();
        let start = Instant::now();
        let take = |at| changes.take(at).into_iter().map(|(code, _)| code).collect::<Vec<_>>();
        changes.mark("GKCLRV", None);
        assert_eq!(take(start), ["GKCLRV"]);
        assert!(take(start).is_empty());
        // Again within the time: it waits, and is told once.
        changes.mark("GKCLRV", None);
        changes.mark("GKCLRV", None);
        changes.mark("BBBBBB", None);
        assert_eq!(take(start + AT_MOST / 2), ["BBBBBB"], "another one does not wait for it");
        assert_eq!(take(start + AT_MOST), ["GKCLRV"]);
        assert!(take(start + AT_MOST * 3).is_empty());
        // A player's own notice waits for nobody else's.
        changes.mark("BBBBBB", Some(Uuid::nil()));
        assert_eq!(changes.take(start + AT_MOST), [("BBBBBB".to_string(), Some(Uuid::nil()))]);
    }

    #[test]
    fn what_needs_a_to_is_news_once() {
        let changes = Changes::default();
        assert!(!changes.need("GKCLRV", 1, vec![]), "nothing, as before");
        assert!(changes.need("GKCLRV", 1, vec![(3, "absent")]));
        assert!(!changes.need("GKCLRV", 1, vec![(3, "absent")]));
        assert!(changes.need("GKCLRV", 1, vec![(3, "disputed")]));
        assert!(changes.need("GKCLRV", 1, vec![]));
        assert!(!changes.need("GKCLRV", 1, vec![]));
    }

    #[test]
    fn what_a_call_changes() {
        let on = |method: Method, path: &str| changed_by(&method, path);
        let code = |list| Some(("GKCLRV".to_string(), list));
        assert_eq!(on(Method::GET, "/v1/tournaments/GKCLRV"), None);
        assert_eq!(on(Method::POST, "/v1/tournaments"), Some((LIST.to_string(), true)));
        assert_eq!(on(Method::PUT, "/v1/tournaments/gkclrv"), code(true));
        assert_eq!(on(Method::POST, "/v1/tournaments/GKCLRV/events/1/players/x"), code(true));
        assert_eq!(on(Method::PUT, "/v1/admin/tournaments/GKCLRV/featured"), code(true));
        for path in ["chat", "chat/4", "threads/x", "read", "events/1/sets/3/chat", "events/1/sets/3"] {
            assert_eq!(on(Method::POST, &format!("/v1/tournaments/GKCLRV/{path}")), None, "{path}");
        }
        // (Not codes.)
        assert_eq!(on(Method::POST, "/v1/tournaments/matches"), None);
        assert_eq!(on(Method::POST, "/v1/tournaments/watch"), None);
    }
}
