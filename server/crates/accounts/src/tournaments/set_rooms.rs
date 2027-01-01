//! The rooms tournaments' sets are played in (`docs/design/tournaments.md` §10.1).
//!
//! Once a second accounts tells mm the whole list of rooms it wants kept
//! ([`TournamentRoomSpec`], `PUT /tournament-rooms` on mm's status listener): one for each set
//! that is called, with the games so far as the tournament counts them and who won the last one.
//! mm makes the ones it does not have (with the code they had, when mm crashed and lost them); in a
//! room no longer in the list (its set has its result) nothing starts any more, unless its players
//! meet again in another set, or staff open the set again, while they are still in it. Then
//! accounts reads mm's status and brings each called set in line with its room
//! ([`tournament::Run::observe`]): who is in it, who is locked in, the game being played, the games
//! it counted. Nothing is told as it happens, so a second that was missed, or
//! either service starting again, loses nothing.
//!
//! The room's code is in the tournament's view for the set's own players (`you.set.room`): their
//! launcher hands it to the game as it does any room's. A set whose room plays other rules than
//! the tournament's says so to everyone (`alteredRules`).
//!
//! An Other Games event's sets (§19) are played in Other Games rooms, which are their host's
//! running game: mm gets the list of sets that may have one ([`TournamentModRoomSpec`],
//! `PUT /tournament-mod-rooms`: the set's players, the tournament's staff, the event's game and
//! codes), one of the set's players opens it, and mm's status says who is in it. That is all such
//! a set is followed by; its result is a player's report. Its room's code is in the staff's view
//! as well (`live.room`), and a room whose SD card is not the event's says so (`otherCard`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use common::rooms::{TournamentModRoomSpec, TournamentRoomSpec, TournamentRoomStatus};
use common::rules::Ruleset;
use serde_json::Value;
use sqlx::types::Json as Db;
use tournament::{Game, GameBy, RoomView, Run, RunError, Seed, SetId};
use uuid::Uuid;

use super::{change_run, current_release, now, plugin_games, EventSettings};
use crate::AppState;

/// A set's room as the tournament's view needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetRoom {
    /// What a player's launcher hands the game.
    pub code: String,
    /// Its host changed the rules the tournament gave it.
    pub altered: bool,
    /// An Other Games room (`docs/design/tournaments.md` §19): the tournament's staff may come
    /// into it, so they see its code too.
    pub staff: bool,
    /// An Other Games room whose SD card (its host's) is not the event's.
    pub other_card: bool,
}

/// The sets' rooms by [`key`].
pub type SetRooms = HashMap<String, SetRoom>;

/// The key of a set's room, for mm.
pub fn key(code: &str, event: i16, set: SetId) -> String {
    format!("{code}/{event}/{set}")
}

/// The events whose sets have rooms.
const WITH_ROOMS: &str = "t.state = 'open' AND e.run IS NOT NULL AND e.state = 'running'";

#[derive(sqlx::FromRow)]
struct Playing {
    code: String,
    event: i16,
    settings: Db<EventSettings>,
    run: Db<Value>,
}

/// What the loop keeps between its rounds.
#[derive(Default)]
struct Kept {
    /// mm has rooms of ours, or was asked for some: it is told the list even when it is empty.
    busy: bool,
    /// Published rulesets by code (a code's ruleset never changes).
    rulesets: HashMap<String, Ruleset>,
    /// mm did not answer last time (said once).
    down: bool,
}

/// Keeps the sets' rooms and the sets in line with them, every second.
pub async fn ticker(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(1));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut kept = Kept::default();
    loop {
        every.tick().await;
        match sync(&state, &mut kept).await {
            Ok(()) => kept.down = false,
            Err(e) => {
                if !std::mem::replace(&mut kept.down, true) {
                    tracing::warn!("tournaments: the sets' rooms: {e}");
                }
            }
        }
    }
}

/// A side's accounts in a set's room, as the room's view of them.
fn view_of(room: &TournamentRoomStatus, sides: &[Vec<Uuid>; 2], at: u64) -> RoomView {
    let all = |side: &Vec<Uuid>, list: &Vec<Uuid>| side.iter().all(|uid| list.contains(uid));
    // The side's sign of life: of its players who are not locked in, the one quiet the longest.
    let active = |side: &Vec<Uuid>| {
        side.iter()
            .filter(|uid| !room.ready.contains(uid))
            .filter_map(|uid| room.idle.iter().find(|(who, _)| who == uid).map(|(_, idle)| *idle))
            .max()
            .map(|idle| at.saturating_sub(idle))
    };
    RoomView {
        here: [all(&sides[0], &room.here), all(&sides[1], &room.here)],
        ready: [all(&sides[0], &room.ready), all(&sides[1], &room.ready)],
        active: [active(&sides[0]), active(&sides[1])],
        waiting: room.waiting,
        starting: room.starting,
        playing: room.playing,
        games: room
            .games
            .iter()
            .map(|game| Game {
                winner: game.winner,
                stage: game.stage,
                characters: game.characters.clone(),
                by: GameBy::Room,
            })
            .collect(),
        quit_stage: room.quit_stage,
        code: Some(room.code.clone()),
    }
}

async fn sync(state: &AppState, kept: &mut Kept) -> Result<(), String> {
    let pool = &state.pool;
    let events: Vec<Playing> = sqlx::query_as(&format!(
        "SELECT e.code, e.event, e.settings, e.run FROM tournament_events e
         JOIN tournaments t ON t.code = e.code WHERE {WITH_ROOMS} ORDER BY e.code, e.event"
    ))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    if events.is_empty() && !kept.busy {
        return Ok(());
    }
    let rows: Vec<(String, i16, i32, Uuid)> = sqlx::query_as(&format!(
        "SELECT n.code, n.event, n.seed, m.uid FROM tournament_entries n
         JOIN tournament_entry_members m ON m.entry = n.id
         JOIN tournament_events e ON e.code = n.code AND e.event = n.event
         JOIN tournaments t ON t.code = n.code
         WHERE n.seed IS NOT NULL AND {WITH_ROOMS} ORDER BY n.id, m.joined_at, m.uid"
    ))
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut members: HashMap<(&str, i16, Seed), Vec<Uuid>> = HashMap::new();
    for (code, event, seed, uid) in &rows {
        members.entry((code.as_str(), *event, *seed as Seed)).or_default().push(*uid);
    }
    let at = now();
    let mut specs: Vec<TournamentRoomSpec> = Vec::new();
    // The Other Games events' sets: rooms their players open themselves, with their staff let in.
    let mut mod_specs: Vec<TournamentModRoomSpec> = Vec::new();
    let other_games: Vec<&str> =
        events.iter().filter(|event| event.settings.game.is_some()).map(|event| event.code.as_str()).collect();
    let staff: Vec<(String, Uuid)> = if other_games.is_empty() {
        Vec::new()
    } else {
        sqlx::query_as("SELECT code, uid FROM tournament_staff WHERE code = ANY($1) ORDER BY added_at, uid")
            .bind(&other_games)
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?
    };
    // A release retired since the event was made is played as the one after it, which is what its
    // players' launchers open.
    let games = if events.iter().any(|e| !e.settings.plugin_game.is_empty()) { plugin_games(state).await } else { None };
    // The called sets by their room's key: the event, the set, its sides.
    let mut called: HashMap<String, (usize, SetId, [Vec<Uuid>; 2])> = HashMap::new();
    let mut runs: Vec<Run> = Vec::with_capacity(events.len());
    for (index, event) in events.iter().enumerate() {
        let run: Run = serde_json::from_value(event.run.0.clone()).map_err(|e| e.to_string())?;
        let game = current_release(games.as_ref(), &event.settings.plugin_game);
        let mut ruleset = match &event.settings.ruleset {
            Some(code) => {
                if !kept.rulesets.contains_key(code) {
                    let found = common::db::fetch_ruleset(pool, code).await.map_err(|e| e.to_string())?;
                    if let Some(published) = found {
                        kept.rulesets.insert(code.clone(), published.ruleset);
                    }
                }
                kept.rulesets.get(code).cloned()
            }
            None => None,
        };
        // (mm refuses a ruleset of another release than the room's.)
        if let Some(ruleset) = &mut ruleset {
            if current_release(games.as_ref(), &ruleset.game) == game {
                ruleset.game.clone_from(&game);
            }
        }
        let sides_of = |set: SetId| -> Option<[Vec<Uuid>; 2]> {
            let side = |slot: usize| {
                let seed = run.bracket().player(set, slot)?;
                let side = members.get(&(event.code.as_str(), event.event, seed))?;
                (side.len() == event.settings.players as usize).then(|| side.clone())
            };
            Some([side(0)?, side(1)?])
        };
        for (&set, live) in run.live() {
            // A side that is not whole (a banned partner) has no room until staff put someone in.
            let Some(sides) = sides_of(set) else { continue };
            let key = key(&event.code, event.event, set);
            // An Other Games event's set is not played in one of mm's P+ rooms.
            if let Some(game) = &event.settings.game {
                mod_specs.push(TournamentModRoomSpec {
                    key: key.clone(),
                    players: sides.iter().flatten().copied().collect(),
                    staff: staff.iter().filter(|(code, _)| *code == event.code).map(|(_, uid)| *uid).collect(),
                    build: game.build.clone(),
                    codes: game.codes.iter().map(|code| code.name.clone()).collect(),
                });
                called.insert(key, (index, set, sides));
                continue;
            }
            specs.push(TournamentRoomSpec {
                key: key.clone(),
                sides: sides.clone(),
                game: game.clone(),
                ruleset: ruleset.clone(),
                best_of: live.best_of(),
                held: live.held(),
                disputed: live.disputed(),
                score: live.score(),
                last_winner: live.last_winner(),
                won_on: live.won_on(),
                counted: live.room_games(),
                code: live.room_code().map(str::to_string),
            });
            called.insert(key, (index, set, sides));
        }
        runs.push(run);
    }
    state.mm_status.put_tournament_rooms(&specs).await.map_err(|e| format!("mm does not take the list: {e}"))?;
    state
        .mm_status
        .put_tournament_mod_rooms(&mod_specs)
        .await
        .map_err(|e| format!("mm does not take the Other Games list: {e}"))?;
    let status = state.mm_status.get().await.map_err(|e| format!("mm's status: {e}"))?;
    kept.busy = !specs.is_empty()
        || !mod_specs.is_empty()
        || !status.tournament_rooms.is_empty()
        || !status.tournament_mod_rooms.is_empty();
    let wanted: HashSet<&str> = specs.iter().map(|spec| spec.key.as_str()).collect();
    let made: SetRooms = status
        .tournament_rooms
        .iter()
        .filter(|room| wanted.contains(room.key.as_str()))
        .map(|room| {
            (
                room.key.clone(),
                SetRoom { code: room.code.clone(), altered: room.altered, staff: false, other_card: false },
            )
        })
        .chain(
            status
                .tournament_mod_rooms
                .iter()
                .filter_map(|room| Some((room, mod_specs.iter().find(|spec| spec.key == room.key)?)))
                .map(|(room, spec)| {
                    let other_card = room.build.sd != spec.build.sd;
                    (room.key.clone(), SetRoom { code: room.code.clone(), altered: false, staff: true, other_card })
                }),
        )
        .collect();
    if let Ok(mut rooms) = state.tournament_rooms.write() {
        if *rooms != made {
            *rooms = made;
        }
    }
    // What each room says that its set does not know yet, by event.
    let mut news: BTreeMap<usize, Vec<(SetId, RoomView)>> = BTreeMap::new();
    // An Other Games set: who of it is in its room, when one of its players has opened it; in no
    // room at all otherwise.
    for (key, (index, set, sides)) in &called {
        if events[*index].settings.game.is_none() {
            continue;
        }
        let here: &[Uuid] =
            status.tournament_mod_rooms.iter().find(|room| room.key == *key).map_or(&[], |room| room.here.as_slice());
        let all = |side: &Vec<Uuid>| side.iter().all(|uid| here.contains(uid));
        let view = RoomView { here: [all(&sides[0]), all(&sides[1])], waiting: true, ..Default::default() };
        let mut after = runs[*index].clone();
        let rules = events[*index].settings.rules();
        if after.observe(*set, &view, at, rules).is_ok() && after != runs[*index] {
            news.entry(*index).or_default().push((*set, view));
        }
    }
    for room in &status.tournament_rooms {
        let Some((index, set, sides)) = called.get(&room.key) else { continue };
        let view = view_of(room, sides, at);
        let mut after = runs[*index].clone();
        let rules = events[*index].settings.rules();
        if after.observe(*set, &view, at, rules).is_ok() && after != runs[*index] {
            news.entry(*index).or_default().push((*set, view));
        }
    }
    for (index, views) in news {
        let event = &events[index];
        let changed = change_run(state, &event.code, event.event, |run, rules, at, _| {
            for (set, view) in &views {
                match run.observe(*set, view, at, rules) {
                    // The set got its result between the look and now.
                    Ok(_) | Err(RunError::NotCalled) => {}
                    Err(e) => {
                        tracing::warn!(code = %event.code, event = event.event, set, "tournaments: a set's room: {e}")
                    }
                }
            }
            Ok(())
        })
        .await;
        if let Err(e) = changed {
            tracing::warn!(code = %event.code, event = event.event, "tournaments: a set's room: {}", e.message);
        }
    }
    Ok(())
}
