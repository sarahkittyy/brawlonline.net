//! spectate/spectate_client.ts.

use crate::js::{array_for, member, member_of, number_value, sort_by, strict_equals, string_of_maybe, to_number, truthy, JsError};
use crate::types::live_game_of;
use ppo_social::js::{date_parse, string_of};
use serde_json::Value;

/// `g.players.some((p) => p.uid === uid)`; `said` is how V8 prints `g.players.some`.
fn plays_in(entry: &Value, uid: &str, said: &str) -> Result<bool, JsError> {
    for p in array_for(member(entry, "players")?, "some", said)? {
        if member(p, "uid")?.and_then(Value::as_str) == Some(uid) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `g.game.state`
fn game_state(entry: &Value) -> Result<Option<&Value>, JsError> {
    member_of(member(entry, "game")?, "state")
}

/// `Date.parse(g.game.startedAt)`
fn game_started(entry: &Value) -> f64 {
    match entry.get("game").and_then(|game| game.get("startedAt")) {
        Some(at) => date_parse(&string_of(at)),
        None => f64::NAN,
    }
}

/// The live game Auto play would watch: not `skip`, none `uid` plays in, not over, of a game in `games` when it
/// has any (the games Spectate's games filter picked; none is every game). The newest game being played; only if none is, the newest waiting for its
/// set's next game (which may be a while: stage striking, or a set that ended).
pub fn pick_auto_play(list: &Value, skip: Option<&str>, uid: &str, games: &[Value]) -> Result<Option<Value>, JsError> {
    let mut candidates: Vec<&Value> = Vec::new();
    for g in array_for(member(list, "games")?, "filter", "list.games.filter")? {
        if skip.is_some() && member(g, "id")?.and_then(Value::as_str) == skip {
            continue;
        }
        if skip.is_none() && member(g, "id")?.is_some_and(Value::is_null) {
            continue;
        }
        if game_state(g)?.and_then(Value::as_str) == Some("over") {
            continue;
        }
        if plays_in(g, uid, "g.players.some")? {
            continue;
        }
        if !games.is_empty() {
            let game = live_game_of(g);
            if !games.iter().any(|picked| strict_equals(picked, &game)) {
                continue;
            }
        }
        candidates.push(g);
    }
    let between = |g: &Value| f64::from(u8::from(g.get("game").and_then(|game| game.get("state")).and_then(Value::as_str) == Some("between")));
    sort_by(&mut candidates, |a, b| {
        let by_state = between(a) - between(b);
        if by_state != 0.0 {
            by_state
        } else {
            game_started(b) - game_started(a)
        }
    });
    Ok(candidates.first().map(|g| (*g).clone()))
}

/// The game to start watching from: the one being played, or the next one between games. An ended stream is
/// watched from its first game, like a set's replay (the server keeps it for 10 minutes).
///
/// A number for any entry the server makes; `place + 1` of a place that is not a number is what
/// JavaScript's `+` gives (a text).
pub fn start_place(entry: &Value) -> Result<Option<Value>, JsError> {
    let game = member(entry, "game")?;
    let place = match member_of(game, "place")? {
        None | Some(Value::Null) => Value::from(0),
        Some(place) => place.clone(),
    };
    let state = game.and_then(|game| game.get("state")).and_then(Value::as_str);
    if !truthy(Some(&place)) || state == Some("over") {
        return Ok(None); // from the stream's start
    }
    if state != Some("between") {
        return Ok(Some(place));
    }
    Ok(Some(match &place {
        Value::Number(_) | Value::Bool(_) => number_value(to_number(Some(&place)) + 1.0),
        other => Value::String(format!("{}1", string_of_maybe(Some(other)))),
    }))
}
