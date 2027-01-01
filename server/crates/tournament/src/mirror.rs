//! A bracket that a platform owns (start.gg's phase group), turned into this crate's
//! (`docs/design/tournaments.md` §7.1).
//!
//! A linked event's bracket is the platform's: which sets exist, who meets whom and where the
//! losers go is read from it, not generated here. The platform lists every set of the full
//! bracket, the ones nobody plays too (a seed against nobody, nobody against nobody), and says of
//! each slot where its player comes from: a seed, the winner or the loser of another set, or
//! nobody. [`mirror`] takes the byes out, as [`crate::generate`] does for its own brackets: a set
//! with one player is not a set, and its player is whoever plays next.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::bracket::{How, SetResult};
use crate::generate::{Format, Seed, Set, SetId, Side, Source};

/// Where a platform's slot gets its player.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Feed {
    /// A seed of the bracket, 1 the best.
    Seed(Seed),
    /// The winner (`place` 1) or the loser (2) of the platform's set `set`.
    Set {
        set: String,
        place: u8,
    },
    Nobody,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSlot {
    pub feed: Feed,
    /// The games this slot's player has won in the set, when the platform has a result (start.gg:
    /// -1 for a disqualified player).
    #[serde(default)]
    pub score: Option<i32>,
    /// The platform's entrant in the slot, once it is known.
    #[serde(default)]
    pub entrant: Option<u64>,
}

/// A set as the platform has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSet {
    /// The platform's id of the set.
    pub id: String,
    /// The platform's round: above 0 on the winners' side, below on the losers' (start.gg).
    pub round: i32,
    pub slots: [PlatformSlot; 2],
    /// The entrant that won it, once it has a result.
    #[serde(default)]
    pub winner: Option<u64>,
    /// It was not played out: a disqualification, or a no-show.
    #[serde(default)]
    pub forfeit: bool,
    /// The place its winner and its loser finish at, were this set their last (start.gg's
    /// `wPlacement` and `lPlacement`).
    #[serde(default)]
    pub winner_place: Option<u32>,
    #[serde(default)]
    pub loser_place: Option<u32>,
}

/// The platform's bracket as this crate's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mirror {
    pub format: Format,
    pub entrants: u32,
    /// The sets that are played, a set's players always from sets before it.
    pub sets: Vec<Set>,
    /// The platform's id of each.
    pub platform: Vec<String>,
    /// Whether a set's slots are the platform's the other way round (the grand final, whose
    /// first slot is the winners' side here).
    pub flipped: Vec<bool>,
    /// The results the platform has, by this crate's slots.
    pub results: Vec<Option<SetResult>>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MirrorError {
    #[error("the bracket has no sets")]
    Empty,
    #[error("set {0} waits for set {1}, which the bracket does not have")]
    Unknown(String, String),
    #[error("the bracket's sets wait for each other in a circle")]
    Circle,
    #[error("a seed is in no set, or in two")]
    Seeds,
    #[error("the bracket is not a single or double elimination")]
    Shape,
}

/// What comes out of a platform's set, once its byes are followed through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Comes {
    Nobody,
    Seed(Seed),
    /// The winner (true) or loser of the played set at this index of the platform's list.
    Of(usize, bool),
}

/// Turns a platform's full bracket into the sets that are played. `sets` in any order.
pub fn mirror(sets: &[PlatformSet]) -> Result<Mirror, MirrorError> {
    if sets.is_empty() {
        return Err(MirrorError::Empty);
    }
    let at: HashMap<&str, usize> = sets.iter().enumerate().map(|(i, set)| (set.id.as_str(), i)).collect();
    for set in sets {
        for slot in &set.slots {
            if let Feed::Set { set: from, .. } = &slot.feed {
                if !at.contains_key(from.as_str()) {
                    return Err(MirrorError::Unknown(set.id.clone(), from.clone()));
                }
            }
        }
    }
    // What each slot of each set gets, byes followed through. Memoized; a set being worked out
    // that is asked for again is a circle.
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        No,
        Working,
        Done([Comes; 2]),
    }
    fn slots_of(
        i: usize,
        sets: &[PlatformSet],
        at: &HashMap<&str, usize>,
        seen: &mut [Seen],
    ) -> Result<[Comes; 2], MirrorError> {
        match seen[i] {
            Seen::Done(found) => return Ok(found),
            Seen::Working => return Err(MirrorError::Circle),
            Seen::No => {}
        }
        seen[i] = Seen::Working;
        let mut found = [Comes::Nobody; 2];
        for (slot, comes) in found.iter_mut().enumerate() {
            *comes = match &sets[i].slots[slot].feed {
                Feed::Nobody => Comes::Nobody,
                Feed::Seed(seed) => Comes::Seed(*seed),
                Feed::Set { set, place } => {
                    let from = at[set.as_str()];
                    let theirs = slots_of(from, sets, at, seen)?;
                    match (theirs, *place == 1) {
                        // A set with both players is played: its winner or its loser.
                        ([a, b], won) if a != Comes::Nobody && b != Comes::Nobody => Comes::Of(from, won),
                        // A bye: the one player goes on as its winner, and it has no loser.
                        ([a, Comes::Nobody], true) => a,
                        ([Comes::Nobody, b], true) => b,
                        _ => Comes::Nobody,
                    }
                }
            };
        }
        seen[i] = Seen::Done(found);
        Ok(found)
    }
    let mut seen = vec![Seen::No; sets.len()];
    let mut feeds = Vec::with_capacity(sets.len());
    for i in 0..sets.len() {
        feeds.push(slots_of(i, sets, &at, &mut seen)?);
    }
    let played: Vec<usize> = (0..sets.len()).filter(|&i| feeds[i].iter().all(|c| *c != Comes::Nobody)).collect();
    if played.is_empty() {
        return Err(MirrorError::Empty);
    }
    // In an order where every set comes after the sets its players come from: by how deep it is,
    // then winners' side first, then the platform's round, then its place in the list.
    let mut depth: HashMap<usize, u32> = HashMap::new();
    fn depth_of(i: usize, feeds: &[[Comes; 2]], depth: &mut HashMap<usize, u32>) -> u32 {
        if let Some(&d) = depth.get(&i) {
            return d;
        }
        let d = feeds[i]
            .iter()
            .map(|c| match c {
                Comes::Of(from, _) => depth_of(*from, feeds, depth) + 1,
                _ => 0,
            })
            .max()
            .unwrap_or(0);
        depth.insert(i, d);
        d
    }
    let mut order = played.clone();
    for &i in &played {
        depth_of(i, &feeds, &mut depth);
    }
    order.sort_by_key(|&i| (depth[&i], sets[i].round < 0, sets[i].round.unsigned_abs(), i));
    let id_of: HashMap<usize, SetId> = order.iter().enumerate().map(|(id, &i)| (i, id as SetId)).collect();

    // A losers' side, played or all byes (two entrants), makes it a double elimination.
    let double = sets.iter().any(|set| set.round < 0);
    // Whether a slot is fed straight from the losers' side of the platform's bracket.
    let from_losers = |i: usize, slot: usize| match &sets[i].slots[slot].feed {
        Feed::Set { set, .. } => sets[at[set.as_str()]].round < 0,
        _ => false,
    };
    // The losers' rounds that have sets, numbered 1, 2, ... from the first.
    let mut losers_rounds: Vec<i32> = played.iter().map(|&i| sets[i].round).filter(|r| *r < 0).collect();
    losers_rounds.sort_by_key(|r| r.unsigned_abs());
    losers_rounds.dedup();
    let side_of = |i: usize| -> Side {
        let from: Vec<(usize, bool)> = feeds[i]
            .iter()
            .filter_map(|c| match c {
                Comes::Of(from, won) => Some((*from, *won)),
                _ => None,
            })
            .collect();
        // The reset is fed by one set twice: the first grand final's winner and its loser.
        let same_set = match (&sets[i].slots[0].feed, &sets[i].slots[1].feed) {
            (Feed::Set { set: a, .. }, Feed::Set { set: b, .. }) => a == b,
            _ => false,
        };
        if sets[i].round < 0 {
            Side::Losers
        } else if same_set {
            Side::GrandFinalReset
        } else if double && (from_losers(i, 0) || from_losers(i, 1)) {
            Side::GrandFinal
        } else if !double && from.len() == 2 && from.iter().all(|(_, won)| !won) {
            Side::ThirdPlace
        } else {
            Side::Winners
        }
    };
    // Whose winner and whose loser play on: a place is a set's only when its player is done.
    let mut winner_goes_on = vec![false; sets.len()];
    let mut loser_goes_on = vec![false; sets.len()];
    for &i in &played {
        for comes in feeds[i] {
            if let Comes::Of(from, won) = comes {
                if won {
                    winner_goes_on[from] = true;
                } else {
                    loser_goes_on[from] = true;
                }
            }
        }
    }
    let mut out = Vec::with_capacity(order.len());
    let mut flipped = Vec::with_capacity(order.len());
    let mut entrants = 0;
    let mut seeds_met: BTreeMap<Seed, u32> = BTreeMap::new();
    for (id, &i) in order.iter().enumerate() {
        let side = side_of(i);
        let source = |comes: Comes| match comes {
            Comes::Seed(seed) => Source::Seed(seed),
            Comes::Of(from, true) => Source::Winner(id_of[&from]),
            Comes::Of(from, false) => Source::Loser(id_of[&from]),
            Comes::Nobody => unreachable!("a played set has both players"),
        };
        let mut slots = feeds[i].map(source);
        // The grand final's first slot is the winners' side: the player who comes from there.
        // The reset's first slot is the first grand final's winner.
        let flip = match side {
            Side::GrandFinal => from_losers(i, 0) && !from_losers(i, 1),
            Side::GrandFinalReset => matches!(feeds[i], [Comes::Of(_, false), Comes::Of(_, true)]),
            _ => false,
        };
        if flip {
            slots.swap(0, 1);
        }
        for source in slots {
            if let Source::Seed(seed) = source {
                entrants = entrants.max(seed);
                *seeds_met.entry(seed).or_default() += 1;
            }
        }
        let round = match side {
            Side::Losers => losers_rounds.iter().position(|r| *r == sets[i].round).map_or(1, |at| at as u32 + 1),
            _ => sets[i].round.max(1) as u32,
        };
        out.push(Set {
            id: id as SetId,
            side,
            round,
            slots,
            winner_place: sets[i].winner_place.filter(|_| !winner_goes_on[i]),
            loser_place: sets[i].loser_place.filter(|_| !loser_goes_on[i]),
        });
        flipped.push(flip);
    }
    // Every seed from 1 to the last has one first set.
    if seeds_met.len() as u32 != entrants || seeds_met.values().any(|&n| n != 1) || seeds_met.keys().next() != Some(&1)
    {
        return Err(MirrorError::Seeds);
    }
    let resets = out.iter().filter(|set| set.side == Side::GrandFinalReset).count();
    let finals = out.iter().filter(|set| set.side == Side::GrandFinal).count();
    let thirds = out.iter().filter(|set| set.side == Side::ThirdPlace).count();
    let format = match (double, finals, resets, thirds) {
        (true, 1, 0 | 1, 0) => Format::DoubleElimination { grand_final_reset: resets == 1 },
        (false, 0, 0, 0 | 1) => Format::SingleElimination { third_place: thirds == 1 },
        _ => return Err(MirrorError::Shape),
    };
    if resets == 1 {
        // The engine's reset: the winners' side winning the first set decides the bracket there.
        let reset = out.iter().find(|set| set.side == Side::GrandFinalReset).map(|set| set.slots);
        let grand = out.iter().find(|set| set.side == Side::GrandFinal).map(|set| set.id);
        match (reset, grand) {
            (Some([Source::Winner(a), Source::Loser(b)]), Some(grand)) if a == grand && b == grand => {}
            _ => return Err(MirrorError::Shape),
        }
    }
    // The platform's results, by these slots.
    let results = order
        .iter()
        .zip(&flipped)
        .map(|(&i, &flip)| {
            let set = &sets[i];
            let winner = set.winner?;
            let platform_slot = set.slots.iter().position(|slot| slot.entrant == Some(winner))?;
            let games = |slot: usize| set.slots[slot].score.unwrap_or(0).clamp(0, 9) as u8;
            let (won, lost) = (games(platform_slot), games(1 - platform_slot));
            let slot = if flip { 1 - platform_slot } else { platform_slot };
            let forfeit = set.forfeit || set.slots.iter().any(|slot| slot.score.is_some_and(|score| score < 0));
            let mut score = [0, 0];
            let how = if forfeit {
                How::Forfeit
            } else {
                // A result entered as won and lost, without its games, is one game to none.
                let (won, lost) = if won > lost { (won, lost) } else { (1, 0) };
                (score[slot], score[1 - slot]) = (won, lost);
                How::Played
            };
            Some(SetResult { winner: slot as u8, score, how })
        })
        .collect();
    let platform = order.iter().map(|&i| sets[i].id.clone()).collect();
    Ok(Mirror { format, entrants, sets: out, platform, flipped, results })
}
