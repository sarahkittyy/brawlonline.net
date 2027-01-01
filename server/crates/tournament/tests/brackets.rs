//! Brackets played through: every entrant count, random results, disqualifications and resets.

use std::collections::{BTreeMap, BTreeSet};

use tournament::{Bracket, BracketError, Format, How, Seed, SetId, SetResult, Side, Source, Status};

const DOUBLE: Format = Format::DoubleElimination { grand_final_reset: true };
const DOUBLE_ONE_FINAL: Format = Format::DoubleElimination { grand_final_reset: false };
const SINGLE: Format = Format::SingleElimination { third_place: false };
const SINGLE_THIRD: Format = Format::SingleElimination { third_place: true };

/// xorshift64*: the tests' own random numbers, the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Plays one ready set with a random winner, 2-0 or 2-1.
fn play_one(bracket: &mut Bracket, rng: &mut Rng) -> Option<SetId> {
    let ready = bracket.ready();
    let id = *ready.get(rng.below(ready.len().max(1) as u64) as usize)?;
    let winner = rng.below(2) as usize;
    let mut score = [0, 0];
    score[winner] = 2;
    score[1 - winner] = rng.below(2) as u8;
    bracket.report(id, winner, score).unwrap();
    Some(id)
}

fn play_out(bracket: &mut Bracket, rng: &mut Rng) {
    while play_one(bracket, rng).is_some() {}
}

fn losses(bracket: &Bracket) -> BTreeMap<Seed, u32> {
    let mut losses = BTreeMap::new();
    for set in bracket.sets() {
        if let Some(result) = bracket.results()[set.id as usize] {
            *losses.entry(bracket.player(set.id, 1 - result.winner as usize).unwrap()).or_insert(0) += 1;
        }
    }
    losses
}

#[test]
fn set_counts() {
    for n in 2..=200 {
        assert_eq!(Bracket::new(SINGLE, n).unwrap().sets().len() as u32, n - 1, "single, {n}");
        let third = u32::from(n >= 4);
        assert_eq!(Bracket::new(SINGLE_THIRD, n).unwrap().sets().len() as u32, n - 1 + third, "third place, {n}");
        // Everyone but the champion loses twice: 2n - 2 sets, the last of them the reset.
        assert_eq!(Bracket::new(DOUBLE_ONE_FINAL, n).unwrap().sets().len() as u32, 2 * n - 2, "one final, {n}");
        assert_eq!(Bracket::new(DOUBLE, n).unwrap().sets().len() as u32, 2 * n - 1, "double, {n}");
    }
    assert_eq!(Bracket::new(DOUBLE, 1).unwrap_err(), BracketError::Entrants);
    assert_eq!(Bracket::new(DOUBLE, 1025).unwrap_err(), BracketError::Entrants);
    assert!(Bracket::new(DOUBLE, 1024).is_ok());
}

#[test]
fn players_come_from_earlier_sets() {
    for format in [SINGLE, SINGLE_THIRD, DOUBLE, DOUBLE_ONE_FINAL] {
        for n in 2..=130 {
            let bracket = Bracket::new(format, n).unwrap();
            let mut seeds = BTreeSet::new();
            let mut used = std::collections::HashSet::new();
            for (index, set) in bracket.sets().iter().enumerate() {
                assert_eq!(set.id as usize, index);
                for source in set.slots {
                    match source {
                        Source::Seed(seed) => assert!(seeds.insert(seed), "{format:?} {n}: seed {seed} twice"),
                        Source::Winner(from) | Source::Loser(from) => {
                            assert!(from < set.id, "{format:?} {n}: set {} reads set {from}", set.id);
                            assert!(used.insert(source), "{format:?} {n}: {source:?} used twice");
                        }
                    }
                }
            }
            assert_eq!(seeds, (1..=n).collect(), "{format:?} {n}");
        }
    }
}

#[test]
fn the_best_seeds_have_the_byes() {
    // 5 entrants in a bracket of 8: seeds 1, 2 and 3 wait for round 2, and 4 plays 5.
    let bracket = Bracket::new(SINGLE, 5).unwrap();
    let first: Vec<_> = bracket.sets().iter().filter(|s| s.round == 1).map(|s| s.slots).collect();
    assert_eq!(first, [[Source::Seed(4), Source::Seed(5)]]);
    let second: Vec<_> = bracket.sets().iter().filter(|s| s.round == 2).map(|s| s.slots).collect();
    assert_eq!(second, [[Source::Seed(1), Source::Winner(0)], [Source::Seed(2), Source::Seed(3)]]);
}

#[test]
fn every_bracket_plays_out() {
    let mut rng = Rng(0x5EED);
    for format in [SINGLE, SINGLE_THIRD, DOUBLE, DOUBLE_ONE_FINAL] {
        for n in 2..=130 {
            for _ in 0..3 {
                let mut bracket = Bracket::new(format, n).unwrap();
                assert!(!bracket.is_complete());
                assert_eq!(bracket.champion(), None);
                play_out(&mut bracket, &mut rng);
                assert!(bracket.is_complete(), "{format:?} {n}");

                let places = bracket.placements();
                let seeds: BTreeSet<Seed> = places.iter().map(|p| p.seed).collect();
                assert_eq!(places.len() as u32, n, "{format:?} {n}: everyone has one place");
                assert_eq!(seeds, (1..=n).collect(), "{format:?} {n}");
                assert_eq!(bracket.champion(), Some(places[0].seed));
                // A place is one more than the number of entrants who did better.
                for placement in &places {
                    let better = places.iter().filter(|p| p.place < placement.place).count();
                    assert_eq!(placement.place as usize, better + 1, "{format:?} {n}: {places:?}");
                }

                let losses = losses(&bracket);
                let champion = bracket.champion().unwrap();
                for placement in &places {
                    let lost = losses.get(&placement.seed).copied().unwrap_or(0);
                    let expected = match (format, placement.seed == champion) {
                        (Format::SingleElimination { .. }, true) => 0..=0,
                        // The third place set is a second loss for one semifinal loser.
                        (Format::SingleElimination { .. }, false) => 1..=2,
                        (Format::DoubleElimination { .. }, true) => 0..=1,
                        (Format::DoubleElimination { grand_final_reset: false }, false) if placement.place == 2 => {
                            1..=2
                        }
                        (Format::DoubleElimination { .. }, false) => 2..=2,
                    };
                    assert!(expected.contains(&lost), "{format:?} {n}: seed {} lost {lost}", placement.seed);
                }
            }
        }
    }
}

#[test]
fn places_are_the_usual_ones() {
    let places = |format, n| -> Vec<u32> {
        let mut bracket = Bracket::new(format, n).unwrap();
        play_out(&mut bracket, &mut Rng(n as u64 + 1));
        bracket.placements().iter().map(|p| p.place).collect()
    };
    assert_eq!(places(DOUBLE, 16), [1, 2, 3, 4, 5, 5, 7, 7, 9, 9, 9, 9, 13, 13, 13, 13]);
    assert_eq!(places(DOUBLE, 5), [1, 2, 3, 4, 5]);
    assert_eq!(places(DOUBLE, 2), [1, 2]);
    assert_eq!(places(SINGLE, 8), [1, 2, 3, 3, 5, 5, 5, 5]);
    assert_eq!(places(SINGLE_THIRD, 8), [1, 2, 3, 4, 5, 5, 5, 5]);
    // Three entrants have one semifinal: its loser is third without a third place set.
    assert_eq!(places(SINGLE_THIRD, 3), [1, 2, 3]);
}

/// Per set, the seeds that can come to each slot.
fn reach(bracket: &Bracket) -> Vec<[BTreeSet<Seed>; 2]> {
    let mut reach: Vec<[BTreeSet<Seed>; 2]> = Vec::new();
    for set in bracket.sets() {
        let slots = set.slots.map(|source| match source {
            Source::Seed(seed) => BTreeSet::from([seed]),
            Source::Winner(from) | Source::Loser(from) => {
                let [a, b] = &reach[from as usize];
                a.union(b).copied().collect()
            }
        });
        reach.push(slots);
    }
    reach
}

/// The first losers' round with a set where two players could meet for the second time.
fn first_rematch_round(bracket: &Bracket) -> Option<u32> {
    let reach = reach(bracket);
    bracket
        .sets()
        .iter()
        .filter(|set| set.side == Side::Losers && !reach[set.id as usize][0].is_disjoint(&reach[set.id as usize][1]))
        .map(|set| set.round)
        .min()
}

#[test]
fn rematches_come_as_late_as_they_can() {
    // In a bracket of 2^k, the losers of winners' round r come in at losers' round 2r - 2, where
    // 2^k / 2^r sets are played, against players who carry the r - 1 rounds of losers before them.
    // The newcomers are placed by moving whole halves, quarters, ... of the bracket (`drop_mask`),
    // and each of those earlier rounds rules out one such placement: nobody can be kept from a
    // second meeting once r is more than the sets of that round, and in the round between (2r - 1)
    // once r is more than half of them. The brackets reach exactly that limit.
    for k in 2..=10u32 {
        let size = 1u32 << k;
        let limit = (2..=k)
            .find_map(|r| {
                let sets = size >> r;
                if r > sets {
                    Some(2 * r - 2)
                } else if r > sets / 2 {
                    Some(2 * r - 1)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(first_rematch_round(&Bracket::new(DOUBLE, size).unwrap()), Some(limit), "{size} entrants");
    }
    let first = [4, 8, 16, 32, 64, 128, 256, 512, 1024].map(|n| first_rematch_round(&Bracket::new(DOUBLE, n).unwrap()));
    assert_eq!(first.map(Option::unwrap), [2, 3, 4, 5, 7, 8, 9, 11, 13]);
}

#[test]
fn no_rematch_where_none_is_possible() {
    let mut rng = Rng(0xB0A7);
    for n in [8, 13, 16, 24, 32, 47, 64, 100] {
        let reach = reach(&Bracket::new(DOUBLE, n).unwrap());
        for _ in 0..40 {
            let mut bracket = Bracket::new(DOUBLE, n).unwrap();
            let mut met: BTreeSet<(Seed, Seed)> = BTreeSet::new();
            while let Some(id) = play_one(&mut bracket, &mut rng) {
                let (a, b) = (bracket.player(id, 0).unwrap(), bracket.player(id, 1).unwrap());
                let again = !met.insert((a.min(b), a.max(b)));
                let possible = !reach[id as usize][0].is_disjoint(&reach[id as usize][1]);
                assert!(possible || !again, "{n} entrants: set {id} is {a} against {b} again");
            }
        }
    }
}

#[test]
fn the_grand_final() {
    // Two entrants: the winners' final, then the grand final between the same two.
    let mut bracket = Bracket::new(DOUBLE, 2).unwrap();
    let sides: Vec<Side> = bracket.sets().iter().map(|s| s.side).collect();
    assert_eq!(sides, [Side::Winners, Side::GrandFinal, Side::GrandFinalReset]);
    bracket.report(0, 0, [2, 0]).unwrap();
    assert_eq!((bracket.player(1, 0), bracket.player(1, 1)), (Some(1), Some(2)));
    assert_eq!(bracket.status(2), Ok(Status::Waiting));

    // The winners' side wins it: no reset.
    let mut won = bracket.clone();
    won.report(1, 0, [3, 1]).unwrap();
    assert_eq!(won.status(2), Ok(Status::Skipped));
    assert!(won.is_complete());
    assert_eq!(won.champion(), Some(1));
    assert_eq!(won.placements().iter().map(|p| (p.seed, p.place)).collect::<Vec<_>>(), [(1, 1), (2, 2)]);
    assert_eq!(won.report(2, 0, [3, 0]), Err(BracketError::NotReady));

    // The losers' side wins it: the reset decides.
    bracket.report(1, 1, [2, 3]).unwrap();
    assert!(!bracket.is_complete());
    assert_eq!(bracket.champion(), None);
    assert_eq!(bracket.ready(), [2]);
    assert_eq!((bracket.player(2, 0), bracket.player(2, 1)), (Some(2), Some(1)));
    bracket.report(2, 1, [0, 3]).unwrap();
    assert_eq!(bracket.champion(), Some(1));

    // Without a reset the grand final is the last set.
    let mut one = Bracket::new(DOUBLE_ONE_FINAL, 2).unwrap();
    one.report(0, 0, [2, 0]).unwrap();
    one.report(1, 1, [2, 3]).unwrap();
    assert!(one.is_complete());
    assert_eq!(one.champion(), Some(2));
}

#[test]
fn reports_are_checked() {
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    assert_eq!(bracket.report(99, 0, [2, 0]), Err(BracketError::NoSuchSet));
    assert_eq!(bracket.report(0, 2, [2, 0]), Err(BracketError::BadSlot));
    assert_eq!(bracket.report(0, 0, [1, 1]), Err(BracketError::BadScore));
    assert_eq!(bracket.report(0, 0, [1, 2]), Err(BracketError::BadScore));
    assert_eq!(bracket.report(2, 0, [2, 0]), Err(BracketError::NotReady));
    assert_eq!(bracket.report(0, 1, [0, 2]), Ok(vec![]));
    assert_eq!(bracket.report(0, 0, [2, 0]), Err(BracketError::AlreadyDone));
    assert_eq!(bracket.results()[0], Some(SetResult { winner: 1, score: [0, 2], how: How::Played }));
    assert_eq!(bracket.status(99), Err(BracketError::NoSuchSet));
    assert_eq!(bracket.player(99, 0), None);
    assert_eq!(bracket.player(0, 2), None);
}

#[test]
fn a_forfeit_is_one_set() {
    // Seed 1 misses the first set: they go on in the losers' bracket and can still win.
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    assert_eq!((bracket.player(0, 0), bracket.player(0, 1)), (Some(1), Some(4)));
    bracket.forfeit(0, 0).unwrap();
    assert_eq!(bracket.results()[0], Some(SetResult { winner: 1, score: [0, 0], how: How::Forfeit }));
    assert!(bracket.disqualified().is_empty());
    bracket.report(1, 0, [2, 0]).unwrap();
    let losers = bracket.sets().iter().find(|s| s.side == Side::Losers).unwrap().id;
    assert_eq!(bracket.status(losers), Ok(Status::Ready));
    assert!([bracket.player(losers, 0), bracket.player(losers, 1)].contains(&Some(1)));
}

#[test]
fn a_disqualified_player_forfeits_everything() {
    let mut rng = Rng(0xD15C);
    for format in [SINGLE_THIRD, DOUBLE] {
        for n in [2, 3, 5, 8, 13, 16, 31] {
            for _ in 0..20 {
                let mut bracket = Bracket::new(format, n).unwrap();
                // Some sets, then up to three players are taken out at random points.
                let mut gone: Vec<(Seed, BTreeSet<SetId>)> = Vec::new();
                loop {
                    if gone.len() < 3 && rng.below(4) == 0 {
                        let seed = 1 + rng.below(n as u64) as Seed;
                        let before: BTreeSet<SetId> = (0..bracket.sets().len() as SetId)
                            .filter(|&id| bracket.results()[id as usize].is_some())
                            .collect();
                        bracket.disqualify(seed).unwrap();
                        gone.push((seed, before));
                    }
                    // Nobody waits for a disqualified player.
                    for id in bracket.ready() {
                        for slot in 0..2 {
                            assert!(!bracket.disqualified().contains(&bracket.player(id, slot).unwrap()));
                        }
                    }
                    if play_one(&mut bracket, &mut rng).is_none() {
                        break;
                    }
                }
                assert!(bracket.is_complete(), "{format:?} {n}");
                assert_eq!(bracket.placements().len() as u32, n);
                // Every set a disqualified player was in afterwards is a forfeit, and they won it
                // only against another disqualified player.
                for (seed, before) in &gone {
                    for set in bracket.sets() {
                        let players = [bracket.player(set.id, 0), bracket.player(set.id, 1)];
                        let Some(result) = bracket.results()[set.id as usize] else { continue };
                        if before.contains(&set.id) || !players.contains(&Some(*seed)) {
                            continue;
                        }
                        assert_eq!(result.how, How::Forfeit, "{format:?} {n}: set {} of seed {seed}", set.id);
                        let winner = players[result.winner as usize].unwrap();
                        let loser = players[1 - result.winner as usize].unwrap();
                        assert!(winner != *seed || bracket.disqualified().contains(&loser));
                    }
                }
            }
        }
    }
    assert_eq!(Bracket::new(DOUBLE, 4).unwrap().disqualify(5), Err(BracketError::NoSuchSeed));
    assert_eq!(Bracket::new(DOUBLE, 4).unwrap().disqualify(0), Err(BracketError::NoSuchSeed));
}

#[test]
fn a_disqualification_reaches_the_sets_to_come() {
    // 4 entrants, double elimination: seed 4 is taken out before anything is played.
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    assert_eq!(bracket.disqualify(4), Ok(vec![0]));
    assert_eq!(bracket.results()[0], Some(SetResult { winner: 0, score: [0, 0], how: How::Forfeit }));
    // Their losers' set is forfeited as soon as its other player is known.
    let forfeited = bracket.report(1, 0, [2, 1]).unwrap();
    assert_eq!(forfeited.len(), 1);
    assert_eq!(bracket.sets()[forfeited[0] as usize].side, Side::Losers);
    assert_eq!(bracket.placements().iter().map(|p| (p.seed, p.place)).collect::<Vec<_>>(), [(4, 4)]);

    // Reinstated, the sets to come are played; the forfeits stay until they are reset.
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    bracket.disqualify(4).unwrap();
    bracket.reinstate(4).unwrap();
    assert_eq!(bracket.status(0), Ok(Status::Done));
    assert_eq!(bracket.reset(0, false), Ok(vec![0]));
    assert_eq!(bracket.status(0), Ok(Status::Ready));
}

#[test]
fn a_reset_takes_the_later_sets_with_it() {
    let mut bracket = Bracket::new(DOUBLE, 8).unwrap();
    assert_eq!(bracket.reset(0, false), Err(BracketError::NotDone));
    assert_eq!(bracket.reset(99, false), Err(BracketError::NoSuchSet));
    for id in 0..4 {
        bracket.report(id, 0, [2, 0]).unwrap();
    }
    // Nothing was played with set 3's players yet.
    assert_eq!(bracket.reset(3, false), Ok(vec![3]));
    bracket.report(3, 1, [1, 2]).unwrap();

    let before = bracket.clone();
    let mut rng = Rng(0x2E5E7);
    play_out(&mut bracket, &mut rng);
    assert!(bracket.is_complete());

    // Set 0's winner and loser both played on: the reset names those sets, and does nothing.
    let played = bracket.clone();
    let Err(BracketError::LaterSetsPlayed(later)) = bracket.reset(0, false) else { panic!("later sets were played") };
    assert_eq!(bracket, played);
    assert!(!later.is_empty() && !later.contains(&0));
    let cleared = bracket.reset(0, true).unwrap();
    assert_eq!(cleared, [vec![0], later].concat());
    for id in 0..bracket.sets().len() as SetId {
        let was = before.results()[id as usize];
        let now = bracket.results()[id as usize];
        if cleared.contains(&id) {
            assert_eq!(now, None);
        } else {
            assert_eq!(now, played.results()[id as usize]);
        }
        // What was played before the play-out and not downstream of set 0 is untouched.
        if was.is_some() && id != 0 {
            assert_eq!(now, was);
        }
    }
    assert_eq!(bracket.status(0), Ok(Status::Ready));
    // The grand final was downstream: the bracket is open again and plays out again.
    assert!(!bracket.is_complete());
    play_out(&mut bracket, &mut rng);
    assert!(bracket.is_complete());
    assert_eq!(bracket.placements().len(), 8);
}

#[test]
fn a_stored_bracket_comes_back_the_same() {
    let mut rng = Rng(0x570E);
    for format in [SINGLE_THIRD, DOUBLE] {
        for n in [2, 7, 16, 33] {
            let mut bracket = Bracket::new(format, n).unwrap();
            loop {
                let results = serde_json::to_string(bracket.results()).unwrap();
                let results: Vec<Option<SetResult>> = serde_json::from_str(&results).unwrap();
                let back = Bracket::restore(format, n, &results, bracket.disqualified().iter().copied()).unwrap();
                assert_eq!(back, bracket);
                if rng.below(6) == 0 {
                    bracket.disqualify(1 + rng.below(n as u64) as Seed).unwrap();
                }
                if play_one(&mut bracket, &mut rng).is_none() {
                    break;
                }
            }
        }
    }
    // Results that cannot be: the wrong count, a set whose players are not known, a bad score.
    let played = Some(SetResult { winner: 0, score: [2, 0], how: How::Played });
    assert_eq!(Bracket::restore(DOUBLE, 4, &[None; 3], []), Err(BracketError::Stored));
    assert_eq!(
        Bracket::restore(DOUBLE, 4, &[None, None, played, None, None, None, None], []),
        Err(BracketError::Stored)
    );
    let bad = Some(SetResult { winner: 0, score: [0, 2], how: How::Played });
    assert_eq!(Bracket::restore(DOUBLE, 4, &[bad, None, None, None, None, None, None], []), Err(BracketError::Stored));
    assert_eq!(Bracket::restore(DOUBLE, 4, &[None; 7], [9]), Err(BracketError::Stored));
    assert!(Bracket::restore(DOUBLE, 4, &[played, None, None, None, None, None, None], [2]).is_ok());
}

#[test]
fn the_stored_forms() {
    assert_eq!(serde_json::to_string(&DOUBLE).unwrap(), r#"{"type":"double-elimination","grandFinalReset":true}"#);
    assert_eq!(serde_json::to_string(&SINGLE_THIRD).unwrap(), r#"{"type":"single-elimination","thirdPlace":true}"#);
    assert_eq!(
        serde_json::to_string(&SetResult { winner: 1, score: [1, 2], how: How::Played }).unwrap(),
        r#"{"winner":1,"score":[1,2],"how":"played"}"#
    );
    let bracket = Bracket::new(DOUBLE, 4).unwrap();
    let set = &bracket.sets()[3];
    assert_eq!(
        serde_json::to_string(set).unwrap(),
        r#"{"id":3,"side":"losers","round":1,"slots":[{"loser":0},{"loser":1}],"winnerPlace":null,"loserPlace":4}"#
    );
}

/// FNV-1a over a bracket's sets: a stored tournament names its sets by id, so the structure a
/// format and an entrant count give must never change (`BRACKET_VERSION`).
fn fingerprint(format: Format, n: u32) -> u64 {
    let sets = serde_json::to_string(Bracket::new(format, n).unwrap().sets()).unwrap();
    sets.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| (hash ^ byte as u64).wrapping_mul(0x0100_0000_01b3))
}

#[test]
fn the_structure_is_pinned() {
    assert_eq!(tournament::BRACKET_VERSION, 1);
    let prints: Vec<u64> =
        [(DOUBLE, 8), (DOUBLE, 13), (DOUBLE, 64), (DOUBLE_ONE_FINAL, 32), (SINGLE, 16), (SINGLE_THIRD, 21)]
            .map(|(format, n)| fingerprint(format, n))
            .to_vec();
    assert_eq!(
        prints,
        [
            17579186555612842094,
            13535406500101513300,
            11458115244458679952,
            17894745921060058633,
            7822836162501963813,
            6472639859226911641
        ]
    );
}

#[test]
fn staff_correct_the_games_of_a_set() {
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    assert_eq!(bracket.rescore(0, [2, 0]), Err(BracketError::NotDone));
    assert_eq!(bracket.rescore(99, [2, 0]), Err(BracketError::NoSuchSet));
    bracket.report(0, 1, [0, 2]).unwrap();
    bracket.report(1, 0, [2, 0]).unwrap();
    let after = (bracket.player(2, 1), bracket.player(3, 0));
    assert_eq!(bracket.rescore(0, [1, 2]), Ok(()));
    assert_eq!(bracket.results()[0], Some(SetResult { winner: 1, score: [1, 2], how: How::Played }));
    // The winner stays: a score that says otherwise is refused, and nothing after the set moves.
    assert_eq!(bracket.rescore(0, [2, 1]), Err(BracketError::BadScore));
    assert_eq!((bracket.player(2, 1), bracket.player(3, 0)), after);
    // A forfeit that was played after all.
    let mut bracket = Bracket::new(DOUBLE, 4).unwrap();
    bracket.forfeit(0, 0).unwrap();
    bracket.rescore(0, [0, 2]).unwrap();
    assert_eq!(bracket.results()[0], Some(SetResult { winner: 1, score: [0, 2], how: How::Played }));
}
