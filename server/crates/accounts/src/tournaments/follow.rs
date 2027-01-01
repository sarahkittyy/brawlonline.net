//! A linked event (`docs/design/tournaments.md` §6, §7, §20): an event here played from an event
//! on start.gg or parry.gg, its tournament linked there ([`super::platform`]).
//!
//! **The platform owns the bracket.** Its entrants are this event's entries (one each, with the
//! accounts its people are matched to: by a TO for this tournament, else by their link), its
//! seeds are theirs, and once its bracket is started there it is run here as the platform has it
//! ([`tournament::mirror`], [`Run::mirror`]): the sets that can be played are called here and
//! played in our rooms. Set lengths are the platform's rounds' where it has them (start.gg), else
//! the event's settings here (parry.gg has none: §20.5).
//!
//! **What happens here is written there**, in order, through an outbox
//! (`tournament_platform_writes`): every change of a linked event's run is compared with the run
//! before it ([`writes`]) and what the platform should know is queued in the same transaction (a
//! set called, a player there, game 1 started, the games so far, a result, a result corrected or
//! taken back), then written at once by [`flush`]. A write the platform does not answer stays
//! queued and is tried again; one it refuses is kept, failed, for the staff to see.
//!
//! **What the platform's staff do there is read back** ([`follow`], every 10 s while the bracket
//! runs, every minute before): a result entered or taken back on the platform is the result here
//! ([`reconcile`]), a set put on stream there is held here. Only when every write has gone out: a
//! platform that is behind us is not read as a change. A platform that does not answer leaves the
//! sets being played going on, queues their results, and holds the sets called meanwhile, until
//! it answers again (§6.2); the staff see the link's health.
//!
//! Whose credentials: start.gg, the tournament owner's OAuth token ([`crate::links::access_token`],
//! with `tournament.manager`), or a testing token (`STARTGG_TOKEN`); parry.gg, the Brawl Online
//! account's key (`PARRY_API_KEY`). `PLATFORM_WRITES_ONLY` keeps a testing server's writes to the
//! test tournaments.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::types::Json as Db;
use sqlx::{PgPool, Postgres, Transaction};
use tournament::{How, Owed, Phase, PlatformSet, Rules, Run, Seed, SetId, SetResult};
use uuid::Uuid;

use super::{code_of, ids, parry, startgg, Role};
use crate::error::{ApiError, ApiResult};
use crate::links::{self, PARRY, STARTGG};
use crate::AppState;

/// How often a linked event is read while its bracket is played, and before or after.
const READ_RUNNING: i64 = 10;
const READ_WAITING: i64 = 60;
/// Writes shown to the staff that the platform refused.
const FAILED_SHOWN: i64 = 10;
/// Times a write the platform refuses is tried before it counts as refused.
const REFUSED_TRIES: i32 = 3;

/// What a linked event follows on the platform, and what the last read of it found
/// (`tournament_events.platform`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Link {
    /// The event's name in its address there: start.gg `tournament/<t>/event/<e>`, parry.gg
    /// `<t>/<e>`.
    pub event: String,
    /// The platform's id of the event.
    pub id: String,
    pub name: String,
    /// start.gg's phase group, parry.gg's bracket.
    pub bracket: String,
    /// start.gg's phase (its seeds).
    pub phase: String,
    /// The bracket is started there.
    pub started: bool,
    /// Players a side.
    pub players: u32,
    pub entrants: Vec<Entrant>,
    /// The platform's id of each set of the run here, by [`SetId`], once it runs.
    pub sets: Vec<String>,
    /// The sets whose slots are the platform's the other way round ([`tournament::Mirror`]).
    pub flipped: Vec<bool>,
    /// Held here because the platform has them on its stream.
    pub on_stream: BTreeSet<SetId>,
    /// Held here because they were called while the platform did not answer.
    pub link_held: BTreeSet<SetId>,
    /// Unix seconds of the last read that was answered.
    pub read_at: Option<i64>,
    /// Unix seconds of the last try.
    pub tried_at: Option<i64>,
    /// Empty while it works. `down`: the platform does not answer. `token`: start.gg has no
    /// token to use (the owner has not linked start.gg with what running a tournament needs).
    /// `key`: this server has no parry.gg key. `bot`: the Brawl Online account may not do it on
    /// parry.gg. `missing`: there is no such event there. `shape`: its bracket is not one this
    /// can run (pools, round robin), with `detail`.
    pub problem: String,
    pub detail: String,
}

/// One of the platform's entrants.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Entrant {
    /// start.gg's entrant id, parry.gg's entrant id (the same in every event there).
    pub id: String,
    pub seed: Option<Seed>,
    pub name: String,
    /// Who plays for it, as [`super::platform`] keeps the platform's people
    /// (`tournament_platform_entrants.platform_user_id`).
    pub people: Vec<String>,
    /// parry.gg: its users (a game's characters are reported by user).
    pub users: Vec<String>,
}

impl Link {
    /// The platform cannot be written to or read: the sets called meanwhile are held.
    pub fn down(&self) -> bool {
        matches!(self.problem.as_str(), "down" | "token" | "key" | "bot")
    }

    /// The platform's slot of a set's slot here.
    fn slot(&self, id: SetId, slot: usize) -> usize {
        if self.flipped.get(id as usize).copied().unwrap_or(false) {
            1 - slot
        } else {
            slot
        }
    }

    fn entrant(&self, seed: Seed) -> Option<&Entrant> {
        self.entrants.iter().find(|e| e.seed == Some(seed))
    }
}

/// The event's page on the platform.
pub fn event_url(platform: &str, event: &str) -> String {
    match platform {
        PARRY => format!("https://parry.gg/{event}"),
        _ => format!("https://www.start.gg/{event}"),
    }
}

/// Where a TO does on the platform what its API cannot (decision 74): start.gg's admin pages.
pub fn admin_url(platform: &str, tournament: &str) -> String {
    match platform {
        PARRY => format!("https://parry.gg/{tournament}/manage"),
        _ => format!("https://www.start.gg/admin/tournament/{tournament}/brackets"),
    }
}

/// The event's name in its address there, from what a TO typed: start.gg
/// `https://www.start.gg/tournament/<t>/event/<e>/...`, `tournament/<t>/event/<e>`, `event/<e>`
/// or `<e>`; parry.gg `https://parry.gg/<t>/<e>/...`, `<t>/<e>` or `<e>`. `tournament`: the
/// linked tournament's name there, which the event has to be of.
pub fn event_slug(platform: &str, tournament: &str, typed: &str) -> Option<String> {
    let rest = typed.trim();
    let rest = rest.strip_prefix("https://").or_else(|| rest.strip_prefix("http://")).unwrap_or(rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let parts: Vec<&str> =
        rest.split(['?', '#']).next().unwrap_or_default().split('/').filter(|p| !p.is_empty()).collect();
    let fine = |part: &str| {
        !part.is_empty() && part.len() <= 120 && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    let event = match platform {
        PARRY => {
            let parts = parts.strip_prefix(&["parry.gg"]).unwrap_or(&parts);
            match parts {
                [event] => *event,
                [t, event, ..] if *t == tournament => *event,
                _ => return None,
            }
        }
        _ => {
            let parts = parts.strip_prefix(&["start.gg"]).unwrap_or(&parts);
            match parts {
                [event] => *event,
                ["event", event, ..] => *event,
                ["tournament", t, "event", event, ..] if *t == tournament => *event,
                _ => return None,
            }
        }
    };
    if !fine(event) {
        return None;
    }
    Some(match platform {
        PARRY => format!("{tournament}/{event}"),
        _ => format!("tournament/{tournament}/event/{event}"),
    })
}

// ---------------------------------------------------------------- the writes

/// A side of a set, as the platform names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Side {
    pub entrant: String,
    pub users: Vec<String>,
}

/// A game, by the platform's slots.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GameOut {
    pub winner: usize,
    /// P+'s stage id.
    pub stage: Option<u16>,
    /// Each slot's characters (`gmCharacterKind`).
    pub characters: [Vec<u8>; 2],
}

/// Something to write to the platform. Slots are the platform's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Op {
    /// The set is called.
    Call { set: String },
    /// A player answered (parry.gg's check-in).
    CheckIn { set: String, slot: usize },
    /// Game 1 started.
    Start { set: String },
    /// The games so far (parry.gg: its score follows the room).
    Games { set: String, sides: [Side; 2], games: Vec<GameOut> },
    /// The result: `winner` a slot, `score` the games each slot won, `games` in order when they
    /// are known. `dq`: not played out. `again`: the set had a result there, which this replaces.
    Report { set: String, sides: [Side; 2], winner: usize, score: [u8; 2], games: Vec<GameOut>, dq: bool, again: bool },
    /// The result is taken back, with the results of the sets after it.
    Reset { set: String },
}

impl Op {
    /// What it is, for the staff.
    pub fn what(&self) -> &'static str {
        match self {
            Op::Call { .. } => "call",
            Op::CheckIn { .. } => "check-in",
            Op::Start { .. } => "start",
            Op::Games { .. } => "games",
            Op::Report { dq: true, .. } => "dq",
            Op::Report { again: true, .. } => "correct",
            Op::Report { .. } => "report",
            Op::Reset { .. } => "reset",
        }
    }
}

/// Whether two results are the same to the platform: its winner, and the score of one played
/// out (a set not played out has no score there).
pub fn same(a: Option<SetResult>, b: Option<SetResult>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let played = |r: SetResult| r.how == How::Played;
            a.winner == b.winner && played(a) == played(b) && (!played(a) || a.score == b.score)
        }
        _ => false,
    }
}

/// What the platform is told of a change of the run, `before` to `after`. `platform`: what the
/// platform has (by this run's sets and slots), when the change is to bring the run in line with
/// it: a result it has already is not written back.
pub fn writes(
    kind: &str,
    before: &Run,
    after: &Run,
    link: &Link,
    platform: Option<&[Option<SetResult>]>,
) -> Vec<(SetId, Op)> {
    let mut out = Vec::new();
    let id_of = |id: SetId| link.sets.get(id as usize).cloned();
    let sides = |id: SetId| -> [Side; 2] {
        [0, 1].map(|platform_slot| {
            let ours = link.slot(id, platform_slot);
            after
                .bracket()
                .player(id, ours)
                .and_then(|seed| link.entrant(seed))
                .map(|e| Side { entrant: e.id.clone(), users: e.users.clone() })
                .unwrap_or_default()
        })
    };
    let games_of = |id: SetId, games: Option<&[tournament::Game]>| -> Vec<GameOut> {
        games
            .unwrap_or_default()
            .iter()
            .map(|game| {
                let mut characters: [Vec<u8>; 2] = Default::default();
                for ours in 0..2 {
                    characters[link.slot(id, ours)] = game.characters[ours].clone();
                }
                GameOut { winner: link.slot(id, game.winner as usize), stage: game.stage, characters }
            })
            .collect()
    };
    let has = |id: SetId| platform.and_then(|p| p.get(id as usize).copied().flatten());
    let n = after.bracket().sets().len() as SetId;
    let old = before.bracket().results();
    let new = after.bracket().results();
    // Results taken back, the latest first (the sets after it first).
    for id in (0..n).rev() {
        let (Some(set), Some(a)) = (id_of(id), old.get(id as usize).copied().flatten()) else { continue };
        let b = new.get(id as usize).copied().flatten();
        let taken_back = b.is_none_or(|b| b.winner != a.winner);
        if taken_back && (platform.is_none() || has(id).is_some()) {
            out.push((id, Op::Reset { set }));
        }
    }
    // Results.
    for id in 0..n {
        let Some(set) = id_of(id) else { continue };
        let a = old.get(id as usize).copied().flatten();
        let Some(b) = new.get(id as usize).copied().flatten() else { continue };
        if a == Some(b) || (platform.is_some() && same(has(id), Some(b))) {
            continue;
        }
        let again = a.is_some_and(|a| a.winner == b.winner);
        let winner = link.slot(id, b.winner as usize);
        let mut score = [0, 0];
        for ours in 0..2 {
            score[link.slot(id, ours)] = b.score[ours];
        }
        // Its games, when they are the result's (a score staff changed has none).
        let games = after.games(id).filter(|games| {
            [0, 1].map(|slot| games.iter().filter(|game| game.winner == slot).count() as u8) == b.score
        });
        out.push((
            id,
            Op::Report {
                set,
                sides: sides(id),
                winner,
                score,
                games: games_of(id, games),
                dq: b.how != How::Played,
                again,
            },
        ));
    }
    // The sets being played: called, answered, started, their games.
    for (&id, live) in after.live() {
        let Some(set) = id_of(id) else { continue };
        let was = before.live().get(&id);
        if was.is_none() {
            out.push((id, Op::Call { set: set.clone() }));
        }
        if kind == PARRY {
            for ours in 0..2 {
                let owed_before = was.map_or(Some(Owed::Answer), |was| was.owed(ours));
                if owed_before == Some(Owed::Answer) && live.owed(ours) != Some(Owed::Answer) {
                    out.push((id, Op::CheckIn { set: set.clone(), slot: link.slot(id, ours) }));
                }
            }
        }
        let playing = live.phase() == Phase::Playing;
        if playing && live.score() == [0, 0] && was.is_none_or(|was| was.phase() != Phase::Playing) {
            out.push((id, Op::Start { set: set.clone() }));
        }
        if kind == PARRY {
            let before_games = was.map_or(0, |was| was.games().len());
            if live.games().len() > before_games && live.order_known() {
                out.push((id, Op::Games { set, sides: sides(id), games: games_of(id, Some(live.games())) }));
            }
        }
    }
    out
}

/// Brings a run in line with the platform's results (by its sets and slots): a result entered
/// or changed there is the result here, one taken back there is taken back here. In the sets'
/// order, so a set the platform's results make ready is ready when its turn comes. Returns what
/// it changed.
pub fn reconcile(run: &mut Run, platform: &[Option<SetResult>], at: u64, rules: Rules) -> Vec<SetId> {
    let mut changed = Vec::new();
    for id in 0..platform.len().min(run.bracket().sets().len()) as SetId {
        let ours = run.bracket().results()[id as usize];
        let theirs = platform[id as usize];
        if same(ours, theirs) {
            continue;
        }
        let done = match theirs {
            None => run.reset(id, true, at, rules).map(drop),
            Some(theirs) if theirs.how == How::Played => {
                run.amend(id, theirs.winner as usize, theirs.score, true, at, rules).map(drop)
            }
            Some(theirs) => {
                let reset = if ours.is_some() { run.reset(id, true, at, rules).map(drop) } else { Ok(()) };
                reset.and_then(|()| run.forfeit(id, 1 - theirs.winner as usize, at, rules).map(drop))
            }
        };
        match done {
            Ok(()) => changed.push(id),
            Err(e) => tracing::warn!(set = id, "tournaments: the platform's result does not fit here: {e}"),
        }
    }
    changed
}

/// Puts the writes of a change on the event's outbox (in the change's transaction).
pub(super) async fn enqueue(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    ops: &[(SetId, Op)],
) -> ApiResult<()> {
    for (set, op) in ops {
        sqlx::query("INSERT INTO tournament_platform_writes (code, event, set_id, op) VALUES ($1, $2, $3, $4)")
            .bind(code)
            .bind(event)
            .bind(*set as i32)
            .bind(Db(op))
            .execute(&mut **tx)
            .await?;
    }
    Ok(())
}

// ---------------------------------------------------------------- the platforms

/// Why the platform did not do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// It did not answer, or asks for less often. Tried again.
    Down(String),
    /// No token to use (start.gg).
    Token,
    /// No key (parry.gg).
    Key,
    /// The Brawl Online account may not do it (parry.gg).
    Bot(String),
    Missing,
    /// It understood and said no.
    Refused(String),
    /// Not a bracket this runs, or an answer this cannot read.
    Shape(String),
}

impl LinkError {
    /// Tried again later: the writes wait for it.
    pub fn transient(&self) -> bool {
        matches!(self, LinkError::Down(_) | LinkError::Token | LinkError::Key | LinkError::Bot(_))
    }

    pub fn problem(&self) -> &'static str {
        match self {
            LinkError::Down(_) => "down",
            LinkError::Token => "token",
            LinkError::Key => "key",
            LinkError::Bot(_) => "bot",
            LinkError::Missing => "missing",
            LinkError::Refused(_) | LinkError::Shape(_) => "shape",
        }
    }

    pub fn detail(&self) -> String {
        match self {
            LinkError::Down(why) | LinkError::Bot(why) | LinkError::Refused(why) | LinkError::Shape(why) => {
                why.chars().take(200).collect()
            }
            _ => String::new(),
        }
    }
}

impl From<startgg::ReadError> for LinkError {
    fn from(e: startgg::ReadError) -> LinkError {
        use startgg::ReadError as E;
        match e {
            E::Http(why) => LinkError::Down(why),
            E::TooOften => LinkError::Down("asked too often".into()),
            E::Token => LinkError::Token,
            E::Api(why) => LinkError::Refused(why),
            E::Missing(_) => LinkError::Missing,
            E::Shape(what) => LinkError::Shape(what.into()),
        }
    }
}

impl From<parry::Error> for LinkError {
    fn from(e: parry::Error) -> LinkError {
        use parry::Error as E;
        match e {
            E::Http(why) => LinkError::Down(why),
            E::TooOften => LinkError::Down("asked too often".into()),
            E::Key => LinkError::Key,
            E::Permission(why) => LinkError::Bot(why),
            E::Missing => LinkError::Missing,
            E::Refused(why) => LinkError::Refused(why),
            E::Shape(what) => LinkError::Shape(what.into()),
        }
    }
}

/// A platform event as one read finds it.
#[derive(Debug, Default)]
pub struct EventRead {
    pub id: String,
    pub name: String,
    pub players: u32,
    pub bracket: String,
    pub phase: String,
    pub started: bool,
    pub entrants: Vec<Entrant>,
    /// The bracket's sets, once it is started there.
    pub sets: Option<Vec<PlatformSet>>,
    /// Best of by the platform's round (start.gg's `rounds`).
    pub rounds: HashMap<i32, u8>,
    /// The platform's ids of the sets it has on stream (waiting for it).
    pub on_stream: HashSet<String>,
}

/// One platform behind a linked event (§7): the same calls for start.gg and parry.gg.
pub(crate) trait Platform {
    /// Reads the event: its entrants, and its bracket once started there.
    async fn read(&self, event: &str) -> Result<EventRead, LinkError>;
    /// Writes one thing.
    async fn write(&self, op: &Op) -> Result<(), LinkError>;
}

pub(crate) struct StartGg(startgg::Client);
pub(crate) struct Parry(parry::Client, bool);

/// An id as start.gg's API takes one: a number where it is one.
fn gql_id(id: &str) -> Value {
    id.parse::<u64>().map_or_else(|_| json!(id), |n| json!(n))
}

/// The games of a result, or games made up from its score where they are not known (the
/// loser's first: the set's last game is the winner's).
fn games_or_score(games: &[GameOut], winner: usize, score: [u8; 2]) -> Vec<GameOut> {
    if !games.is_empty() {
        return games.to_vec();
    }
    let loser = 1 - winner;
    std::iter::repeat_n(loser, score[loser] as usize)
        .chain(std::iter::repeat_n(winner, score[winner].max(1) as usize))
        .map(|winner| GameOut { winner, ..Default::default() })
        .collect()
}

/// A result's games as start.gg's `reportBracketSet` takes them (`BracketSetGameDataInput`):
/// each game's winner, its stage and each side's characters where they are known.
pub fn startgg_games(sides: &[Side; 2], winner: usize, score: [u8; 2], games: &[GameOut]) -> Vec<Value> {
    games_or_score(games, winner, score)
        .iter()
        .enumerate()
        .map(|(n, game)| {
            let mut row = json!({"gameNum": n + 1, "winnerId": gql_id(&sides[game.winner].entrant)});
            if let Some(stage) = game.stage.and_then(ids::startgg_stage) {
                row["stageId"] = json!(stage);
            }
            let selections: Vec<Value> = (0..2)
                .flat_map(|slot| {
                    game.characters[slot].iter().filter_map(move |&kind| {
                        Some(json!({
                            "entrantId": gql_id(&sides[slot].entrant),
                            "characterId": ids::startgg_character(kind)?,
                        }))
                    })
                })
                .collect();
            if !selections.is_empty() {
                row["selections"] = json!(selections);
            }
            row
        })
        .collect()
}

impl Platform for StartGg {
    async fn read(&self, event: &str) -> Result<EventRead, LinkError> {
        let found = self.0.event(event).await?;
        let mut read = EventRead {
            id: found.id.to_string(),
            name: found.name.clone(),
            players: found.players(),
            ..Default::default()
        };
        let person = |p: &startgg::Participant| match (&p.user, p.id) {
            (Some(user), _) => Some(user.id.to_string()),
            (None, Some(id)) => Some(format!("p:{id}")),
            (None, None) => None,
        };
        let bracket = match found.bracket() {
            Ok(bracket) => Some(bracket),
            Err("no bracket yet") => None,
            Err(what) => return Err(LinkError::Shape(what.into())),
        };
        let seeds = match bracket {
            Some((phase, group)) => {
                read.phase = phase.id.to_string();
                read.bracket = group.id.to_string();
                read.rounds =
                    group.rounds.iter().flatten().filter_map(|round| Some((round.number, round.best_of?))).collect();
                self.0.seeds(phase.id).await?
            }
            None => Vec::new(),
        };
        let nodes = match bracket {
            Some((_, group)) => self.0.sets(group.id).await?,
            None => Vec::new(),
        };
        read.started = !nodes.is_empty() && nodes.iter().all(startgg::SetNode::started);
        // Each entrant with its seed; before the start, the ones not seeded yet too.
        let mut entrants: Vec<Entrant> = seeds
            .iter()
            .filter_map(|seed| {
                let entrant = seed.entrant.as_ref()?;
                let players = entrant.participants.clone().unwrap_or_default();
                Some(Entrant {
                    id: entrant.id.to_string(),
                    seed: Some(seed.seed_num),
                    name: entrant.name.clone().unwrap_or_default(),
                    people: players.iter().filter_map(person).collect(),
                    users: Vec::new(),
                })
            })
            .collect();
        if !read.started {
            for entrant in self.0.entrants(found.id).await? {
                if entrants.iter().any(|e| e.id == entrant.id.to_string()) {
                    continue;
                }
                let players = entrant.participants.clone().unwrap_or_default();
                entrants.push(Entrant {
                    id: entrant.id.to_string(),
                    seed: None,
                    name: entrant.name.clone().unwrap_or_default(),
                    people: players.iter().filter_map(person).collect(),
                    users: Vec::new(),
                });
            }
        }
        read.entrants = entrants;
        if read.started {
            read.on_stream = nodes
                .iter()
                .filter(|node| node.stream.as_ref().is_some_and(|s| !s.is_null()) && node.state != Some(3))
                .map(|node| node.id.clone())
                .collect();
            read.sets = Some(startgg::platform_sets(&nodes, &seeds)?);
        }
        Ok(read)
    }

    async fn write(&self, op: &Op) -> Result<(), LinkError> {
        match op {
            Op::Call { set } => self.0.call(set).await?,
            Op::Start { set } => self.0.in_progress(set).await?,
            // start.gg takes a set's games with its result, and has no check-in.
            Op::CheckIn { .. } | Op::Games { .. } => {}
            Op::Report { set, sides, winner, score, games, dq, again } => {
                let winner_id = &sides[*winner].entrant;
                if winner_id.is_empty() {
                    return Err(LinkError::Shape("a set without its entrants".into()));
                }
                let data = (!dq).then(|| startgg_games(sides, *winner, *score, games));
                self.0.report(set, winner_id, *dq, data, *again).await?
            }
            Op::Reset { set } => self.0.reset(set).await?,
        }
        Ok(())
    }
}

impl Platform for Parry {
    async fn read(&self, event: &str) -> Result<EventRead, LinkError> {
        let (tournament, slug) = event.split_once('/').ok_or(LinkError::Missing)?;
        let found = self.0.event(tournament, slug).await?;
        let mut read = EventRead {
            id: found.id.clone(),
            name: found.name.clone(),
            players: found.players(),
            ..Default::default()
        };
        let summary = match found.bracket() {
            Ok((phase, bracket)) => {
                read.phase = phase.id.clone();
                Some(bracket.clone())
            }
            Err("no bracket yet") => None,
            Err(what) => return Err(LinkError::Shape(what.into())),
        };
        // A bracket's seeds name the entrant (`entrant.id`, the same in every event) and not
        // always the event's entry of it: the entrant is the one id both reads have.
        let entrant = |e: &parry::EventEntrant, seed: Option<Seed>| Entrant {
            id: if e.entrant.id.is_empty() { e.id.clone() } else { e.entrant.id.clone() },
            seed: seed.filter(|&s| s > 0),
            // A player's entrant has no name of its own there: its users'.
            name: if e.name.is_empty() {
                e.entrant.users.iter().map(|u| u.gamer_tag.as_str()).collect::<Vec<_>>().join(" / ")
            } else {
                e.name.clone()
            },
            people: e.entrant.users.iter().map(|u| u.id.clone()).collect(),
            users: e.entrant.users.iter().map(|u| u.id.clone()).collect(),
        };
        let bracket = match &summary {
            Some(summary) => Some(self.0.bracket(&summary.id).await?),
            None => None,
        };
        if let Some(bracket) = &bracket {
            read.bracket = bracket.id.clone();
            read.started = matches!(bracket.state, parry::State::InProgress | parry::State::Completed);
            read.entrants = bracket
                .seeds
                .iter()
                .filter_map(|seed| Some(entrant(seed.event_entrant.as_ref()?, Some(seed.seed))))
                .collect();
        }
        if !read.started {
            for e in self.0.entrants(&found.id).await? {
                let e = entrant(&e, Some(e.seed));
                if !read.entrants.iter().any(|known| known.id == e.id) {
                    read.entrants.push(e);
                }
            }
        }
        if let (Some(bracket), true) = (&bracket, read.started) {
            read.on_stream = bracket
                .matches
                .iter()
                .filter(|m| m.state != parry::MatchState::Completed)
                .filter(|m| m.stream_queue_entry.as_ref().is_some_and(|q| q.status == parry::QueueStatus::Queued))
                .map(|m| m.id.clone())
                .collect();
            read.sets = Some(parry::platform_sets(bracket)?);
        }
        Ok(read)
    }

    async fn write(&self, op: &Op) -> Result<(), LinkError> {
        if !self.1 {
            return Err(LinkError::Key);
        }
        let report = |sides: &[Side; 2], games: &[GameOut]| -> Vec<parry::GameReport> {
            games
                .iter()
                .map(|game| parry::GameReport {
                    winner: game.winner,
                    // Project+ has no stages on parry.gg yet (§20.5).
                    stage: None,
                    players: [0, 1].map(|slot| {
                        sides[slot]
                            .users
                            .iter()
                            .zip(game.characters[slot].iter())
                            .filter_map(|(user, &kind)| Some((user.clone(), vec![ids::parry_character(kind)?])))
                            .collect()
                    }),
                })
                .collect()
        };
        match op {
            Op::Call { set } => self.0.call_match(set).await?,
            Op::CheckIn { set, slot } => self.0.check_in(set, *slot, true).await?,
            Op::Start { set } => self.0.start_match(set).await?,
            Op::Games { set, sides, games } => self.0.report_games(set, &report(sides, games), false).await?,
            Op::Report { set, winner, dq: true, .. } => self.0.report_forfeit(set, 1 - winner).await?,
            Op::Report { set, sides, winner, score, games, again, .. } => {
                let games = report(sides, &games_or_score(games, *winner, *score));
                match self.0.report_games(set, &games, true).await {
                    // A result there already, that this one replaces: taken back first.
                    Err(parry::Error::Refused(_)) if *again => {
                        self.0.reset_match(set).await?;
                        self.0.report_games(set, &games, true).await?
                    }
                    done => done?,
                }
            }
            Op::Reset { set } => self.0.reset_match(set).await?,
        }
        Ok(())
    }
}

/// The platform behind a tournament, with whose credentials it is used.
pub(crate) enum Adapter {
    StartGg(StartGg),
    Parry(Parry),
}

impl Adapter {
    pub(crate) async fn of(state: &AppState, code: &str, platform: &str) -> Result<Adapter, LinkError> {
        match platform {
            PARRY => {
                let key = state.cfg.parry.key();
                Ok(Adapter::Parry(Parry(parry::Client::new(&state.cfg.parry.parry_url, key), key.is_some())))
            }
            _ => {
                let token = match state.cfg.startgg.token() {
                    Some(token) => Some(token.to_string()),
                    None => owner_token(state, code).await,
                };
                let token = token.ok_or(LinkError::Token)?;
                Ok(Adapter::StartGg(StartGg(startgg::Client::new(&state.cfg.startgg.startgg_api_url, &token))))
            }
        }
    }

    pub(crate) async fn read(&self, event: &str) -> Result<EventRead, LinkError> {
        match self {
            Adapter::StartGg(p) => p.read(event).await,
            Adapter::Parry(p) => p.read(event).await,
        }
    }

    pub(crate) async fn write(&self, op: &Op) -> Result<(), LinkError> {
        match self {
            Adapter::StartGg(p) => p.write(op).await,
            Adapter::Parry(p) => p.write(op).await,
        }
    }
}

/// The OAuth token of the tournament's owner here, linked with what running one needs.
pub(crate) async fn owner_token(state: &AppState, code: &str) -> Option<String> {
    let owner: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT s.uid, l.scopes FROM tournament_staff s
         JOIN platform_links l ON l.uid = s.uid AND l.platform = $2
         WHERE s.code = $1 AND s.role = 'owner'",
    )
    .bind(code)
    .bind(STARTGG)
    .fetch_optional(&state.pool)
    .await
    .ok()
    .flatten();
    match owner {
        Some((uid, scopes)) if scopes.split(' ').any(|scope| scope == "tournament.manager") => {
            links::access_token(state, uid).await.ok().flatten()
        }
        _ => None,
    }
}

/// Whether this server may write to that tournament (`PLATFORM_WRITES_ONLY`).
fn writable(state: &AppState, platform: &str, tournament: &str) -> bool {
    let only = state.cfg.platform_writes_only.trim();
    only.is_empty() || only.split(',').any(|allowed| allowed.trim() == format!("{platform}:{tournament}"))
}

// ---------------------------------------------------------------- following

/// Each linked event's lock, by tournament and event.
type Locks = Mutex<HashMap<(String, i16), Arc<tokio::sync::Mutex<()>>>>;

/// One linked event is followed or written at a time.
static LOCKS: LazyLock<Locks> = LazyLock::new(Default::default);

fn lock_of(code: &str, event: i16) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    locks.entry((code.to_string(), event)).or_default().clone()
}

fn unix() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(sqlx::FromRow)]
struct Linked {
    platform: Option<String>,
    platform_ref: String,
}

async fn tournament_link(pool: &PgPool, code: &str) -> ApiResult<Linked> {
    sqlx::query_as("SELECT platform, platform_ref FROM tournaments WHERE code = $1")
        .bind(code)
        .fetch_optional(pool)
        .await?
        .ok_or_else(super::no_tournament)
}

async fn link_of(pool: &PgPool, code: &str, event: i16) -> ApiResult<Option<Link>> {
    let row: Option<(Option<Db<Link>>,)> =
        sqlx::query_as("SELECT platform FROM tournament_events WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .fetch_optional(pool)
            .await?;
    Ok(row.and_then(|(link,)| link.map(|Db(link)| link)))
}

/// Files how the platform answered (or did not) in the event's link.
async fn note(state: &AppState, code: &str, event: i16, error: Option<&LinkError>) -> ApiResult<()> {
    let mut tx = state.pool.begin().await?;
    let row: Option<(Option<Db<Link>>,)> =
        sqlx::query_as("SELECT platform FROM tournament_events WHERE code = $1 AND event = $2 FOR UPDATE")
            .bind(code)
            .bind(event)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((Some(Db(mut link)),)) = row else { return Ok(()) };
    link.tried_at = Some(unix());
    let before = (link.problem.clone(), link.detail.clone());
    match error {
        Some(e) => {
            link.problem = e.problem().into();
            link.detail = e.detail();
        }
        None => {
            link.problem.clear();
            link.detail.clear();
        }
    }
    sqlx::query("UPDATE tournament_events SET platform = $3 WHERE code = $1 AND event = $2")
        .bind(code)
        .bind(event)
        .bind(Db(&link))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if before != (link.problem, link.detail) {
        super::changes::mark(state, code, false);
    }
    Ok(())
}

/// The platform did not answer (or cannot be used): the sets called here that it has not been
/// told of are held until it answers again (§6.2), and the staff see why.
async fn failed(state: &AppState, code: &str, event: i16, e: &LinkError) -> ApiResult<()> {
    if e.transient() {
        let unwritten: Vec<(i32,)> = sqlx::query_as(
            "SELECT DISTINCT set_id FROM tournament_platform_writes
             WHERE code = $1 AND event = $2 AND state = 'queued' AND op->>'op' = 'call' AND set_id IS NOT NULL",
        )
        .bind(code)
        .bind(event)
        .fetch_all(&state.pool)
        .await?;
        if !unwritten.is_empty() {
            super::change_run_as(state, code, event, None, |run, _, _, _, link| {
                let Some(link) = link.as_mut() else { return Ok(()) };
                for &(id,) in &unwritten {
                    let id = id as SetId;
                    if run.live().contains_key(&id) && !run.held(id) && run.hold(id).is_ok() {
                        link.link_held.insert(id);
                    }
                }
                Ok(())
            })
            .await?;
        }
    }
    note(state, code, event, Some(e)).await
}

/// Writes what is queued for the event, in order, until the platform does not answer.
async fn flush_locked(
    state: &AppState,
    code: &str,
    event: i16,
    platform: &str,
    tournament: &str,
    adapter: &Adapter,
) -> ApiResult<Result<(), LinkError>> {
    loop {
        let next: Option<(i64, Db<Op>)> = sqlx::query_as(
            "SELECT id, op FROM tournament_platform_writes WHERE code = $1 AND event = $2 AND state = 'queued'
             ORDER BY id LIMIT 1",
        )
        .bind(code)
        .bind(event)
        .fetch_optional(&state.pool)
        .await?;
        let Some((id, Db(op))) = next else { return Ok(Ok(())) };
        let done = if writable(state, platform, tournament) {
            adapter.write(&op).await
        } else {
            Err(LinkError::Refused("this server writes to its test tournaments only".into()))
        };
        match done {
            Ok(()) => {
                sqlx::query(
                    "UPDATE tournament_platform_writes SET state = 'done', tries = tries + 1, error = '',
                        tried_at = now(), done_at = now() WHERE id = $1",
                )
                .bind(id)
                .execute(&state.pool)
                .await?;
            }
            Err(e) => {
                let transient = e.transient();
                // A refusal may be the platform a moment behind itself (parry.gg makes a match
                // ready a moment after the result before it): tried again, at the next follow,
                // before it counts as refused. Nothing after it is written meanwhile.
                let (tries,): (i32,) = sqlx::query_as("SELECT tries FROM tournament_platform_writes WHERE id = $1")
                    .bind(id)
                    .fetch_one(&state.pool)
                    .await?;
                let again = !transient && tries + 1 < REFUSED_TRIES;
                let why = match e.detail() {
                    detail if detail.is_empty() => e.problem().to_string(),
                    detail => detail,
                };
                sqlx::query(
                    "UPDATE tournament_platform_writes SET state = $2, tries = tries + 1, error = $3, tried_at = now()
                     WHERE id = $1",
                )
                .bind(id)
                .bind(if transient || again { "queued" } else { "failed" })
                .bind(&why)
                .execute(&state.pool)
                .await?;
                tracing::warn!(code, event, write = id, what = op.what(), "tournaments: the platform: {why}");
                if transient {
                    return Ok(Err(e));
                }
                if again {
                    return Ok(Ok(()));
                }
            }
        }
    }
}

/// [`flush`] as a task of its own (a change here starts one; a failed flush changes the run).
pub fn flush_later(state: AppState, code: String, event: i16) {
    let task: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> = Box::pin(flush(state, code, event));
    tokio::spawn(task);
}

/// Writes what is queued for a linked event now (after a change here).
pub async fn flush(state: AppState, code: String, event: i16) {
    let lock = lock_of(&code, event);
    let _held = lock.lock().await;
    let result = async {
        let tour = tournament_link(&state.pool, &code).await?;
        let Some(platform) = tour.platform else { return Ok(()) };
        let adapter = match Adapter::of(&state, &code, &platform).await {
            Ok(adapter) => adapter,
            Err(e) => return failed(&state, &code, event, &e).await,
        };
        match flush_locked(&state, &code, event, &platform, &tour.platform_ref, &adapter).await? {
            Ok(()) => Ok(()),
            Err(e) => failed(&state, &code, event, &e).await,
        }
    }
    .await;
    if let Err(e) = result {
        tracing::warn!(code, event, "tournaments: writing to the platform: {}", e.message);
    }
}

/// The accounts the platform's people are, for this tournament: a TO's match, else a link.
async fn accounts_of(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    platform: &str,
    people: &[&str],
) -> ApiResult<HashMap<String, Uuid>> {
    let linked: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT platform_user_id, uid FROM platform_links
         WHERE platform = $1 AND platform_user_id = ANY($2) AND tournament_seen_by(uid)",
    )
    .bind(platform)
    .bind(people)
    .fetch_all(&mut **tx)
    .await?;
    let matched: Vec<(String, Uuid)> = sqlx::query_as(
        "SELECT platform_user_id, matched_uid FROM tournament_platform_entrants
         WHERE code = $1 AND platform_user_id = ANY($2) AND matched_uid IS NOT NULL",
    )
    .bind(code)
    .bind(people)
    .fetch_all(&mut **tx)
    .await?;
    let mut out: HashMap<String, Uuid> = linked.into_iter().collect();
    out.extend(matched);
    Ok(out)
}

/// Makes the event's entries the platform's entrants, each with the accounts its people are.
/// Before the bracket runs here, entries the platform does not have go (an event entered here
/// before it was linked, someone who withdrew there).
async fn sync_entries(
    tx: &mut Transaction<'_, Postgres>,
    code: &str,
    event: i16,
    platform: &str,
    entrants: &[Entrant],
    running: bool,
) -> ApiResult<()> {
    let ids: Vec<&str> = entrants.iter().map(|e| e.id.as_str()).collect();
    if !running {
        sqlx::query(
            "DELETE FROM tournament_entries WHERE code = $1 AND event = $2
               AND (platform_entrant IS NULL OR platform_entrant <> ALL($3))",
        )
        .bind(code)
        .bind(event)
        .bind(&ids)
        .execute(&mut **tx)
        .await?;
    }
    let people: Vec<&str> = entrants.iter().flat_map(|e| e.people.iter().map(String::as_str)).collect();
    let accounts = accounts_of(tx, code, platform, &people).await?;
    let mut wanted: Vec<(i64, Vec<Uuid>)> = Vec::new();
    for entrant in entrants {
        let (entry,): (i64,) = sqlx::query_as(
            "INSERT INTO tournament_entries (code, event, platform_entrant, platform_name, seed)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (code, event, platform_entrant) WHERE platform_entrant IS NOT NULL DO UPDATE SET
                platform_name = EXCLUDED.platform_name,
                seed = CASE WHEN $6 THEN tournament_entries.seed ELSE EXCLUDED.seed END
             RETURNING id",
        )
        .bind(code)
        .bind(event)
        .bind(&entrant.id)
        .bind(entrant.name.chars().take(100).collect::<String>())
        .bind(entrant.seed.map(|seed| seed as i32))
        .bind(running)
        .fetch_one(&mut **tx)
        .await?;
        let mut uids: Vec<Uuid> = Vec::new();
        for person in &entrant.people {
            if let Some(&uid) = accounts.get(person) {
                if !uids.contains(&uid) {
                    uids.push(uid);
                }
            }
        }
        wanted.push((entry, uids));
    }
    // Who is no longer in an entry goes first, so an account matched to another entrant moves.
    for (entry, uids) in &wanted {
        sqlx::query("DELETE FROM tournament_entry_members WHERE entry = $1 AND uid <> ALL($2)")
            .bind(entry)
            .bind(uids)
            .execute(&mut **tx)
            .await?;
    }
    for (entry, uids) in &wanted {
        for uid in uids {
            sqlx::query(
                "INSERT INTO tournament_entry_members (entry, code, event, uid) VALUES ($1, $2, $3, $4)
                 ON CONFLICT DO NOTHING",
            )
            .bind(entry)
            .bind(code)
            .bind(event)
            .bind(uid)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The entries of a linked event again from what was last read (a TO matched someone by hand).
pub async fn resync(state: &AppState, code: &str) -> ApiResult<()> {
    let tour = tournament_link(&state.pool, code).await?;
    let Some(platform) = tour.platform else { return Ok(()) };
    let events: Vec<(i16,)> =
        sqlx::query_as("SELECT event FROM tournament_events WHERE code = $1 AND platform IS NOT NULL")
            .bind(code)
            .fetch_all(&state.pool)
            .await?;
    for (event,) in events {
        let mut tx = state.pool.begin().await?;
        let row = super::lock_event(&mut tx, code, event).await?;
        if let Some(Db(link)) = &row.platform {
            sync_entries(&mut tx, code, event, &platform, &link.entrants, row.run.is_some()).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Each set's length, where the platform's round has one a set here can be (best of 3, 5, 7).
fn lengths(
    mirror: &tournament::Mirror,
    sets: &[PlatformSet],
    rounds: &HashMap<i32, u8>,
) -> std::collections::BTreeMap<SetId, u8> {
    let round: HashMap<&str, i32> = sets.iter().map(|set| (set.id.as_str(), set.round)).collect();
    mirror
        .platform
        .iter()
        .enumerate()
        .filter_map(|(id, platform)| {
            let best_of = *rounds.get(round.get(platform.as_str())?)?;
            [3, 5, 7].contains(&best_of).then_some((id as SetId, best_of))
        })
        .collect()
}

/// Reads a linked event from its platform and brings this one in line: entrants, the bracket
/// once it is started there, the results and holds its staff made there. Writes what is queued
/// first; reads back results only when nothing is left to write.
pub async fn follow(state: &AppState, code: &str, event: i16) -> ApiResult<()> {
    let lock = lock_of(code, event);
    let _held = lock.lock().await;
    let tour = tournament_link(&state.pool, code).await?;
    let Some(platform) = tour.platform.clone() else { return Ok(()) };
    let Some(link) = link_of(&state.pool, code, event).await? else { return Ok(()) };
    let adapter = match Adapter::of(state, code, &platform).await {
        Ok(adapter) => adapter,
        Err(e) => return failed(state, code, event, &e).await,
    };
    let flushed = flush_locked(state, code, event, &platform, &tour.platform_ref, &adapter).await?;
    let read = match adapter.read(&link.event).await {
        Ok(read) => read,
        Err(e) => return failed(state, code, event, &e).await,
    };
    if let Err(e) = &flushed {
        failed(state, code, event, e).await?;
    }
    let mirror = match &read.sets {
        Some(sets) => match tournament::mirror(sets) {
            Ok(mirror) => Some(mirror),
            Err(e) => return note(state, code, event, Some(&LinkError::Shape(e.to_string()))).await,
        },
        None => None,
    };
    // The event here: its link, its entries, its run once the bracket is started there.
    let at = super::now();
    let mut tx = state.pool.begin().await?;
    let row = super::lock_event(&mut tx, code, event).await?;
    let Some(Db(mut link)) = row.platform.clone() else { return Ok(()) };
    let before = link.clone();
    link.id = read.id.clone();
    link.name = read.name.chars().take(100).collect();
    link.players = read.players;
    link.bracket = read.bracket.clone();
    link.phase = read.phase.clone();
    link.started = read.started;
    link.entrants = read.entrants;
    link.read_at = Some(unix());
    link.tried_at = link.read_at;
    match &flushed {
        Ok(()) => {
            link.problem.clear();
            link.detail.clear();
        }
        Err(e) => {
            link.problem = e.problem().into();
            link.detail = e.detail();
        }
    }
    let mut run = row.run()?;
    // The bracket started there, or started again (seeded anew), is run here from where it is.
    // start.gg takes the grand final's reset out once the bracket finished without it: the same
    // bracket, its last set skipped here.
    let same_sets = |mirror: &tournament::Mirror, run: &Run| {
        let last = run.bracket().sets().last();
        mirror.platform == link.sets
            || (mirror.platform.len() + 1 == link.sets.len()
                && link.sets.starts_with(&mirror.platform)
                && last.is_some_and(|set| {
                    set.side == tournament::Side::GrandFinalReset
                        && run.bracket().status(set.id) == Ok(tournament::Status::Skipped)
                }))
    };
    let rebuild = match (&mirror, &run) {
        (Some(mirror), None) => Some(mirror),
        (Some(mirror), Some(run)) if !same_sets(mirror, run) => Some(mirror),
        _ => None,
    };
    // Started here and not there any more: its bracket was reset there.
    let unstarted = mirror.is_none() && !read.started && run.is_some();
    sync_entries(&mut tx, code, event, &platform, &link.entrants, run.is_some() && !unstarted && rebuild.is_none())
        .await?;
    let mut called = Vec::new();
    if let Some(mirror) = rebuild {
        let seeded: BTreeSet<Seed> = link.entrants.iter().filter_map(|e| e.seed).collect();
        if (1..=mirror.entrants).any(|seed| !seeded.contains(&seed)) {
            tx.rollback().await?;
            return note(state, code, event, Some(&LinkError::Shape("a seed without its entrant".into()))).await;
        }
        let rules = row.settings.rules();
        let made =
            Run::mirror(mirror, lengths(mirror, read.sets.as_deref().unwrap_or_default(), &read.rounds), at, rules)
                .map_err(super::run_error)?;
        link.sets = mirror.platform.clone();
        link.flipped = mirror.flipped.clone();
        link.on_stream.clear();
        link.link_held.clear();
        let seats = super::Seats::load(&mut tx, code, event).await?;
        called = super::save(&mut tx, code, event, &made, &BTreeSet::new(), &seats).await?;
        sqlx::query(
            "UPDATE tournament_events SET started_at = COALESCE(started_at, now()) WHERE code = $1 AND event = $2",
        )
        .bind(code)
        .bind(event)
        .execute(&mut *tx)
        .await?;
        // The sets that can be played are called there as they are here.
        let calls: Vec<(SetId, Op)> =
            made.live().keys().map(|&id| (id, Op::Call { set: link.sets[id as usize].clone() })).collect();
        enqueue(&mut tx, code, event, &calls).await?;
        tracing::info!(code, event, sets = made.bracket().sets().len(), "tournaments: a linked bracket runs here");
        run = Some(made);
    } else if unstarted {
        sqlx::query(
            "UPDATE tournament_events SET run = NULL, state = 'registration', started_at = NULL, completed_at = NULL
             WHERE code = $1 AND event = $2",
        )
        .bind(code)
        .bind(event)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE tournament_entries SET place = NULL WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .execute(&mut *tx)
            .await?;
        link.sets.clear();
        link.flipped.clear();
        tracing::info!(code, event, "tournaments: a linked bracket was reset on its platform");
        run = None;
    }
    sqlx::query("UPDATE tournament_events SET platform = $3 WHERE code = $1 AND event = $2")
        .bind(code)
        .bind(event)
        .bind(Db(&link))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // (When it was read says nothing new.)
    if (Link { read_at: before.read_at, tried_at: before.tried_at, ..link.clone() }) != before {
        super::changes::mark(state, code, true);
    }
    for (uid, set) in called {
        let told = json!({"type": "tournament", "code": code, "event": event, "change": "called", "set": set});
        state.social.notify(&uid.to_string(), told.to_string());
    }
    let (Some(mirror), Some(_), None, Ok(())) = (&mirror, &run, rebuild, &flushed) else {
        if rebuild.is_some() {
            flush_locked(state, code, event, &platform, &tour.platform_ref, &adapter).await?.ok();
        }
        return Ok(());
    };
    // What the platform's staff did there: its results, its stream.
    let results = mirror.results.clone();
    let streamed: BTreeSet<SetId> =
        (0..link.sets.len() as SetId).filter(|&id| read.on_stream.contains(&link.sets[id as usize])).collect();
    let changed = super::change_run_as(state, code, event, Some(&results), |run, rules, at, _, link| {
        let Some(link) = link.as_mut() else { return Ok(()) };
        let changed = reconcile(run, &results, at, rules);
        if !changed.is_empty() {
            tracing::info!(code, event, ?changed, "tournaments: results from the platform");
        }
        for (&id, live) in run.live().clone().iter() {
            if streamed.contains(&id) && !link.on_stream.contains(&id) {
                if !live.held() {
                    run.hold(id).ok();
                }
                link.on_stream.insert(id);
            }
        }
        for id in link.on_stream.clone() {
            if !streamed.contains(&id) {
                if run.held(id) && run.live().contains_key(&id) {
                    run.release(id, at).ok();
                }
                link.on_stream.remove(&id);
            }
        }
        // The platform answers again: the sets called meanwhile go on.
        for id in std::mem::take(&mut link.link_held) {
            if run.live().contains_key(&id) && run.held(id) && !link.on_stream.contains(&id) {
                run.release(id, at).ok();
            }
        }
        Ok(())
    })
    .await?;
    if changed {
        flush_locked(state, code, event, &platform, &tour.platform_ref, &adapter).await?.ok();
    }
    Ok(())
}

/// Follows every linked event: every 10 s while its bracket runs, every minute before and after,
/// and at once when it has writes waiting.
pub async fn follower(state: AppState) {
    let mut every = tokio::time::interval(Duration::from_secs(5));
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let due: Vec<(String, i16, String, Option<i64>, bool)> = match sqlx::query_as(
            "SELECT e.code, e.event, e.state, (e.platform->>'triedAt')::bigint,
                    EXISTS (SELECT 1 FROM tournament_platform_writes w
                            WHERE w.code = e.code AND w.event = e.event AND w.state = 'queued')
             FROM tournament_events e JOIN tournaments t ON t.code = e.code
             WHERE t.platform IS NOT NULL AND t.state = 'open' AND e.platform IS NOT NULL
             ORDER BY e.code, e.event",
        )
        .fetch_all(&state.pool)
        .await
        {
            Ok(due) => due,
            Err(e) => {
                tracing::warn!("tournaments: the linked events: {e}");
                continue;
            }
        };
        let now = unix();
        for (code, event, phase, tried, queued) in due {
            let every = if phase == "running" { READ_RUNNING } else { READ_WAITING };
            if !queued && tried.is_some_and(|tried| now - tried < every) {
                continue;
            }
            if let Err(e) = follow(&state, &code, event).await {
                tracing::warn!(code, event, "tournaments: following its platform: {}", e.message);
            }
        }
    }
}

// ---------------------------------------------------------------- linking, entering, starting

/// Links an event here to one of the linked tournament's events there (`typed`: its address), or
/// takes the link away (None), before the event runs here; reads it at once.
pub async fn link(state: &AppState, code: &str, event: i16, typed: Option<&str>) -> ApiResult<()> {
    let tour = tournament_link(&state.pool, code).await?;
    let slug = match (typed, tour.platform.as_deref()) {
        (None, _) => None,
        (Some(typed), Some(platform)) => Some(
            event_slug(platform, &tour.platform_ref, typed)
                .ok_or_else(|| ApiError::bad_request("invalid", "That is not an event of the tournament there."))?,
        ),
        (Some(_), None) => return Err(super::wrong_state("The tournament is not played from start.gg or parry.gg.")),
    };
    let mut tx = state.pool.begin().await?;
    let row = super::lock_event(&mut tx, code, event).await?;
    let same = row.platform.as_ref().map(|Db(link)| link.event.as_str()) == slug.as_deref();
    if !same && row.run.is_some() {
        return Err(super::wrong_state("The event has started."));
    }
    if !same {
        let link = slug.as_ref().map(|slug| Db(Link { event: slug.clone(), ..Default::default() }));
        sqlx::query("UPDATE tournament_events SET platform = $3 WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .bind(link)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM tournament_platform_writes WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .execute(&mut *tx)
            .await?;
        // Its entries are the platform's from now on; taken back, the event has none.
        sqlx::query("DELETE FROM tournament_entries WHERE code = $1 AND event = $2")
            .bind(code)
            .bind(event)
            .execute(&mut *tx)
            .await?;
        tracing::info!(code, event, platform_event = ?slug, "tournaments: an event's link");
    }
    tx.commit().await?;
    if slug.is_some() {
        follow(state, code, event).await?;
    }
    Ok(())
}

/// The platform's events that a tournament here could follow: when it has one event not linked
/// yet and the platform one event not followed by another, the two are linked (`events`: the
/// platform tournament's events by the name in their address).
pub async fn link_alone(state: &AppState, code: &str, events: &[String]) -> ApiResult<()> {
    let ours: Vec<(i16, Option<Db<Link>>, bool)> =
        sqlx::query_as("SELECT event, platform, run IS NOT NULL FROM tournament_events WHERE code = $1 ORDER BY event")
            .bind(code)
            .fetch_all(&state.pool)
            .await?;
    let followed: Vec<&str> =
        ours.iter().filter_map(|(_, link, _)| link.as_ref().map(|l| l.0.event.as_str())).collect();
    let free: Vec<&String> = events.iter().filter(|slug| !followed.contains(&slug.as_str())).collect();
    let unlinked: Vec<i16> =
        ours.iter().filter(|(_, link, run)| link.is_none() && !run).map(|(event, _, _)| *event).collect();
    if let ([event], [slug], true) = (&unlinked[..], &free[..], followed.is_empty()) {
        let tour = tournament_link(&state.pool, code).await?;
        let typed = slug.rsplit('/').next().unwrap_or(slug);
        if tour.platform.is_some() {
            link(state, code, *event, Some(typed)).await?;
        }
    }
    Ok(())
}

/// What Enter does in a linked event: on start.gg, the player's linked start.gg account is
/// entered there with the TO's token (§6.6), then read back; on parry.gg there is no such call
/// (409 `on_platform` with the event's page).
pub async fn enter(state: &AppState, code: &str, event: i16, uid: Uuid) -> ApiResult<()> {
    let tour = tournament_link(&state.pool, code).await?;
    let Some(platform) = tour.platform.clone() else { return Ok(()) };
    let Some(link) = link_of(&state.pool, code, event).await? else { return Ok(()) };
    if platform == PARRY {
        return Err(on_platform(PARRY));
    }
    let user: Option<(String,)> =
        sqlx::query_as("SELECT platform_user_id FROM platform_links WHERE uid = $1 AND platform = $2")
            .bind(uid)
            .bind(STARTGG)
            .fetch_optional(&state.pool)
            .await?;
    let Some((user,)) = user else {
        return Err(ApiError::conflict("link_first", "Link start.gg first."));
    };
    let (Ok(user), Ok(event_id)) = (user.parse::<u64>(), link.id.parse::<u64>()) else {
        return Err(super::wrong_state("The event was not read from start.gg yet."));
    };
    if !writable(state, STARTGG, &tour.platform_ref) {
        return Err(on_platform(STARTGG));
    }
    let Ok(Adapter::StartGg(StartGg(client))) = Adapter::of(state, code, STARTGG).await else {
        return Err(on_platform(STARTGG));
    };
    if let Err(e) = client.register(event_id, user).await {
        tracing::warn!(code, event, %uid, "start.gg: entering a player: {e}");
        return Err(on_platform(STARTGG));
    }
    tracing::info!(code, event, %uid, "start.gg: a player entered from the launcher");
    follow(state, code, event).await
}

/// Starts a linked event's bracket where the platform lets this server (parry.gg's
/// `StartBracket`); on start.gg its staff start it there (409 `on_platform`).
pub async fn start(state: &AppState, code: &str, event: i16) -> ApiResult<()> {
    let tour = tournament_link(&state.pool, code).await?;
    let Some(link) = link_of(&state.pool, code, event).await? else { return Ok(()) };
    match tour.platform.as_deref() {
        Some(PARRY) if !link.bracket.is_empty() && writable(state, PARRY, &tour.platform_ref) => {
            let key = state.cfg.parry.key().ok_or_else(|| on_platform(PARRY))?;
            let client = parry::Client::new(&state.cfg.parry.parry_url, Some(key));
            if let Err(e) = client.start_bracket(&link.bracket).await {
                tracing::warn!(code, event, "parry.gg: starting the bracket: {e}");
                return Err(on_platform(PARRY));
            }
            tracing::info!(code, event, "parry.gg: the bracket was started from here");
            follow(state, code, event).await
        }
        Some(platform) => Err(on_platform(platform)),
        None => Ok(()),
    }
}

/// 409 `on_platform`: that is done on the platform (decision 74); `url` is where.
pub fn on_platform(platform: &str) -> ApiError {
    let name = if platform == PARRY { "parry.gg" } else { "start.gg" };
    ApiError::conflict("on_platform", format!("That is done on {name}."))
}

/// Whether an event is linked (its entries, seeds and start are the platform's).
pub(super) fn is_linked(row: &super::Event) -> bool {
    row.platform.is_some()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventLinkReq {
    /// The event's address on the platform, or its name in it; null takes the link away.
    pub event: Option<String>,
}

/// `PUT /v1/tournaments/<code>/events/<n>/platform {event}`: which event of the linked tournament
/// on start.gg or parry.gg this one is played from; its admins, before it starts here. Reads it at
/// once: from then on its entrants, seeds and bracket are the platform's. 400 `invalid` for an
/// address that is not one of that tournament's events, 409 `state` once started.
pub async fn set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((code, event)): Path<(String, i16)>,
    Json(req): Json<EventLinkReq>,
) -> ApiResult<Json<Value>> {
    let code = code_of(&code)?;
    let user = super::staff(&state, &headers, &code, Role::Admin).await?;
    super::fetch_event(&state.pool, &code, event).await?;
    link(&state, &code, event, req.event.as_deref()).await?;
    super::answer(&state, &code, Some(&user)).await
}

/// The event's link as the view shows it: what is followed there, whether it answers, and for its
/// staff what was not written (`failed`: the platform refused it; `queued`: waits for it).
pub(super) async fn view(
    pool: &PgPool,
    code: &str,
    event: i16,
    platform: &str,
    link: &Link,
    staff: bool,
) -> ApiResult<Value> {
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM tournament_platform_writes WHERE code = $1 AND event = $2 GROUP BY state",
    )
    .bind(code)
    .bind(event)
    .fetch_all(pool)
    .await?;
    let count = |state: &str| counts.iter().find(|(s, _)| s == state).map_or(0, |(_, n)| *n);
    let mut out = json!({
        "event": link.event,
        "url": event_url(platform, &link.event),
        "name": link.name,
        "started": link.started,
        "readAt": link.read_at,
        "down": link.down(),
        "queued": count("queued"),
    });
    if staff {
        // (Read as JSON: a row this cannot read as a write takes nothing else out of the view.)
        let failed: Vec<(i32, Db<Value>, String, chrono::DateTime<chrono::Utc>)> = sqlx::query_as(
            "SELECT COALESCE(set_id, -1), op, error, COALESCE(tried_at, created_at) FROM tournament_platform_writes
             WHERE code = $1 AND event = $2 AND (state = 'failed' OR (state = 'queued' AND tries > 0))
             ORDER BY id DESC LIMIT $3",
        )
        .bind(code)
        .bind(event)
        .bind(FAILED_SHOWN)
        .fetch_all(pool)
        .await?;
        out["problem"] = json!(link.problem);
        out["detail"] = json!(link.detail);
        out["done"] = json!(count("done"));
        out["failed"] = json!(count("failed"));
        out["admin"] = json!(admin_url(
            platform,
            link.event.split('/').nth(if platform == PARRY { 0 } else { 1 }).unwrap_or_default()
        ));
        out["writes"] = json!(failed
            .iter()
            .map(|(set, Db(op), error, at)| {
                let what = serde_json::from_value::<Op>(op.clone())
                    .map(|op| op.what().to_string())
                    .unwrap_or_else(|_| op["op"].as_str().unwrap_or_default().to_string());
                json!({"set": set, "what": what, "error": error, "at": at})
            })
            .collect::<Vec<_>>());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tournament::Format;

    #[test]
    fn an_events_address() {
        let t = "test-9197";
        for typed in [
            "https://www.start.gg/tournament/test-9197/event/project-singles",
            "https://start.gg/tournament/test-9197/event/project-singles/brackets/2461559/3537741",
            "tournament/test-9197/event/project-singles",
            "event/project-singles",
            "project-singles",
        ] {
            assert_eq!(
                event_slug(STARTGG, t, typed).as_deref(),
                Some("tournament/test-9197/event/project-singles"),
                "{typed}"
            );
        }
        assert_eq!(event_slug(STARTGG, t, "tournament/other/event/project-singles"), None, "another tournament's");
        assert_eq!(event_slug(STARTGG, t, ""), None);
        for typed in ["https://parry.gg/test-01a1f586/p-singles/main/bracket", "test-01a1f586/p-singles", "p-singles"] {
            assert_eq!(
                event_slug(PARRY, "test-01a1f586", typed).as_deref(),
                Some("test-01a1f586/p-singles"),
                "{typed}"
            );
        }
        assert_eq!(event_slug(PARRY, "test-01a1f586", "elsewhere/p-singles"), None);
        assert_eq!(event_url(STARTGG, "tournament/a/event/b"), "https://www.start.gg/tournament/a/event/b");
        assert_eq!(event_url(PARRY, "a/b"), "https://parry.gg/a/b");
    }

    /// A platform's bracket of four, double elimination with its reset, made by the engine and
    /// given the platform's ids, its grand final's slots the other way round.
    fn linked_four() -> (Run, Link) {
        let bracket = tournament::Bracket::new(Format::DoubleElimination { grand_final_reset: true }, 4).unwrap();
        let mirror = tournament::Mirror {
            format: bracket.format(),
            entrants: 4,
            sets: bracket.sets().to_vec(),
            platform: (0..bracket.sets().len()).map(|i| format!("p{i}")).collect(),
            flipped: bracket.sets().iter().map(|set| set.side == tournament::Side::GrandFinal).collect(),
            results: vec![None; bracket.sets().len()],
        };
        let run = Run::mirror(&mirror, Default::default(), 0, Rules::default()).unwrap();
        let link = Link {
            sets: mirror.platform.clone(),
            flipped: mirror.flipped.clone(),
            entrants: (1..=4)
                .map(|seed| Entrant {
                    id: format!("e{seed}"),
                    seed: Some(seed),
                    users: vec![format!("u{seed}")],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        (run, link)
    }

    #[test]
    fn what_a_change_writes() {
        let (run, link) = linked_four();
        let rules = Rules::default();
        let first: Vec<SetId> = run.live().keys().copied().collect();
        assert_eq!(first.len(), 2);
        // Staff enter a result: reported, and the sets it makes ready called.
        let mut after = run.clone();
        after.report(first[0], 0, [2, 1], 10, rules).unwrap();
        let ops = writes(STARTGG, &run, &after, &link, None);
        let Op::Report { set, sides, winner, score, dq, again, .. } = &ops[0].1 else { panic!("{ops:?}") };
        assert_eq!((set.as_str(), *winner, *score, *dq, *again), ("p0", 0, [2, 1], false, false));
        assert_eq!(sides.clone().map(|s| s.entrant), ["e1".to_string(), "e4".to_string()]);
        // Nothing is ready yet but the other first set: no new call.
        assert_eq!(ops.len(), 1, "{ops:?}");
        // A reset: taken back there, and the set called again.
        let mut reset = after.clone();
        reset.reset(first[0], true, 20, rules).unwrap();
        let ops = writes(STARTGG, &after, &reset, &link, None);
        assert_eq!(ops, vec![(first[0], Op::Reset { set: "p0".into() }), (first[0], Op::Call { set: "p0".into() })]);
        // The same winner with another score: a correction.
        let mut corrected = after.clone();
        corrected.amend(first[0], 0, [2, 0], false, 30, rules).unwrap();
        let ops = writes(STARTGG, &after, &corrected, &link, None);
        assert!(matches!(&ops[..], [(_, Op::Report { again: true, score: [2, 0], .. })]), "{ops:?}");
        // A forfeit: a DQ there.
        let mut forfeited = run.clone();
        forfeited.forfeit(first[1], 1, 40, rules).unwrap();
        let ops = writes(STARTGG, &run, &forfeited, &link, None);
        assert!(matches!(&ops[0].1, Op::Report { dq: true, winner: 0, .. }), "{ops:?}");
        // What the platform has already is not written back: a result read from it calls the
        // sets after it, and nothing more.
        let mut both = after.clone();
        both.report(first[1], 1, [0, 2], 50, rules).unwrap();
        let platform: Vec<Option<SetResult>> = both.bracket().results().to_vec();
        let ops = writes(STARTGG, &after, &both, &link, Some(&platform));
        assert!(ops.iter().all(|(_, op)| matches!(op, Op::Call { .. })), "{ops:?}");
        assert_eq!(ops.len(), 2, "the winners' and the losers' next sets: {ops:?}");
    }

    #[test]
    fn the_grand_finals_slots_are_the_platforms() {
        let (mut run, link) = linked_four();
        let rules = Rules::default();
        // Play to the grand final: the better seed wins every set.
        while let Some((&id, _)) = run.live().iter().next() {
            if run.bracket().sets()[id as usize].side == tournament::Side::GrandFinal {
                break;
            }
            let better = (0..2).min_by_key(|&slot| run.bracket().player(id, slot).unwrap()).unwrap();
            run.report(id, better, if better == 0 { [2, 0] } else { [0, 2] }, 1, rules).unwrap();
        }
        let grand = *run.live().keys().next().unwrap();
        assert!(link.flipped[grand as usize]);
        let mut after = run.clone();
        // The winners' side (slot 0 here) wins 2-1: slot 1 there.
        after.report(grand, 0, [2, 1], 2, rules).unwrap();
        let ops = writes(STARTGG, &run, &after, &link, None);
        let Op::Report { winner, score, sides, .. } = &ops[0].1 else { panic!("{ops:?}") };
        assert_eq!((*winner, *score), (1, [1, 2]));
        assert_eq!(sides[1].entrant, "e1");
    }

    #[test]
    fn the_platforms_results_are_the_results() {
        let (run, link) = linked_four();
        let rules = Rules::default();
        let first: Vec<SetId> = run.live().keys().copied().collect();
        // Entered there: both first sets, one a DQ.
        let mut there = run.clone();
        there.report(first[0], 1, [1, 2], 5, rules).unwrap();
        there.forfeit(first[1], 0, 5, rules).unwrap();
        let platform = there.bracket().results().to_vec();
        let mut here = run.clone();
        assert_eq!(reconcile(&mut here, &platform, 6, rules), first);
        assert!(here.bracket().results().iter().zip(&platform).all(|(a, b)| same(*a, *b)));
        assert_eq!(here.live().keys().collect::<Vec<_>>(), there.live().keys().collect::<Vec<_>>());
        // Taken back there: taken back here, the sets after it too.
        let mut back = here.clone();
        let platform = run.bracket().results().to_vec();
        reconcile(&mut back, &platform, 7, rules);
        assert!(back.bracket().results().iter().all(Option::is_none));
        // Nothing to do when they agree.
        let mut again = here.clone();
        assert!(reconcile(&mut again, here.bracket().results(), 8, rules).is_empty());
        let _ = link;
    }

    #[test]
    fn a_games_stage_and_characters_on_startgg() {
        let sides =
            [Side { entrant: "25340385".into(), users: vec![] }, Side { entrant: "25340387".into(), users: vec![] }];
        let games = [
            GameOut { winner: 0, stage: Some(0x01), characters: [vec![0x00], vec![0x09]] },
            GameOut { winner: 1, stage: Some(0x52), characters: [vec![0x00], vec![0x2c]] },
            GameOut { winner: 0, stage: None, characters: Default::default() },
        ];
        assert_eq!(
            startgg_games(&sides, 0, [2, 1], &games),
            vec![
                json!({"gameNum": 1, "winnerId": 25340385, "stageId": 418, "selections": [
                    {"entrantId": 25340385, "characterId": 1583}, {"entrantId": 25340387, "characterId": 1584}]}),
                // Venom and Giga Bowser are not start.gg's: left out.
                json!({"gameNum": 2, "winnerId": 25340387, "selections": [{"entrantId": 25340385, "characterId": 1583}]}),
                json!({"gameNum": 3, "winnerId": 25340385}),
            ]
        );
        // Without its games: made up from the score.
        assert_eq!(startgg_games(&sides, 1, [0, 2], &[]).len(), 2);
    }

    #[test]
    fn a_result_with_its_games_made_up() {
        assert_eq!(
            games_or_score(&[], 0, [2, 1]).iter().map(|g| g.winner).collect::<Vec<_>>(),
            [1, 0, 0],
            "the loser's first"
        );
        assert_eq!(games_or_score(&[], 1, [0, 0]).len(), 1, "won and lost only");
    }
}
