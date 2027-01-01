//! A tournament being played: its bracket and the sets that are called
//! (`docs/design/tournaments.md` §4).
//!
//! A [`Run`] keeps one rule true: **the sets that are called are exactly the bracket's ready sets.**
//! A result (played, forfeited, entered by staff) goes to the bracket, the sets it makes ready are
//! called at that moment, and a reset calls its set again. Everything takes the time, so a whole
//! tournament runs on a made-up clock.
//!
//! A result stands the moment its set ends. A player who disagrees **objects** to it for a short
//! while afterwards ([`Run::object`]): that changes nothing by itself, since the sets after it
//! may already be played; it is there for staff to see and decide.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::bracket::{Bracket, BracketError, SetResult, Status};
use crate::generate::{Format, Seed, Set, SetId, Source, BRACKET_VERSION};
use crate::live::{Absence, Game, GameBy, LiveError, LiveSet, RoomView, Step, Time, Verdict, Watch};

/// The tournament's settings a run needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    /// The set length, 1 to 9 and odd.
    pub best_of: u8,
    /// The set length from top `finals_from` on ([`Bracket::top`]).
    pub finals_best_of: u8,
    /// 0: every set is `best_of`.
    pub finals_from: u32,
    pub absence: Absence,
    /// Seconds a game one player reported waits for the other's answer before it counts. 0: it
    /// waits for as long as it takes.
    #[serde(default)]
    pub confirm_seconds: u32,
    /// Seconds after a set ended in which one of its players can object to its result. 0: never.
    #[serde(default)]
    pub object_seconds: u32,
    /// Nothing counts the sets' games (an Other Games event): a player reports each set
    /// ([`Run::report_by`]).
    #[serde(default)]
    pub manual: bool,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            best_of: 3,
            finals_best_of: 5,
            finals_from: 8,
            absence: Absence::default(),
            confirm_seconds: 60,
            object_seconds: 120,
            manual: false,
        }
    }
}

impl Rules {
    pub fn is_valid(&self) -> bool {
        let odd = |n: u8| n % 2 == 1 && n <= 9;
        odd(self.best_of) && odd(self.finals_best_of) && self.absence.seconds > 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Bracket(#[from] BracketError),
    #[error(transparent)]
    Live(#[from] LiveError),
    #[error("the set is not being played")]
    NotCalled,
    #[error("the time to object to that result has passed")]
    TooLate,
    #[error("nothing was said about that set")]
    NoObjection,
    #[error("the set lengths are 1, 3, 5, 7 or 9 and the absence time is not zero")]
    Rules,
    #[error("the stored run does not fit")]
    Stored,
}

/// Something a [`Run::tick`] did by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Happened {
    /// An absent player forfeited the set.
    Forfeit { set: SetId, loser: Seed },
    /// Neither player came: both forfeited the set, and `advances` goes on by a coin's toss.
    BothForfeit { set: SetId, seeds: [Seed; 2], advances: Seed },
}

/// A player's objection to the result of a set that has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Objection {
    /// The slot of the player who objects.
    pub slot: u8,
    pub at: Time,
}

/// A run as it is stored.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    version: u32,
    format: Format,
    entrants: u32,
    results: Vec<Option<SetResult>>,
    disqualified: BTreeSet<Seed>,
    live: BTreeMap<SetId, LiveSet>,
    hold: BTreeSet<SetId>,
    #[serde(default)]
    ended: BTreeMap<SetId, Time>,
    #[serde(default)]
    objections: BTreeMap<SetId, Objection>,
    #[serde(default)]
    games: BTreeMap<SetId, Vec<Game>>,
    /// A bracket whose sets were given ([`Run::mirror`]): the sets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sets: Option<Vec<Set>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lengths: BTreeMap<SetId, u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "Stored", try_from = "Stored")]
pub struct Run {
    bracket: Bracket,
    /// The called sets: the bracket's ready ones.
    live: BTreeMap<SetId, LiveSet>,
    /// Sets staff marked to be held when they are called (the stream), while their players are
    /// not known yet.
    hold: BTreeSet<SetId>,
    /// When each set got its result (a feed of what just finished, and the time to object).
    ended: BTreeMap<SetId, Time>,
    /// The results a player objected to, until staff answer.
    objections: BTreeMap<SetId, Objection>,
    /// The games of the sets that have their result, in order, where every one is known.
    games: BTreeMap<SetId, Vec<Game>>,
    /// The length of the sets that have their own, whatever the rules say (a platform's bracket
    /// gives each round's).
    lengths: BTreeMap<SetId, u8>,
}

impl From<Run> for Stored {
    fn from(run: Run) -> Stored {
        Stored {
            version: BRACKET_VERSION,
            format: run.bracket.format(),
            entrants: run.bracket.entrants(),
            results: run.bracket.results().to_vec(),
            disqualified: run.bracket.disqualified().clone(),
            live: run.live,
            hold: run.hold,
            ended: run.ended,
            objections: run.objections,
            games: run.games,
            sets: run.bracket.given().then(|| run.bracket.sets().to_vec()),
            lengths: run.lengths,
        }
    }
}

impl TryFrom<Stored> for Run {
    type Error = RunError;

    fn try_from(stored: Stored) -> Result<Run, RunError> {
        if stored.version != BRACKET_VERSION {
            return Err(RunError::Stored);
        }
        let bracket = match stored.sets {
            Some(sets) => {
                Bracket::restore_given(stored.format, stored.entrants, sets, &stored.results, stored.disqualified)?
            }
            None => Bracket::restore(stored.format, stored.entrants, &stored.results, stored.disqualified)?,
        };
        let run = Run {
            bracket,
            live: stored.live,
            hold: stored.hold,
            ended: stored.ended,
            objections: stored.objections,
            games: stored.games,
            lengths: stored.lengths,
        };
        if run.live.keys().copied().collect::<Vec<_>>() != run.bracket.ready() {
            return Err(RunError::Stored);
        }
        Ok(run)
    }
}

impl Run {
    /// The bracket starts at `now`: its first sets are called.
    pub fn start(format: Format, entrants: u32, now: Time, rules: Rules) -> Result<Run, RunError> {
        if !rules.is_valid() {
            return Err(RunError::Rules);
        }
        let mut run = Run {
            bracket: Bracket::new(format, entrants)?,
            live: BTreeMap::new(),
            hold: BTreeSet::new(),
            ended: BTreeMap::new(),
            objections: BTreeMap::new(),
            games: BTreeMap::new(),
            lengths: BTreeMap::new(),
        };
        run.sync(now, rules);
        Ok(run)
    }

    /// A bracket a platform owns starts being run here at `now` ([`crate::mirror`]): its sets as
    /// given, the results the platform already has, and each set's length where the platform
    /// gives one (`lengths`; the rest by `rules`). The sets that are ready are called.
    pub fn mirror(
        mirror: &crate::mirror::Mirror,
        lengths: BTreeMap<SetId, u8>,
        now: Time,
        rules: Rules,
    ) -> Result<Run, RunError> {
        if !rules.is_valid() || lengths.values().any(|&length| length % 2 == 0 || length > 9) {
            return Err(RunError::Rules);
        }
        let mut bracket = Bracket::with_sets(mirror.format, mirror.entrants, mirror.sets.clone())?;
        // In the sets' order every result's set is ready when its turn comes.
        for (id, result) in mirror.results.iter().enumerate() {
            if let Some(result) = result {
                bracket.record(id as SetId, *result)?;
            }
        }
        let mut run = Run {
            bracket,
            live: BTreeMap::new(),
            hold: BTreeSet::new(),
            ended: BTreeMap::new(),
            objections: BTreeMap::new(),
            games: BTreeMap::new(),
            lengths,
        };
        run.sync(now, rules);
        Ok(run)
    }

    pub fn bracket(&self) -> &Bracket {
        &self.bracket
    }

    /// The called sets.
    pub fn live(&self) -> &BTreeMap<SetId, LiveSet> {
        &self.live
    }

    /// The length of a set under `rules`.
    pub fn best_of(&self, id: SetId, rules: Rules) -> Result<u8, RunError> {
        if let Some(&length) = self.lengths.get(&id) {
            self.bracket.status(id)?;
            return Ok(length);
        }
        let finals = self.bracket.top(id)? <= rules.finals_from;
        Ok(if finals { rules.finals_best_of } else { rules.best_of })
    }

    /// Whether the set is held, or marked to be when it is called.
    pub fn held(&self, id: SetId) -> bool {
        self.live.get(&id).map_or(self.hold.contains(&id), LiveSet::held)
    }

    /// The called set a seed is in, and their slot.
    pub fn seat(&self, seed: Seed) -> Option<(SetId, usize)> {
        self.live
            .keys()
            .find_map(|&id| (0..2).find(|&slot| self.bracket.player(id, slot) == Some(seed)).map(|slot| (id, slot)))
    }

    /// When a set got its result.
    pub fn ended(&self, id: SetId) -> Option<Time> {
        self.ended.get(&id).copied()
    }

    /// A set's games in order, each with its winner and what the room knew of it: of a called
    /// set and of one that has its result. None when their order is not known (staff entered a
    /// score), and for a set not played yet.
    pub fn games(&self, id: SetId) -> Option<&[Game]> {
        match self.live.get(&id) {
            Some(live) => live.order_known().then(|| live.games()),
            None => self.games.get(&id).map(Vec::as_slice),
        }
    }

    /// The objection standing against a set's result.
    pub fn objection(&self, id: SetId) -> Option<Objection> {
        self.objections.get(&id).copied()
    }

    /// The sets after `id` that its result has reached, in the order they are played: every set
    /// its winner or loser was in or is called to. Taking the result back would take these with
    /// it.
    pub fn later(&self, id: SetId) -> Vec<SetId> {
        let mut reached = BTreeSet::from([id]);
        for set in self.bracket.sets().iter().skip(id as usize + 1) {
            let fed = set.slots.iter().any(|source| match source {
                Source::Winner(from) | Source::Loser(from) => reached.contains(from),
                Source::Seed(_) => false,
            });
            // A set that only waits for this one has nothing to lose.
            if fed && (self.bracket.results()[set.id as usize].is_some() || self.live.contains_key(&set.id)) {
                reached.insert(set.id);
            }
        }
        reached.into_iter().filter(|&later| later != id).collect()
    }

    /// Calls the bracket's ready sets that are not called, drops the calls of sets that are not
    /// ready any more, and keeps the times and objections of the sets that have a result.
    fn sync(&mut self, now: Time, rules: Rules) {
        let ready: BTreeSet<SetId> = self.bracket.ready().into_iter().collect();
        self.live.retain(|id, _| ready.contains(id));
        // A set that just got its result ended now; one that lost it has not ended.
        let results = self.bracket.results();
        self.ended.retain(|&id, _| results[id as usize].is_some());
        self.objections.retain(|&id, _| results[id as usize].is_some());
        // A set's games are its result's: a result entered or changed without them has none.
        self.games.retain(|&id, games| {
            results[id as usize].is_some_and(|result| {
                [0, 1].map(|slot| games.iter().filter(|game| game.winner == slot).count() as u8) == result.score
            })
        });
        for (id, result) in results.iter().enumerate() {
            if result.is_some() {
                self.ended.entry(id as SetId).or_insert(now);
            }
        }
        for id in ready {
            if !self.live.contains_key(&id) {
                let best_of = self.best_of(id, rules).unwrap_or(rules.best_of);
                let held = self.hold.remove(&id);
                if let Ok(set) = LiveSet::call(best_of, now, held) {
                    self.live.insert(id, set.with_confirm(rules.confirm_seconds).with_manual(rules.manual));
                }
            }
        }
    }

    fn called(&mut self, id: SetId) -> Result<&mut LiveSet, RunError> {
        self.bracket.status(id)?;
        self.live.get_mut(&id).ok_or(RunError::NotCalled)
    }

    fn finish(&mut self, id: SetId, result: SetResult, now: Time, rules: Rules) -> Result<(), RunError> {
        self.bracket.record(id, result)?;
        if let Some(live) = self.live.get(&id).filter(|live| live.order_known() && !live.games().is_empty()) {
            self.games.insert(id, live.games().to_vec());
        }
        self.sync(now, rules);
        Ok(())
    }

    /// What a set's event made happen; a set that is over goes to the bracket.
    fn after(&mut self, id: SetId, step: Step, now: Time, rules: Rules) -> Result<Step, RunError> {
        if let Step::Over(result) = step {
            self.finish(id, result, now, rules)?;
        }
        Ok(step)
    }

    // What the players and their room do ([`LiveSet`]'s events, by set).

    pub fn answer(&mut self, id: SetId, slot: usize, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.answer(slot, now)?)
    }

    pub fn ready(&mut self, id: SetId, slot: usize, now: Time) -> Result<Step, RunError> {
        Ok(self.called(id)?.ready(slot, now)?)
    }

    pub fn unready(&mut self, id: SetId, slot: usize, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.unready(slot, now)?)
    }

    pub fn seen(&mut self, id: SetId, slot: usize, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.seen(slot, now)?)
    }

    pub fn left(&mut self, id: SetId, slot: usize, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.left(slot, now)?)
    }

    /// Brings a called set in line with its room ([`LiveSet::observe`]).
    pub fn observe(&mut self, id: SetId, view: &RoomView, now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.observe(view, now)?;
        self.after(id, step, now, rules)
    }

    pub fn start_failed(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.start_failed(now)?)
    }

    pub fn game_void(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.game_void(now)?)
    }

    pub fn game_over(&mut self, id: SetId, winner: usize, now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.game_over(winner, now)?;
        self.after(id, step, now, rules)
    }

    /// A player says who won the game their room did not count ([`LiveSet::claim`]).
    pub fn claim(&mut self, id: SetId, slot: usize, winner: usize, now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.claim(slot, winner, now)?;
        self.after(id, step, now, rules)
    }

    /// A player gives their opponent a game ([`LiveSet::concede`]).
    pub fn concede(&mut self, id: SetId, slot: usize, now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.concede(slot, now)?;
        self.after(id, step, now, rules)
    }

    /// The player in `slot` of a set that has ended objects to its result, within
    /// [`Rules::object_seconds`] of its end. The result stands, and so does everything played
    /// after it: the objection is for staff, who correct the result ([`Run::amend`],
    /// [`Run::reset`]) or turn the objection down ([`Run::dismiss`]). [`Run::later`] says what a
    /// correction would take with it.
    pub fn object(&mut self, id: SetId, slot: usize, now: Time, rules: Rules) -> Result<(), RunError> {
        if slot > 1 {
            return Err(BracketError::BadSlot.into());
        }
        if self.bracket.status(id)? != Status::Done {
            return Err(BracketError::NotDone.into());
        }
        let ended = self.ended(id).unwrap_or(0);
        if now >= ended + rules.object_seconds as Time {
            return Err(RunError::TooLate);
        }
        self.objections.entry(id).or_insert(Objection { slot: slot as u8, at: now });
        Ok(())
    }

    // What staff do.

    /// Staff set a called set's games so far ([`LiveSet::set_score`]).
    pub fn set_score(&mut self, id: SetId, score: [u8; 2], now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.set_score(score, now)?;
        self.after(id, step, now, rules)
    }

    /// A player of a called set that nothing counts says how it ended ([`LiveSet::report_by`]).
    pub fn report_by(
        &mut self,
        id: SetId,
        slot: usize,
        score: [u8; 2],
        now: Time,
        rules: Rules,
    ) -> Result<SetResult, RunError> {
        let result = self.called(id)?.report_by(slot, score)?;
        self.finish(id, result, now, rules)?;
        Ok(result)
    }

    /// Staff enter a called set's games so far in order ([`LiveSet::set_games`]).
    pub fn set_games(&mut self, id: SetId, winners: &[u8], now: Time, rules: Rules) -> Result<Step, RunError> {
        let step = self.called(id)?.set_games(winners, now)?;
        self.after(id, step, now, rules)
    }

    /// Staff open a set that has its result again, at `score` (a game lost to a crash that its
    /// players agree to play again): the set is reset ([`Run::reset`], which needs `with_later`
    /// once sets were played with its players) and goes on from there, with what is known of the
    /// games that stay. Returns the sets that lost their result.
    pub fn reopen(
        &mut self,
        id: SetId,
        score: [u8; 2],
        with_later: bool,
        now: Time,
        rules: Rules,
    ) -> Result<Vec<SetId>, RunError> {
        let played = self.games.get(&id).cloned().unwrap_or_default();
        let before = self.clone();
        let cleared = self.reset(id, with_later, now, rules)?;
        let step = match self.called(id) {
            Ok(live) => live.set_score_after(played, score, now).map_err(RunError::from),
            Err(e) => Err(e),
        };
        match step.and_then(|step| self.after(id, step, now, rules)) {
            Ok(_) => Ok(cleared),
            Err(e) => {
                // Nothing is taken back for a score that cannot be entered.
                *self = before;
                Err(e)
            }
        }
    }

    /// Staff enter a set's result, whatever is there: a called set gets it ([`Run::report`]); a
    /// set that has one gets its games corrected when the winner is the same
    /// ([`Bracket::rescore`]), and is reset and given the new result when it is not, which needs
    /// `with_later` once sets were played with its players. Returns the sets that lost their
    /// result. An objection to the set is answered by it.
    pub fn amend(
        &mut self,
        id: SetId,
        winner: usize,
        score: [u8; 2],
        with_later: bool,
        now: Time,
        rules: Rules,
    ) -> Result<Vec<SetId>, RunError> {
        let Some(old) = self.bracket.results().get(id as usize).copied().flatten() else {
            self.report(id, winner, score, now, rules)?;
            return Ok(Vec::new());
        };
        if old.winner as usize == winner {
            self.bracket.rescore(id, score)?;
            self.objections.remove(&id);
            // The games it had are not this score's.
            self.sync(now, rules);
            return Ok(Vec::new());
        }
        // Checked before anything is taken back: a result that cannot be entered resets nothing.
        if winner > 1 {
            return Err(BracketError::BadSlot.into());
        }
        if score[winner] <= score[1 - winner] {
            return Err(BracketError::BadScore.into());
        }
        let cleared = self.reset(id, with_later, now, rules)?;
        self.report(id, winner, score, now, rules)?;
        Ok(cleared)
    }

    /// [`Run::amend`] game by game: `games` are the set's games in order, each by the slot that
    /// won it (start.gg's W / L per game), and the score is theirs. The set keeps them, so a
    /// result staff entered or corrected still says who won each game (and a set opened again
    /// from it knows who won the last one). What was known of the games that stay as they were
    /// (the room's stage and characters) is kept. Nothing is played after the game that wins the
    /// set, and a set has at most its length in games.
    pub fn amend_games(
        &mut self,
        id: SetId,
        winner: usize,
        games: &[u8],
        with_later: bool,
        now: Time,
        rules: Rules,
    ) -> Result<Vec<SetId>, RunError> {
        if games.iter().any(|&slot| slot > 1) {
            return Err(BracketError::BadSlot.into());
        }
        let best_of = self.best_of(id, rules)?;
        let wins = (best_of / 2 + 1) as usize;
        let early = (0..games.len().saturating_sub(1))
            .any(|at| [0, 1].iter().any(|&slot| games[..=at].iter().filter(|&&w| w == slot).count() >= wins));
        if early || games.len() > best_of as usize {
            return Err(BracketError::BadScore.into());
        }
        let known: Vec<Game> = self.games(id).map(<[Game]>::to_vec).unwrap_or_default();
        let score = [0, 1].map(|slot| games.iter().filter(|&&w| w == slot).count() as u8);
        let cleared = self.amend(id, winner, score, with_later, now, rules)?;
        let same = known.iter().zip(games).take_while(|(game, &winner)| game.winner == winner).count();
        let mut kept = known;
        kept.truncate(same);
        kept.extend(games[same..].iter().map(|&winner| Game::won(winner, GameBy::Staff)));
        if kept.is_empty() {
            self.games.remove(&id);
        } else {
            self.games.insert(id, kept);
        }
        Ok(cleared)
    }

    /// Staff enter a called set's result: the games each slot won.
    pub fn report(
        &mut self,
        id: SetId,
        winner: usize,
        score: [u8; 2],
        now: Time,
        rules: Rules,
    ) -> Result<(), RunError> {
        self.called(id)?;
        self.bracket.report(id, winner, score)?;
        self.sync(now, rules);
        Ok(())
    }

    /// Staff (or [`Run::tick`]) forfeit a called set for the player in `loser`'s slot. The games
    /// played stay in its score.
    pub fn forfeit(&mut self, id: SetId, loser: usize, now: Time, rules: Rules) -> Result<SetResult, RunError> {
        let result = self.called(id)?.forfeit(loser)?;
        self.finish(id, result, now, rules)?;
        Ok(result)
    }

    /// Staff turn down what the players said about a set: of one being played, the reports of a
    /// game (it is played again, [`LiveSet::dismiss`]); of one that has ended, the objection to
    /// its result (the result stands).
    pub fn dismiss(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        self.bracket.status(id)?;
        match self.live.get_mut(&id) {
            Some(set) => Ok(set.dismiss(now)?),
            None => self.objections.remove(&id).map(|_| ()).ok_or(RunError::NoObjection),
        }
    }

    /// Neither player of a called set came (staff, or [`Run::tick`]): both forfeit it. One of them
    /// has to go on for the bracket to: a coin's toss, the same for the same set and moment.
    pub fn forfeit_both(&mut self, id: SetId, now: Time, rules: Rules) -> Result<SetResult, RunError> {
        let toss = (now ^ (id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        let result = self.called(id)?.forfeit_both((toss >> 63) as usize)?;
        self.finish(id, result, now, rules)?;
        Ok(result)
    }

    /// Takes a player out of the tournament ([`Bracket::disqualify`]).
    pub fn disqualify(&mut self, seed: Seed, now: Time, rules: Rules) -> Result<Vec<SetId>, RunError> {
        let forfeited = self.bracket.disqualify(seed)?;
        self.sync(now, rules);
        Ok(forfeited)
    }

    pub fn reinstate(&mut self, seed: Seed) -> Result<(), RunError> {
        Ok(self.bracket.reinstate(seed)?)
    }

    /// Takes a set's result back ([`Bracket::reset`]): it is called again, and the sets that were
    /// being played with its players are not called any more.
    pub fn reset(&mut self, id: SetId, with_later: bool, now: Time, rules: Rules) -> Result<Vec<SetId>, RunError> {
        let cleared = self.bracket.reset(id, with_later)?;
        // The sets that were called with this set's winner or loser are not ready any more.
        self.sync(now, rules);
        Ok(cleared)
    }

    /// Holds a set: a called one stops its clocks; one whose players are not known yet is held
    /// from the moment it is called.
    pub fn hold(&mut self, id: SetId) -> Result<(), RunError> {
        match self.bracket.status(id)? {
            Status::Done | Status::Skipped => Err(BracketError::AlreadyDone.into()),
            Status::Ready => Ok(self.called(id)?.hold()?),
            Status::Waiting => {
                self.hold.insert(id);
                Ok(())
            }
        }
    }

    pub fn release(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        self.bracket.status(id)?;
        self.hold.remove(&id);
        match self.live.get_mut(&id) {
            Some(set) => Ok(set.release(now)?),
            None => Ok(()),
        }
    }

    pub fn call_again(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.call_again(now)?)
    }

    /// Staff stop a called set's absence clocks ([`LiveSet::stop_clock`]).
    pub fn stop_clock(&mut self, id: SetId) -> Result<(), RunError> {
        Ok(self.called(id)?.stop_clock()?)
    }

    /// Staff start them again ([`LiveSet::start_clock`]).
    pub fn start_clock(&mut self, id: SetId, now: Time) -> Result<(), RunError> {
        Ok(self.called(id)?.start_clock(now)?)
    }

    /// Who is waited for in a called set.
    pub fn watch(&self, id: SetId, now: Time, rules: Rules) -> Option<Watch> {
        self.live.get(&id).map(|set| set.watch(now, rules.absence))
    }

    /// Does what the clocks say at `now`: absent players forfeit, where the tournament has that (a
    /// no-show is that set's loss and nothing more: nobody is put out of the tournament here), and
    /// a reported game that waited out the confirm time counts. Returns the forfeits.
    pub fn tick(&mut self, now: Time, rules: Rules) -> Vec<Happened> {
        let mut happened = Vec::new();
        // A forfeit calls new sets, whose clocks start at `now`: they have no verdict yet. A game
        // that counts starts its set's clocks at `now` too.
        for _ in 0..=2 * self.bracket.sets().len() {
            let verdict =
                self.live.iter().find_map(|(&id, set)| set.watch(now, rules.absence).verdict.map(|v| (id, v)));
            let Some((id, verdict)) = verdict else { break };
            let seeds = [0, 1].map(|slot| self.bracket.player(id, slot).unwrap_or(0));
            let done = match verdict {
                Verdict::Forfeit(loser) => {
                    happened.push(Happened::Forfeit { set: id, loser: seeds[loser] });
                    self.forfeit(id, loser, now, rules).map(|_| ())
                }
                Verdict::BothForfeit => self.forfeit_both(id, now, rules).map(|result| {
                    let advances = seeds[result.winner as usize];
                    happened.push(Happened::BothForfeit { set: id, seeds, advances });
                }),
                Verdict::Accept => match self.live.get_mut(&id).map(|set| set.accept(now)) {
                    Some(Ok(step)) => self.after(id, step, now, rules).map(|_| ()),
                    _ => Err(RunError::NotCalled),
                },
            };
            if done.is_err() {
                break;
            }
        }
        happened
    }

    /// The next moment a [`Run::tick`] or a [`Run::watch`] changes by itself.
    pub fn next_change(&self, now: Time, rules: Rules) -> Option<Time> {
        self.live.values().filter_map(|set| set.next_change(now, rules.absence)).min()
    }
}
