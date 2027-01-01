//! The structure of a bracket: which sets exist and where each set's two players come from.
//!
//! The structure depends only on the format and the entrant count, and a stored tournament names
//! its sets by their [`SetId`], so **the same format and count must always give the same sets**.
//! A change to what this file generates needs a new [`BRACKET_VERSION`] and the old generation kept
//! for the brackets stored with it (`tests/brackets.rs` pins the structure).

use serde::{Deserialize, Serialize};

/// The generation whose set ids a stored bracket uses.
pub const BRACKET_VERSION: u32 = 1;
pub const MIN_ENTRANTS: u32 = 2;
pub const MAX_ENTRANTS: u32 = 1024;

/// An entrant's seed, 1 (the best) to the entrant count.
pub type Seed = u32;
/// A set's index in [`crate::Bracket::sets`]. A set's players always come from sets with lower ids.
pub type SetId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", rename_all_fields = "camelCase")]
pub enum Format {
    /// One loss and out. `third_place`: the semifinals' losers play for third (4 entrants or more).
    SingleElimination { third_place: bool },
    /// Two losses and out. `grand_final_reset`: when the losers' side wins the grand final, a second
    /// set decides it (the winners' side has then lost once too). Without it the grand final is one set.
    DoubleElimination { grand_final_reset: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Side {
    Winners,
    Losers,
    GrandFinal,
    /// The second grand final set, played only when the losers' side won the first.
    GrandFinalReset,
    ThirdPlace,
}

/// Where a set's player comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Seed(Seed),
    Winner(SetId),
    Loser(SetId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Set {
    pub id: SetId,
    pub side: Side,
    /// 1, 2, ... within its side, counted in the full bracket: with byes a first round holds fewer
    /// sets, or none.
    pub round: u32,
    /// The grand final's slot 0 is the winners' side.
    pub slots: [Source; 2],
    /// The place the winner finishes at, when this set is their last.
    pub winner_place: Option<u32>,
    /// The place the loser finishes at, when this set is their last (ties share the best place of
    /// the tie: 5, 5, 7, 7, 9, ...).
    pub loser_place: Option<u32>,
}

/// The seeds of a bracket of `size` (a power of two) in the order of its first round: `[1, 4, 2, 3]`
/// is 1 against 4 and 2 against 3, so the best seeds meet as late as they can.
pub fn seed_order(size: u32) -> Vec<Seed> {
    assert!(size.is_power_of_two(), "a bracket's size is a power of two");
    let mut order = vec![1];
    while (order.len() as u32) < size {
        let sum = 2 * order.len() as u32 + 1;
        order = order.iter().flat_map(|&s| [s, sum - s]).collect();
    }
    order
}

/// A set of the full bracket, before byes are taken out.
#[derive(Clone, Copy)]
enum RawSource {
    Seed(Seed),
    /// A seed past the entrant count: nobody.
    Nobody,
    Winner(usize),
    Loser(usize),
}

struct RawSet {
    side: Side,
    round: u32,
    slots: [RawSource; 2],
    winner_place: Option<u32>,
    loser_place: Option<u32>,
}

/// The first-round positions (0 to size - 1) whose players can reach a point of the bracket.
#[derive(Clone)]
struct Reach(Vec<u64>);

impl Reach {
    fn of(position: usize, size: usize) -> Reach {
        let mut bits = vec![0u64; size.div_ceil(64)];
        bits[position / 64] |= 1 << (position % 64);
        Reach(bits)
    }

    fn with(&self, other: &Reach) -> Reach {
        Reach(self.0.iter().zip(&other.0).map(|(a, b)| a | b).collect())
    }

    /// How many positions both hold. Not zero: two players who already met in the winners' bracket
    /// could meet here again.
    fn shared(&self, other: &Reach) -> u32 {
        self.0.iter().zip(&other.0).map(|(a, b)| (a & b).count_ones()).sum()
    }
}

/// How one winners' round's losers enter the losers' bracket: `survivors[i]` plays
/// `drops[i ^ mask]`. Flipping bits of the index keeps the bracket's halves, quarters, ... together
/// while moving them around (the top bit: the two halves change places).
///
/// The mask chosen has the fewest sets where two players could meet for a second time, in this
/// round first and then in the next (where this round's winners play each other). Among equals it
/// is `nth` (1 for the first round of losers that comes in, 2 for the next, ...) with its bits in
/// reverse order: 100..., 010..., 110..., so the rounds' masks differ in their top bits. Those
/// masks stay different for the most rounds as the bracket narrows, which puts the first possible
/// second meeting as late as such masks can (`tests/brackets.rs`,
/// `rematches_come_as_late_as_they_can`: 16 entrants losers' round 4, 64 round 7, 256 round 9).
/// Past that point, the largest mask among equals.
fn drop_mask(survivors: &[Reach], drops: &[Reach], nth: usize) -> usize {
    let count = survivors.len();
    let bits = count.trailing_zeros();
    let preferred = (nth < count).then(|| nth.reverse_bits() >> (usize::BITS - bits));
    let mut best = ((u32::MAX, u32::MAX, u32::MAX), 0);
    for mask in 0..count {
        let mut here = 0;
        let mut weight = 0;
        let merged: Vec<Reach> = (0..count)
            .map(|i| {
                let shared = survivors[i].shared(&drops[i ^ mask]);
                here += u32::from(shared > 0);
                weight += shared;
                survivors[i].with(&drops[i ^ mask])
            })
            .collect();
        let mut next = 0;
        for pair in merged.chunks_exact(2) {
            let shared = pair[0].shared(&pair[1]);
            next += u32::from(shared > 0);
            weight += shared;
        }
        let key = (here, next, weight);
        if key < best.0 || (key == best.0 && Some(best.1) != preferred) {
            best = (key, mask);
        }
    }
    best.1
}

fn raw_sets(format: Format, entrants: u32) -> Vec<RawSet> {
    let size = entrants.next_power_of_two().max(2);
    let rounds = size.trailing_zeros();
    let order = seed_order(size);
    let mut raw: Vec<RawSet> = Vec::new();
    // Per winners' round, its sets' indices in `raw`; `reach[i]` for each winners' set.
    let mut winners: Vec<Vec<usize>> = Vec::new();
    let mut reach: Vec<Reach> = Vec::new();

    let mut feed: Vec<(RawSource, Reach)> = order
        .iter()
        .enumerate()
        .map(|(position, &seed)| {
            let source = if seed <= entrants { RawSource::Seed(seed) } else { RawSource::Nobody };
            (source, Reach::of(position, size as usize))
        })
        .collect();
    for round in 1..=rounds {
        let mut ids = Vec::new();
        let mut next = Vec::new();
        for pair in feed.chunks_exact(2) {
            let id = raw.len();
            raw.push(RawSet {
                side: Side::Winners,
                round,
                slots: [pair[0].0, pair[1].0],
                winner_place: None,
                loser_place: None,
            });
            let both = pair[0].1.with(&pair[1].1);
            reach.push(both.clone());
            next.push((RawSource::Winner(id), both));
            ids.push(id);
        }
        winners.push(ids);
        feed = next;
    }
    let last = *winners.last().and_then(|ids| ids.first()).expect("a bracket has a final");

    match format {
        Format::SingleElimination { third_place } => {
            for ids in &winners {
                for &id in ids {
                    raw[id].loser_place = Some(ids.len() as u32 + 1);
                }
            }
            raw[last].winner_place = Some(1);
            if third_place && rounds >= 2 {
                let semis = &winners[rounds as usize - 2];
                let (a, b) = (semis[0], semis[1]);
                raw[a].loser_place = None;
                raw[b].loser_place = None;
                raw.push(RawSet {
                    side: Side::ThirdPlace,
                    round: 1,
                    slots: [RawSource::Loser(a), RawSource::Loser(b)],
                    winner_place: Some(3),
                    loser_place: Some(4),
                });
            }
        }
        Format::DoubleElimination { grand_final_reset } => {
            // Who is alive in the losers' bracket, in bracket order.
            let mut alive: Vec<(RawSource, Reach)> =
                winners[0].iter().map(|&id| (RawSource::Loser(id), reach[id].clone())).collect();
            let mut losers: Vec<Vec<usize>> = Vec::new();
            let play = |raw: &mut Vec<RawSet>, losers: &mut Vec<Vec<usize>>, pairs: Vec<[(RawSource, Reach); 2]>| {
                let round = losers.len() as u32 + 1;
                let mut ids = Vec::new();
                let mut next = Vec::new();
                for [a, b] in pairs {
                    let id = raw.len();
                    raw.push(RawSet {
                        side: Side::Losers,
                        round,
                        slots: [a.0, b.0],
                        winner_place: None,
                        loser_place: None,
                    });
                    next.push((RawSource::Winner(id), a.1.with(&b.1)));
                    ids.push(id);
                }
                losers.push(ids);
                next
            };
            for (nth, dropping) in winners[1..].iter().enumerate() {
                // The survivors play each other, then the winners' round's losers come in.
                let pairs = alive.chunks_exact(2).map(|p| [p[0].clone(), p[1].clone()]).collect();
                alive = play(&mut raw, &mut losers, pairs);
                let drops: Vec<(RawSource, Reach)> =
                    dropping.iter().map(|&id| (RawSource::Loser(id), reach[id].clone())).collect();
                let survivors: Vec<Reach> = alive.iter().map(|a| a.1.clone()).collect();
                let drop_reach: Vec<Reach> = drops.iter().map(|d| d.1.clone()).collect();
                let mask = drop_mask(&survivors, &drop_reach, nth + 1);
                let pairs = (0..alive.len()).map(|i| [alive[i].clone(), drops[i ^ mask].clone()]).collect();
                alive = play(&mut raw, &mut losers, pairs);
            }
            // The losers' final's loser is third, the round before fourth, then 5, 5, 7, 7, 9, ...
            let mut place = 3;
            for ids in losers.iter().rev() {
                for &id in ids {
                    raw[id].loser_place = Some(place);
                }
                place += ids.len() as u32;
            }
            let grand = raw.len();
            raw.push(RawSet {
                side: Side::GrandFinal,
                round: 1,
                slots: [RawSource::Winner(last), alive[0].0],
                winner_place: if grand_final_reset { None } else { Some(1) },
                loser_place: if grand_final_reset { None } else { Some(2) },
            });
            if grand_final_reset {
                raw.push(RawSet {
                    side: Side::GrandFinalReset,
                    round: 1,
                    slots: [RawSource::Winner(grand), RawSource::Loser(grand)],
                    winner_place: Some(1),
                    loser_place: Some(2),
                });
            }
        }
    }
    raw
}

/// What a set of the full bracket is once the seeds past the entrant count are nobody.
#[derive(Clone, Copy)]
enum Kept {
    /// Two players: a set that is played.
    Set(SetId),
    /// One player, who goes on without playing (a bye).
    Bye(Source),
    Nobody,
}

/// The sets that are played, for `entrants` of [`MIN_ENTRANTS`] to [`MAX_ENTRANTS`].
pub(crate) fn sets(format: Format, entrants: u32) -> Vec<Set> {
    let raw = raw_sets(format, entrants);
    let mut kept: Vec<Kept> = Vec::with_capacity(raw.len());
    let mut sets: Vec<Set> = Vec::new();
    for set in &raw {
        let slots = set.slots.map(|source| match source {
            RawSource::Seed(seed) => Some(Source::Seed(seed)),
            RawSource::Nobody => None,
            RawSource::Winner(of) => match kept[of] {
                Kept::Set(id) => Some(Source::Winner(id)),
                Kept::Bye(source) => Some(source),
                Kept::Nobody => None,
            },
            RawSource::Loser(of) => match kept[of] {
                Kept::Set(id) => Some(Source::Loser(id)),
                Kept::Bye(_) | Kept::Nobody => None,
            },
        });
        kept.push(match slots {
            [Some(a), Some(b)] => {
                let id = sets.len() as SetId;
                sets.push(Set {
                    id,
                    side: set.side,
                    round: set.round,
                    slots: [a, b],
                    winner_place: set.winner_place,
                    loser_place: set.loser_place,
                });
                Kept::Set(id)
            }
            [Some(only), None] | [None, Some(only)] => {
                // A bye in a set that would have been its winner's last (the third place set with
                // three entrants): the player has that place from the set they came from.
                if let Some(place) = set.winner_place {
                    match only {
                        Source::Winner(id) => sets[id as usize].winner_place = Some(place),
                        Source::Loser(id) => sets[id as usize].loser_place = Some(place),
                        Source::Seed(_) => {}
                    }
                }
                Kept::Bye(only)
            }
            [None, None] => Kept::Nobody,
        });
    }
    sets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_meet_as_late_as_they_can() {
        assert_eq!(seed_order(2), [1, 2]);
        assert_eq!(seed_order(4), [1, 4, 2, 3]);
        assert_eq!(seed_order(8), [1, 8, 4, 5, 2, 7, 3, 6]);
        assert_eq!(seed_order(16), [1, 16, 8, 9, 4, 13, 5, 12, 2, 15, 7, 10, 3, 14, 6, 11]);
    }

    #[test]
    fn the_winners_round_two_losers_cross_to_the_other_half() {
        // 16 entrants: losers' round 2 is set i's winner against the loser of winners' round 2's
        // set i + 2 (the other half), so nobody meets the player they beat in round 1.
        let sets = sets(Format::DoubleElimination { grand_final_reset: true }, 16);
        let round2: Vec<&Set> = sets.iter().filter(|s| s.side == Side::Losers && s.round == 2).collect();
        let winners2: Vec<SetId> =
            sets.iter().filter(|s| s.side == Side::Winners && s.round == 2).map(|s| s.id).collect();
        let drops: Vec<Source> = round2.iter().map(|s| s.slots[1]).collect();
        let crossed: Vec<Source> = [2, 3, 0, 1].map(|i| Source::Loser(winners2[i])).to_vec();
        assert_eq!(drops, crossed);
    }
}
