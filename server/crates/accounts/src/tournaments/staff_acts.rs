//! What a tournament's staff do to its sets: two of them at once, and one who plays in the set
//! (`docs/design/tournaments.md` §16).
//!
//! The view gives its staff a [`mark`] of each set (`seen`): what the set was when it was read. An
//! act sent with that mark (`?seen=`) is made only while the set still is that, else it is refused
//! and says who changed it, so the second of two TOs is told instead of silently winning.
//!
//! Every act is written down with who made it (`tournament_set_acts`), and the view gives its staff
//! each set's last one (`act`), marked `own` when they play in that set.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Transaction};
use tournament::{Absence, BracketError, LiveError, Run, RunError, SetId};
use uuid::Uuid;

use super::{Event, Seats};
use crate::error::{ApiError, ApiResult};

/// `?seen=`: the mark of the set as the caller had it on screen.
#[derive(Debug, Default, Deserialize)]
pub struct Seen {
    pub seen: Option<String>,
}

/// One act of the staff on a set.
pub struct Act {
    pub set: SetId,
    pub by: Uuid,
    pub what: &'static str,
    /// The set as they had it on screen; none: whatever it is now (an older launcher).
    pub seen: Option<String>,
}

/// What a set is to a TO about to act on it: its players, result, games, what its players say, and
/// whether it is held or its clocks stand still. Not its clocks, which run on by themselves.
pub fn mark(run: &Run, id: SetId) -> String {
    let mut hasher = DefaultHasher::new();
    let bracket = run.bracket();
    let result = bracket.results().get(id as usize).copied().flatten();
    let games = run.games(id).map(|games| games.iter().map(|game| game.winner).collect::<Vec<_>>());
    format!(
        "{:?}",
        (
            [0, 1].map(|slot| bracket.player(id, slot)),
            result,
            games,
            run.objection(id).map(|objection| objection.slot),
            run.held(id),
        )
    )
    .hash(&mut hasher);
    if let Some(live) = run.live().get(&id) {
        let watch = live.watch(0, Absence::default());
        format!("{:?}", (live.score(), watch.claims, live.disputed(), live.clock_stopped())).hash(&mut hasher);
    }
    format!("{:016x}", hasher.finish())
}

/// How long ago another's act can have been and still be what changed the set under the caller.
const JUST: i64 = 120;

/// Refuses an act on a set that is no longer what its caller saw: 409 `changed`, by name when
/// another of the staff changed it (a game may have been counted meanwhile, too).
pub(super) async fn check(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    run: &Run,
    act: &Act,
) -> ApiResult<()> {
    match &act.seen {
        Some(seen) if *seen != mark(run, act.set) => {}
        _ => return Ok(()),
    }
    let last: Option<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT a.uid, u.display_name, a.at FROM tournament_set_acts a JOIN users u ON u.uid = a.uid
         WHERE a.code = $1 AND a.event = $2 AND a.set_id = $3 ORDER BY a.id DESC LIMIT 1",
    )
    .bind(code)
    .bind(event)
    .bind(act.set as i32)
    .fetch_optional(&mut **tx)
    .await?;
    let by = last.filter(|(uid, _, at)| *uid != act.by && (Utc::now() - *at).num_seconds() < JUST);
    Err(ApiError::conflict(
        "changed",
        match by {
            Some((_, name, _)) => format!("{name} just changed this set."),
            None => "This set just changed.".to_string(),
        },
    ))
}

/// Writes an act down.
pub(super) async fn write(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    before: &Run,
    seats: &Seats,
    act: &Act,
) -> ApiResult<()> {
    let seed = seats.by_uid.get(&act.by).copied();
    let own = seed.is_some() && (0..2).any(|slot| before.bracket().player(act.set, slot) == seed);
    sqlx::query(
        "INSERT INTO tournament_set_acts (code, event, set_id, uid, what, own) VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(code)
    .bind(event)
    .bind(act.set as i32)
    .bind(act.by)
    .bind(act.what)
    .bind(own)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct ActRow {
    event: i16,
    set_id: i32,
    uid: Uuid,
    display_name: String,
    what: String,
    own: bool,
    at: DateTime<Utc>,
}

/// Adds to the view of a tournament's staff each set's `seen` and its last `act`.
pub(super) async fn show(pool: &PgPool, code: &str, events: &[Event], shown: &mut [Value]) -> ApiResult<()> {
    let rows: Vec<ActRow> = sqlx::query_as(
        "SELECT DISTINCT ON (a.event, a.set_id) a.event, a.set_id, a.uid, u.display_name, a.what, a.own, a.at
         FROM tournament_set_acts a JOIN users u ON u.uid = a.uid
         WHERE a.code = $1 ORDER BY a.event, a.set_id, a.id DESC",
    )
    .bind(code)
    .fetch_all(pool)
    .await?;
    let acts: HashMap<(i16, i32), ActRow> = rows.into_iter().map(|row| ((row.event, row.set_id), row)).collect();
    for (event, shown) in events.iter().zip(shown) {
        let Some(run) = event.run()? else { continue };
        let Some(sets) = shown["bracket"]["sets"].as_array_mut() else { continue };
        for (id, set) in sets.iter_mut().enumerate() {
            set["seen"] = json!(mark(&run, id as SetId));
            if let Some(act) = acts.get(&(event.event, id as i32)) {
                set["act"] = json!({
                    "uid": act.uid,
                    "name": act.display_name,
                    "what": act.what,
                    "own": act.own,
                    "at": act.at,
                });
            }
        }
    }
    Ok(())
}

/// The sentence for what a set or a bracket refuses.
pub fn sentence(e: &RunError) -> &'static str {
    match e {
        RunError::NotCalled => "That set isn't being played.",
        RunError::TooLate => "The time to object to that result has passed.",
        RunError::NoObjection => "Nothing was said about that set.",
        RunError::Rules => "The set lengths are 1, 3, 5, 7 or 9 and the absence time is not zero.",
        RunError::Stored => "The bracket can't be read.",
        RunError::Bracket(e) => match e {
            BracketError::Entrants => "A bracket has 2 to 1024 entrants.",
            BracketError::NoSuchSet => "The bracket has no such set.",
            BracketError::NoSuchSeed => "The bracket has no such entrant.",
            BracketError::NotReady => "The set's players are not both known yet.",
            BracketError::AlreadyDone => "That set has a result.",
            BracketError::NotDone => "That set has no result.",
            BracketError::BadSlot => "That isn't one of the set's two sides.",
            BracketError::BadScore => "The winner has more games than the loser.",
            BracketError::LaterSetsPlayed(_) => "Later sets were played with this set's players.",
            _ => "The bracket can't be read.",
        },
        RunError::Live(e) => match e {
            LiveError::BestOf => "A set is best of 1, 3, 5, 7 or 9.",
            LiveError::BadSlot => "That isn't one of the set's two sides.",
            LiveError::Over => "That set is over.",
            LiveError::Held => "That set is held.",
            LiveError::Playing => "A game is being played.",
            LiveError::NotPlaying => "No game is being played.",
            LiveError::BadScore => "A set of that length has no such score.",
            LiveError::Disputed => "The players disagree about a game: decide it first.",
            LiveError::NoClaim => "Nothing was reported.",
            LiveError::Counted => "The set's room counts its games.",
            LiveError::NotPlayed => "That game wasn't played.",
        },
    }
}

#[cfg(test)]
mod tests {
    use tournament::{Format, Rules};

    use super::*;

    #[test]
    fn a_mark_changes_with_what_a_to_decides_on_and_not_with_the_clocks() {
        let rules = Rules::default();
        let mut run = Run::start(Format::DoubleElimination { grand_final_reset: true }, 4, 1000, rules).unwrap();
        let first = mark(&run, 0);
        let other = mark(&run, 1);
        run.answer(0, 0, 1010).unwrap();
        run.tick(1200, rules);
        assert_eq!(mark(&run, 0), first);
        run.set_score(0, [1, 0], 1300, rules).unwrap();
        let scored = mark(&run, 0);
        assert_ne!(scored, first);
        run.hold(0).unwrap();
        assert_ne!(mark(&run, 0), scored);
        run.release(0, 1310).unwrap();
        assert_eq!(mark(&run, 0), scored);
        run.forfeit(0, 0, 1320, rules).unwrap();
        assert_ne!(mark(&run, 0), scored);
        assert_eq!(mark(&run, 1), other, "another set's");
    }

    #[test]
    fn a_refusal_is_a_sentence() {
        for e in [
            RunError::NotCalled,
            RunError::TooLate,
            RunError::NoObjection,
            RunError::Bracket(BracketError::AlreadyDone),
            RunError::Bracket(BracketError::LaterSetsPlayed(vec![3])),
            RunError::Live(LiveError::Disputed),
            RunError::Live(LiveError::Over),
        ] {
            let said = sentence(&e);
            assert!(said.starts_with(|c: char| c.is_uppercase()) && said.ends_with('.'), "{said}");
        }
    }
}
