//! A bracket being played: results, disqualifications, resets and placings.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::generate::{self, Format, Seed, Set, SetId, Side, Source, MAX_ENTRANTS, MIN_ENTRANTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    Played,
    /// Nobody played it out: a no-show, or a disqualified player.
    Forfeit,
    /// Neither player came: both forfeited, and the winner is only who goes on in the bracket (a
    /// coin's toss).
    BothForfeit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetResult {
    /// The winning slot, 0 or 1.
    pub winner: u8,
    /// Games won by each slot. A forfeit keeps the games played before it, so its loser can be
    /// ahead in them.
    pub score: [u8; 2],
    pub how: How,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// A player is not known yet.
    Waiting,
    /// Both players are known and it has no result.
    Ready,
    Done,
    /// The second grand final set, when the winners' side won the first.
    Skipped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub seed: Seed,
    pub place: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BracketError {
    #[error("a bracket has 2 to 1024 entrants")]
    Entrants,
    #[error("no such set")]
    NoSuchSet,
    #[error("no such seed")]
    NoSuchSeed,
    #[error("the set's players are not both known")]
    NotReady,
    #[error("the set has a result")]
    AlreadyDone,
    #[error("the set has no result")]
    NotDone,
    #[error("the slot is 0 or 1")]
    BadSlot,
    #[error("the winner has more games than the loser")]
    BadScore,
    /// The sets played with this set's winner or loser: resetting it takes their results too.
    #[error("later sets were played with this set's players")]
    LaterSetsPlayed(Vec<SetId>),
    #[error("the stored results do not fit the bracket")]
    Stored,
    #[error("the given sets are not a bracket")]
    Structure,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bracket {
    format: Format,
    entrants: u32,
    sets: Vec<Set>,
    results: Vec<Option<SetResult>>,
    /// The disqualified seeds: they forfeit every set they are in from then on.
    out: BTreeSet<Seed>,
    /// Its sets were given ([`Bracket::with_sets`]), not generated.
    given: bool,
}

impl Bracket {
    pub fn new(format: Format, entrants: u32) -> Result<Bracket, BracketError> {
        if !(MIN_ENTRANTS..=MAX_ENTRANTS).contains(&entrants) {
            return Err(BracketError::Entrants);
        }
        let sets = generate::sets(format, entrants);
        let results = vec![None; sets.len()];
        Ok(Bracket { format, entrants, sets, results, out: BTreeSet::new(), given: false })
    }

    /// A bracket whose structure is given, not generated: one a platform owns ([`crate::mirror`]).
    /// The sets are checked to be a bracket this engine can run: each set's id is its place in
    /// the list, its players come from sets before it or are seeds, every seed from 1 to
    /// `entrants` has one first set, nobody's win or loss leads to two sets, and a grand final's
    /// reset is played by that grand final's two players.
    pub fn with_sets(format: Format, entrants: u32, sets: Vec<Set>) -> Result<Bracket, BracketError> {
        if !(MIN_ENTRANTS..=MAX_ENTRANTS).contains(&entrants) {
            return Err(BracketError::Entrants);
        }
        let mut seeds = BTreeSet::new();
        let mut used = std::collections::HashSet::new();
        for (index, set) in sets.iter().enumerate() {
            if set.id as usize != index {
                return Err(BracketError::Structure);
            }
            for source in set.slots {
                let fits = match source {
                    Source::Seed(seed) => (1..=entrants).contains(&seed) && seeds.insert(seed),
                    Source::Winner(from) | Source::Loser(from) => from < set.id && used.insert(source),
                };
                if !fits {
                    return Err(BracketError::Structure);
                }
            }
            if set.side == Side::GrandFinalReset {
                let grand = |id: SetId| sets[id as usize].side == Side::GrandFinal;
                match set.slots {
                    [Source::Winner(a), Source::Loser(b)] if a == b && grand(a) => {}
                    _ => return Err(BracketError::Structure),
                }
            }
        }
        if sets.is_empty() || seeds.len() as u32 != entrants {
            return Err(BracketError::Structure);
        }
        let results = vec![None; sets.len()];
        Ok(Bracket { format, entrants, sets, results, out: BTreeSet::new(), given: true })
    }

    /// Whether its sets were given ([`Bracket::with_sets`]).
    pub fn given(&self) -> bool {
        self.given
    }

    /// A stored bracket whose sets were given: [`Bracket::sets`], [`Bracket::results`] and
    /// [`Bracket::disqualified`] as they were saved.
    pub fn restore_given(
        format: Format,
        entrants: u32,
        sets: Vec<Set>,
        results: &[Option<SetResult>],
        disqualified: impl IntoIterator<Item = Seed>,
    ) -> Result<Bracket, BracketError> {
        Bracket::with_sets(format, entrants, sets).map_err(|_| BracketError::Stored)?.refill(results, disqualified)
    }

    /// A stored bracket: [`Bracket::results`] and [`Bracket::disqualified`] as they were saved.
    pub fn restore(
        format: Format,
        entrants: u32,
        results: &[Option<SetResult>],
        disqualified: impl IntoIterator<Item = Seed>,
    ) -> Result<Bracket, BracketError> {
        Bracket::new(format, entrants)?.refill(results, disqualified)
    }

    fn refill(
        self,
        results: &[Option<SetResult>],
        disqualified: impl IntoIterator<Item = Seed>,
    ) -> Result<Bracket, BracketError> {
        let mut bracket = self;
        let entrants = bracket.entrants;
        if results.len() != bracket.sets.len() {
            return Err(BracketError::Stored);
        }
        // A set's players come from sets with lower ids, so in this order every stored result's
        // set is ready when its turn comes.
        for (id, result) in results.iter().enumerate() {
            let Some(result) = result else { continue };
            if bracket.status(id as SetId) != Ok(Status::Ready) || check(result).is_err() {
                return Err(BracketError::Stored);
            }
            bracket.results[id] = Some(*result);
        }
        for seed in disqualified {
            if !(1..=entrants).contains(&seed) {
                return Err(BracketError::Stored);
            }
            bracket.out.insert(seed);
        }
        bracket.settle();
        Ok(bracket)
    }

    pub fn format(&self) -> Format {
        self.format
    }

    pub fn entrants(&self) -> u32 {
        self.entrants
    }

    /// Every set that is played, by id.
    pub fn sets(&self) -> &[Set] {
        &self.sets
    }

    /// Each set's result, by id.
    pub fn results(&self) -> &[Option<SetResult>] {
        &self.results
    }

    pub fn disqualified(&self) -> &BTreeSet<Seed> {
        &self.out
    }

    fn set(&self, id: SetId) -> Result<&Set, BracketError> {
        self.sets.get(id as usize).ok_or(BracketError::NoSuchSet)
    }

    fn from(&self, source: Source) -> Option<Seed> {
        match source {
            Source::Seed(seed) => Some(seed),
            Source::Winner(id) => self.results[id as usize].and_then(|r| self.player(id, r.winner as usize)),
            Source::Loser(id) => self.results[id as usize].and_then(|r| self.player(id, 1 - r.winner as usize)),
        }
    }

    /// The seed in a set's slot (0 or 1), once the set it comes from has a result.
    pub fn player(&self, id: SetId, slot: usize) -> Option<Seed> {
        self.from(*self.sets.get(id as usize)?.slots.get(slot)?)
    }

    pub fn status(&self, id: SetId) -> Result<Status, BracketError> {
        let set = self.set(id)?;
        if self.results[id as usize].is_some() {
            return Ok(Status::Done);
        }
        if set.side == Side::GrandFinalReset {
            if let Source::Winner(grand) = set.slots[0] {
                if self.results[grand as usize].is_some_and(|r| r.winner == 0) {
                    return Ok(Status::Skipped);
                }
            }
        }
        let known = set.slots.iter().all(|&source| self.from(source).is_some());
        Ok(if known { Status::Ready } else { Status::Waiting })
    }

    /// The set a seed plays next, and their slot: the one without a result that they are in, be
    /// its other player known yet or not. None once they are out, or have won.
    pub fn next_set(&self, seed: Seed) -> Option<(SetId, usize)> {
        let open = |set: &&Set| matches!(self.status(set.id), Ok(Status::Ready | Status::Waiting));
        self.sets
            .iter()
            .filter(open)
            .find_map(|set| (0..2).find(|&slot| self.player(set.id, slot) == Some(seed)).map(|slot| (set.id, slot)))
    }

    /// The sets that can be played now.
    pub fn ready(&self) -> Vec<SetId> {
        (0..self.sets.len() as SetId).filter(|&id| self.status(id) == Ok(Status::Ready)).collect()
    }

    /// A played set's result: `score` is the games each slot won. Returns the sets that were
    /// forfeited because of it (the winner or the loser went on to meet a disqualified player).
    pub fn report(&mut self, id: SetId, winner: usize, score: [u8; 2]) -> Result<Vec<SetId>, BracketError> {
        if winner > 1 {
            return Err(BracketError::BadSlot);
        }
        self.finish(id, SetResult { winner: winner as u8, score, how: How::Played })
    }

    /// One set lost without playing (a no-show): `loser` is the slot. The player stays in the
    /// tournament: in a double elimination's winners' bracket they go on in the losers' bracket.
    /// [`Bracket::disqualify`] takes a player out of the tournament.
    pub fn forfeit(&mut self, id: SetId, loser: usize) -> Result<Vec<SetId>, BracketError> {
        if loser > 1 {
            return Err(BracketError::BadSlot);
        }
        self.finish(id, SetResult { winner: 1 - loser as u8, score: [0, 0], how: How::Forfeit })
    }

    /// A set's result as it is (a set played in a room: [`crate::LiveSet::result`]). Returns the
    /// sets that were forfeited because of it, as [`Bracket::report`].
    pub fn record(&mut self, id: SetId, result: SetResult) -> Result<Vec<SetId>, BracketError> {
        self.finish(id, result)
    }

    /// Staff correct the games of a set that has its result, without changing who won it (that
    /// is [`Bracket::reset`] and a new result): nothing after it changes. A forfeit given a score
    /// becomes a played set.
    pub fn rescore(&mut self, id: SetId, score: [u8; 2]) -> Result<(), BracketError> {
        self.set(id)?;
        let Some(old) = self.results[id as usize] else { return Err(BracketError::NotDone) };
        let result = SetResult { winner: old.winner, score, how: How::Played };
        check(&result)?;
        self.results[id as usize] = Some(result);
        Ok(())
    }

    fn finish(&mut self, id: SetId, result: SetResult) -> Result<Vec<SetId>, BracketError> {
        check(&result)?;
        match self.status(id)? {
            Status::Ready => {}
            Status::Done => return Err(BracketError::AlreadyDone),
            Status::Waiting | Status::Skipped => return Err(BracketError::NotReady),
        }
        self.results[id as usize] = Some(result);
        Ok(self.settle())
    }

    /// Takes a player out: the set they are in, and every set they would reach, is forfeited as
    /// soon as its other player is known. Sets with a result keep it. Returns the sets forfeited now.
    pub fn disqualify(&mut self, seed: Seed) -> Result<Vec<SetId>, BracketError> {
        if !(1..=self.entrants).contains(&seed) {
            return Err(BracketError::NoSuchSeed);
        }
        self.out.insert(seed);
        Ok(self.settle())
    }

    /// Undoes [`Bracket::disqualify`] for the sets to come. The sets already forfeited keep their
    /// result: reset them to have them played.
    pub fn reinstate(&mut self, seed: Seed) -> Result<(), BracketError> {
        if !(1..=self.entrants).contains(&seed) {
            return Err(BracketError::NoSuchSeed);
        }
        self.out.remove(&seed);
        Ok(())
    }

    /// Forfeits every ready set with a disqualified player. Between two of them slot 0 goes on:
    /// someone has to, and they forfeit the next set too.
    fn settle(&mut self) -> Vec<SetId> {
        let mut forfeited = Vec::new();
        if self.out.is_empty() {
            return forfeited;
        }
        // One pass is enough: a result only makes sets with higher ids ready.
        for id in 0..self.sets.len() as SetId {
            if self.status(id) != Ok(Status::Ready) {
                continue;
            }
            let gone = [0, 1].map(|slot| self.player(id, slot).is_some_and(|seed| self.out.contains(&seed)));
            let winner = match gone {
                [false, false] => continue,
                [true, false] => 1,
                [false, true] | [true, true] => 0,
            };
            self.results[id as usize] = Some(SetResult { winner, score: [0, 0], how: How::Forfeit });
            forfeited.push(id);
        }
        forfeited
    }

    /// Takes a set's result back. The sets already played with its winner or loser lose theirs too,
    /// which needs `with_later`: without it they are the error. Returns every set that lost its
    /// result. A set with a disqualified player is forfeited again at once: reinstate them first.
    pub fn reset(&mut self, id: SetId, with_later: bool) -> Result<Vec<SetId>, BracketError> {
        self.set(id)?;
        if self.results[id as usize].is_none() {
            return Err(BracketError::NotDone);
        }
        let mut cleared = BTreeSet::from([id]);
        // Ids rise along every path, so one pass finds every set downstream.
        for later in &self.sets[id as usize + 1..] {
            let fed = later.slots.iter().any(|source| match source {
                Source::Winner(from) | Source::Loser(from) => cleared.contains(from),
                Source::Seed(_) => false,
            });
            if fed && self.results[later.id as usize].is_some() {
                cleared.insert(later.id);
            }
        }
        if cleared.len() > 1 && !with_later {
            return Err(BracketError::LaterSetsPlayed(cleared.into_iter().filter(|&later| later != id).collect()));
        }
        for &set in &cleared {
            self.results[set as usize] = None;
        }
        self.settle();
        Ok(cleared.into_iter().collect())
    }

    /// The smallest "top N" a set belongs to, as tournaments count it: top 8 of a double
    /// elimination is the winners' semifinals on and the losers' rounds from the one whose losers
    /// are 7th; of a single elimination, the quarterfinals on. Counted in the full bracket, byes
    /// or not.
    pub fn top(&self, id: SetId) -> Result<u32, BracketError> {
        let set = self.set(id)?;
        let size = self.entrants.next_power_of_two().max(2);
        // Players of the round, were the bracket full.
        let in_round = size >> (set.round - 1).min(31);
        Ok(match (self.format, set.side) {
            (Format::SingleElimination { .. }, Side::ThirdPlace) => 4,
            (Format::SingleElimination { .. }, _) => in_round,
            // As many are alive in the losers' bracket as in the winners' (none before round 2).
            (Format::DoubleElimination { .. }, Side::Winners) => (2 * in_round).min(size),
            (Format::DoubleElimination { .. }, Side::Losers) => {
                // Two losers' rounds per winners' round: 1 and 2 have size / 4 sets, 3 and 4 size / 8.
                let sets = (size >> (2 + (set.round - 1) / 2).min(31)).max(1);
                set.loser_place.unwrap_or(3) + sets - 1
            }
            (Format::DoubleElimination { .. }, _) => 2,
        })
    }

    /// The winners' side winning the first grand final set ends a bracket with a reset.
    fn decides(&self, set: &Set, result: &SetResult) -> bool {
        set.side == Side::GrandFinal
            && matches!(self.format, Format::DoubleElimination { grand_final_reset: true })
            && result.winner == 0
    }

    /// The place of everyone who has played their last set, best first.
    pub fn placements(&self) -> Vec<Placement> {
        let mut places = Vec::new();
        for set in &self.sets {
            let Some(result) = self.results[set.id as usize] else { continue };
            let (mut winner_place, mut loser_place) = (set.winner_place, set.loser_place);
            if self.decides(set, &result) {
                (winner_place, loser_place) = (Some(1), Some(2));
            }
            let winner = result.winner as usize;
            for (slot, place) in [(winner, winner_place), (1 - winner, loser_place)] {
                if let (Some(seed), Some(place)) = (self.player(set.id, slot), place) {
                    places.push(Placement { seed, place });
                }
            }
        }
        places.sort_by_key(|p| (p.place, p.seed));
        places
    }

    pub fn champion(&self) -> Option<Seed> {
        self.placements().first().filter(|p| p.place == 1).map(|p| p.seed)
    }

    /// Every set has a result or is skipped.
    pub fn is_complete(&self) -> bool {
        (0..self.sets.len() as SetId).all(|id| matches!(self.status(id), Ok(Status::Done | Status::Skipped)))
    }
}

fn check(result: &SetResult) -> Result<(), BracketError> {
    if result.winner > 1 {
        return Err(BracketError::BadSlot);
    }
    let winner = result.winner as usize;
    let fits = match result.how {
        How::Played => result.score[winner] > result.score[1 - winner],
        How::Forfeit | How::BothForfeit => true,
    };
    if fits {
        Ok(())
    } else {
        Err(BracketError::BadScore)
    }
}
