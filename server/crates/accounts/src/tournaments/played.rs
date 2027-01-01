//! Which tournament a match was a set of, for the lists of played games (docs/design/tournaments.md
//! §10.2): the match history (`crate::history`) and the launcher's replays, which know a match by
//! its id alone ([`of_matches`]).

use std::collections::{BTreeSet, HashMap};

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use tournament::{Format, How, Run, Seed, SetId, Side};
use uuid::Uuid;

use super::{limit_views, viewer};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// Matches asked about at once ([`of_matches`]).
pub const MAX_MATCHES: usize = 500;

/// The tournament set a room's game was played for.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayedSet {
    pub code: String,
    /// Empty when the tournament (or the event) is gone.
    pub name: String,
    pub event: i16,
    pub event_name: String,
    /// The set's id in the event's bracket.
    pub set: SetId,
    /// Where in the bracket it is; left out when the bracket has no such set (any more).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round: Option<Round>,
    /// The set's result as the bracket has it; left out until there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<SetOutcome>,
}

/// A set's round: the `number`th of its side's `of` rounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Round {
    pub side: Side,
    pub number: u32,
    pub of: u32,
    /// Double elimination: its rounds are the winners' or the losers'.
    pub double: bool,
}

/// Who won the set, and the games of each side, the winners' first. It is the bracket's word: a
/// game that was quit can count in it, and staff can have entered it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetOutcome {
    pub winners: Vec<Uuid>,
    pub score: [u8; 2],
}

/// A set's key as mm records it (`<code>/<event>/<set>`).
pub fn parse_key(key: &str) -> Option<(&str, i16, SetId)> {
    let mut parts = key.split('/');
    let found = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(found)
}

/// A set's round in its bracket: a side's rounds are the ones it has sets in (byes can leave the
/// first out).
fn round_of(run: &Run, set: SetId) -> Option<Round> {
    let bracket = run.bracket();
    let found = bracket.sets().iter().find(|s| s.id == set)?;
    let rounds: BTreeSet<u32> = bracket.sets().iter().filter(|s| s.side == found.side).map(|s| s.round).collect();
    Some(Round {
        side: found.side,
        number: rounds.range(..=found.round).count() as u32,
        of: rounds.len() as u32,
        double: matches!(bracket.format(), Format::DoubleElimination { .. }),
    })
}

/// A set's winning seed and score, the winner's games first. None without a result, and when both
/// sides forfeited (nobody won).
fn outcome_of(run: &Run, set: SetId) -> Option<(Seed, [u8; 2])> {
    let result = (*run.bracket().results().get(set as usize)?)?;
    if result.how == How::BothForfeit {
        return None;
    }
    let winner = usize::from(result.winner);
    Some((run.bracket().player(set, winner)?, [result.score[winner], result.score[1 - winner]]))
}

/// The sets of these keys, by key (a key that is none is left out).
pub async fn sets(conn: &mut PgConnection, keys: &[&str]) -> sqlx::Result<HashMap<String, PlayedSet>> {
    let parsed: Vec<(&str, (&str, i16, SetId))> = keys.iter().filter_map(|k| Some((*k, parse_key(k)?))).collect();
    if parsed.is_empty() {
        return Ok(HashMap::new());
    }
    let wanted: BTreeSet<(&str, i16)> = parsed.iter().map(|(_, (code, event, _))| (*code, *event)).collect();
    let (codes, events): (Vec<&str>, Vec<i16>) = wanted.into_iter().unzip();
    let rows: Vec<(String, i16, String, String, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT t.code, e.event, t.name, e.name, e.run
           FROM unnest($1::text[], $2::smallint[]) AS w (code, event)
           JOIN tournaments t ON t.code = w.code
           JOIN tournament_events e ON e.code = w.code AND e.event = w.event",
    )
    .bind(&codes)
    .bind(&events)
    .fetch_all(&mut *conn)
    .await?;
    let members: Vec<(String, i16, i32, Uuid)> = sqlx::query_as(
        "SELECT n.code, n.event, n.seed, m.uid
           FROM unnest($1::text[], $2::smallint[]) AS w (code, event)
           JOIN tournament_entries n ON n.code = w.code AND n.event = w.event
           JOIN tournament_entry_members m ON m.entry = n.id
          WHERE n.seed IS NOT NULL ORDER BY n.id, m.joined_at, m.uid",
    )
    .bind(&codes)
    .bind(&events)
    .fetch_all(&mut *conn)
    .await?;
    let mut players: HashMap<(&str, i16, Seed), Vec<Uuid>> = HashMap::new();
    for (code, event, seed, uid) in &members {
        players.entry((code, *event, *seed as Seed)).or_default().push(*uid);
    }
    let found: HashMap<(&str, i16), (&str, &str, Option<Run>)> = rows
        .iter()
        .map(|(code, event, name, event_name, run)| {
            // (A run this server can't read costs the round and the score, not the list.)
            let run = run.as_ref().and_then(|r| Run::deserialize(r).ok());
            ((code.as_str(), *event), (name.as_str(), event_name.as_str(), run))
        })
        .collect();
    let set_of = |(key, (code, event, set)): (&str, (&str, i16, SetId))| {
        let (name, event_name, run) = match found.get(&(code, event)) {
            Some((name, event_name, run)) => (*name, *event_name, run.as_ref()),
            None => ("", "", None),
        };
        let result = run.and_then(|run| outcome_of(run, set)).and_then(|(seed, score)| {
            let winners = players.get(&(code, event, seed))?.clone();
            Some(SetOutcome { winners, score })
        });
        let round = run.and_then(|run| round_of(run, set));
        let (code, name, event_name) = (code.to_string(), name.to_string(), event_name.to_string());
        (key.to_string(), PlayedSet { code, name, event, event_name, set, round, result })
    };
    Ok(parsed.into_iter().map(set_of).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatchesReq {
    pub matches: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MatchesAnswer {
    /// By match id: the ones that were a tournament set's.
    pub matches: HashMap<String, PlayedSet>,
}

/// `POST /v1/tournaments/matches {matches: [id]}`: which of these matches (at most
/// [`MAX_MATCHES`]; the ids are in the replays) were a tournament's sets, for anyone. 400
/// `invalid_matches` for more.
pub async fn of_matches(
    State(state): State<AppState>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(req): Json<MatchesReq>,
) -> ApiResult<Json<MatchesAnswer>> {
    viewer(&state, &headers).await?;
    limit_views(&state, &headers, peer)?;
    if req.matches.len() > MAX_MATCHES {
        return Err(ApiError::bad_request("invalid_matches", format!("matches takes at most {MAX_MATCHES} ids")));
    }
    let mut conn = state.pool.acquire().await?;
    let keyed: Vec<(String, String)> = sqlx::query_as(
        "SELECT match_id, tournament FROM mm_matches WHERE match_id = ANY($1) AND tournament IS NOT NULL",
    )
    .bind(&req.matches)
    .fetch_all(&mut *conn)
    .await?;
    let keys: Vec<&str> = keyed.iter().map(|(_, key)| key.as_str()).collect();
    let sets = sets(&mut conn, &keys).await?;
    let matches = keyed.iter().filter_map(|(id, key)| Some((id.clone(), sets.get(key)?.clone()))).collect();
    Ok(Json(MatchesAnswer { matches }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sets_key() {
        assert_eq!(parse_key("ABCDEF/1/12"), Some(("ABCDEF", 1, 12)));
        for bad in ["", "ABCDEF", "ABCDEF/1", "ABCDEF/x/2", "ABCDEF/1/2/3"] {
            assert_eq!(parse_key(bad), None, "{bad}");
        }
    }
}
