//! Whole tournaments on a made-up clock: players who are there, players who walk away, staff.

use std::collections::BTreeSet;

use tournament::{
    Absence, Bracket, Format, Happened, How, LiveError, Objection, Owed, Phase, Rules, Run, RunError, Seed, SetId,
    Side, Step,
};

const DOUBLE: Format = Format::DoubleElimination { grand_final_reset: true };
const SINGLE: Format = Format::SingleElimination { third_place: true };

/// Absent players forfeit by themselves. No confirm time: a set that ends has its result at once.
fn auto() -> Rules {
    Rules { absence: Absence { seconds: 300, forfeits: true }, confirm_seconds: 0, ..Rules::default() }
}

/// Staff decide about absent players. No confirm time.
fn staff() -> Rules {
    Rules { confirm_seconds: 0, ..Rules::default() }
}

/// The same with the confirm time tournaments have.
fn confirming(rules: Rules) -> Rules {
    Rules { confirm_seconds: 60, ..rules }
}

/// xorshift64*: the tests' own random numbers, the same on every run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) % n
    }
}

/// The rule a run keeps, and that it comes back from storage the same.
fn check(run: &Run) {
    assert_eq!(run.live().keys().copied().collect::<Vec<SetId>>(), run.bracket().ready());
    let stored = serde_json::to_string(run).unwrap();
    assert_eq!(&serde_json::from_str::<Run>(&stored).unwrap(), run);
}

#[test]
fn the_defaults() {
    let rules = Rules::default();
    assert_eq!((rules.best_of, rules.finals_best_of, rules.finals_from), (3, 5, 8));
    assert_eq!(rules.confirm_seconds, 60);
    assert_eq!(rules.absence, Absence { seconds: 300, forfeits: false });
    for bad in [
        Rules { best_of: 2, ..rules },
        Rules { finals_best_of: 11, ..rules },
        Rules { absence: Absence { seconds: 0, forfeits: false }, ..rules },
    ] {
        assert_eq!(Run::start(DOUBLE, 8, 0, bad).unwrap_err(), RunError::Rules);
    }
}

#[test]
fn best_of_five_from_top_eight() {
    // 16 entrants, double elimination: the winners' semifinals and final, the losers' rounds from
    // the one whose losers are 7th, and the grand final.
    let run = Run::start(DOUBLE, 16, 0, staff()).unwrap();
    let mut five = std::collections::HashSet::new();
    for set in run.bracket().sets() {
        if run.best_of(set.id, staff()).unwrap() == 5 {
            five.insert((set.side, set.round));
        } else {
            assert_eq!(run.best_of(set.id, staff()).unwrap(), 3);
        }
    }
    let expected = [
        (Side::Winners, 3),
        (Side::Winners, 4),
        (Side::Losers, 3),
        (Side::Losers, 4),
        (Side::Losers, 5),
        (Side::Losers, 6),
        (Side::GrandFinal, 1),
        (Side::GrandFinalReset, 1),
    ];
    assert_eq!(five, std::collections::HashSet::from(expected));
    // The first sets were called with their length.
    assert!(run.live().values().all(|set| set.best_of() == 3));

    let top = |bracket: &Bracket, side, round| {
        let set = bracket.sets().iter().find(|s| (s.side, s.round) == (side, round)).unwrap();
        bracket.top(set.id).unwrap()
    };
    let winners: Vec<u32> = (1..=4).map(|round| top(run.bracket(), Side::Winners, round)).collect();
    let losers: Vec<u32> = (1..=6).map(|round| top(run.bracket(), Side::Losers, round)).collect();
    assert_eq!((winners, losers), (vec![16, 16, 8, 4], vec![16, 12, 8, 6, 4, 3]));
    // Single elimination: the quarterfinals are top 8; the third place set is top 4.
    let single = Bracket::new(SINGLE, 16).unwrap();
    let rounds: Vec<u32> = (1..=4).map(|round| top(&single, Side::Winners, round)).collect();
    assert_eq!((rounds, top(&single, Side::ThirdPlace, 1)), (vec![16, 8, 4, 2], 4));
    // 13 entrants count as the 16 they are a bracket of.
    assert_eq!(top(&Bracket::new(DOUBLE, 13).unwrap(), Side::Winners, 3), 8);

    // Every set the same length, or other lengths: the tournament's choice.
    let all_three = Rules { finals_from: 0, ..staff() };
    assert!(run.bracket().sets().iter().all(|set| run.best_of(set.id, all_three).unwrap() == 3));
    let finals_only = Rules { best_of: 1, finals_best_of: 3, finals_from: 2, ..staff() };
    let long: Vec<Side> =
        run.bracket().sets().iter().filter(|s| run.best_of(s.id, finals_only).unwrap() == 3).map(|s| s.side).collect();
    assert_eq!(long, [Side::GrandFinal, Side::GrandFinalReset]);
}

/// One tournament: every 20 s the clocks are looked at, and the players who are there do what is
/// asked of them. Players walk away for good at random moments; `staff` forfeit absent players by
/// hand where the tournament does not.
fn play(
    format: Format,
    entrants: u32,
    rules: Rules,
    leave_one_in: u64,
    rng: &mut Rng,
) -> (Run, BTreeSet<Seed>, Vec<Happened>) {
    let mut now = 1_000;
    let mut run = Run::start(format, entrants, now, rules).unwrap();
    let mut gone: BTreeSet<Seed> = BTreeSet::new();
    let mut happened = Vec::new();
    check(&run);
    while !run.bracket().is_complete() {
        now += 20;
        assert!(now < 2_000_000, "{format:?} {entrants}: the tournament does not end");
        happened.extend(run.tick(now, rules));
        check(&run);
        let called: Vec<SetId> = run.live().keys().copied().collect();
        for id in called {
            // An earlier set's end in this same pass can have called this one off (never, in fact:
            // a result only calls sets).
            let Some(set) = run.live().get(&id).cloned() else { continue };
            let seeds = [0, 1].map(|slot| run.bracket().player(id, slot).unwrap());
            for (slot, &seed) in seeds.iter().enumerate() {
                if leave_one_in > 0
                    && rng.below(leave_one_in) == 0
                    && gone.insert(seed)
                    && set.phase() != Phase::Playing
                {
                    // Half of them close the game too.
                    if rng.below(2) == 0 {
                        run.left(id, slot, now).unwrap();
                    }
                }
            }
            let there = seeds.map(|seed| !gone.contains(&seed));
            match set.phase() {
                Phase::Setup => {
                    for (slot, &here) in there.iter().enumerate() {
                        if !here || !run.live().contains_key(&id) {
                            continue;
                        }
                        // Sometimes at once, sometimes late, but always before their time is up.
                        let deadline = run.watch(id, now, rules).unwrap().players[slot].deadline;
                        let late = deadline.is_some_and(|deadline| deadline <= now + 60);
                        let roll = if late { 0 } else { rng.below(3) };
                        match (run.live()[&id].owed(slot), roll) {
                            (Some(Owed::Answer), 0) => run.answer(id, slot, now).unwrap(),
                            (Some(Owed::Ready), 0) => {
                                run.ready(id, slot, now).unwrap();
                            }
                            (Some(Owed::Ready), 1) => run.seen(id, slot, now).unwrap(),
                            _ => {}
                        }
                    }
                    // Staff, where the tournament leaves it to them.
                    if !rules.absence.forfeits && run.live().contains_key(&id) {
                        let absent = run.watch(id, now, rules).unwrap().players.map(|p| p.absent);
                        match absent {
                            [true, false] => drop(run.forfeit(id, 0, now, rules).unwrap()),
                            [false, true] => drop(run.forfeit(id, 1, now, rules).unwrap()),
                            [true, true] => drop(run.forfeit_both(id, now, rules).unwrap()),
                            [false, false] => {}
                        }
                    }
                }
                Phase::Playing => {
                    // A game lasts a few minutes; a player who is gone loses it.
                    if rng.below(8) == 0 {
                        let winner = match there {
                            [true, false] => 0,
                            [false, true] => 1,
                            _ => rng.below(2) as usize,
                        };
                        run.game_over(id, winner, now, rules).unwrap();
                    }
                }
                Phase::Over => unreachable!("a set that is over is not called"),
            }
            check(&run);
        }
    }
    (run, gone, happened)
}

#[test]
fn everyone_is_there() {
    let mut rng = Rng(0x7041);
    for format in [DOUBLE, SINGLE] {
        for entrants in [2, 3, 5, 8, 13, 16, 32] {
            let (run, _, happened) = play(format, entrants, confirming(auto()), 0, &mut rng);
            assert_eq!(happened, []);
            assert!(run.live().is_empty());
            assert_eq!(run.bracket().placements().len() as u32, entrants);
            // Every set was played out, to its length.
            for set in run.bracket().sets() {
                let Some(result) = run.bracket().results()[set.id as usize] else { continue };
                assert_eq!(result.how, How::Played);
                let length = run.best_of(set.id, auto()).unwrap();
                assert_eq!(
                    result.score[result.winner as usize],
                    length / 2 + 1,
                    "{format:?} {entrants}: set {}",
                    set.id
                );
            }
        }
    }
}

#[test]
fn players_walk_away_and_the_tournament_ends() {
    let mut rng = Rng(0xAFC);
    for round in 0..60 {
        let format = if round % 2 == 0 { DOUBLE } else { SINGLE };
        let entrants = 2 + rng.below(31) as u32;
        let (run, gone, happened) = play(format, entrants, confirming(auto()), 40, &mut rng);
        assert_eq!(run.bracket().placements().len() as u32, entrants);
        // Only players who walked away forfeit or are put out.
        for event in &happened {
            match event {
                Happened::Forfeit { loser, .. } => assert!(gone.contains(loser), "round {round}: {event:?}"),
                Happened::BothForfeit { seeds, .. } => {
                    assert!(seeds.iter().all(|s| gone.contains(s)), "round {round}: {event:?}")
                }
            }
        }
        // A no-show is a set lost: nobody is put out of the tournament for it.
        assert!(run.bracket().disqualified().is_empty());
        // A forfeit is never lost by a player who was there, and a set both forfeited had neither.
        for set in run.bracket().sets() {
            let Some(result) = run.bracket().results()[set.id as usize] else { continue };
            let loser = run.bracket().player(set.id, 1 - result.winner as usize).unwrap();
            let winner = run.bracket().player(set.id, result.winner as usize).unwrap();
            match result.how {
                How::Played => {}
                How::Forfeit => {
                    assert!(gone.contains(&loser), "round {round}: set {} forfeited by seed {loser}", set.id)
                }
                How::BothForfeit => {
                    assert!(gone.contains(&loser) && gone.contains(&winner), "round {round}: set {}", set.id)
                }
            }
            // When it ended is known, for the feed of what just finished.
            assert!(run.ended(set.id).is_some());
        }
    }
}

#[test]
fn staff_handle_absent_players_by_hand() {
    let mut rng = Rng(0x57AFF);
    for round in 0..30 {
        let entrants = 2 + rng.below(23) as u32;
        let (run, _, happened) = play(DOUBLE, entrants, confirming(staff()), 40, &mut rng);
        // Nothing happens by itself.
        assert_eq!(happened, [], "round {round}");
        assert_eq!(run.bracket().placements().len() as u32, entrants);
        assert!(run.bracket().disqualified().is_empty());
    }
    // Left alone, a set with an absent player waits for ever.
    let mut run = Run::start(DOUBLE, 2, 0, staff()).unwrap();
    run.ready(0, 0, 10).unwrap();
    assert_eq!(run.tick(1_000_000, staff()), []);
    assert_eq!(run.next_change(1_000_000, staff()), None);
    assert_eq!(run.watch(0, 1_000_000, staff()).unwrap().players.map(|p| p.absent), [false, true]);
    assert_eq!(run.live().len(), 1);
}

#[test]
fn a_no_show_loses_that_set_and_nothing_more() {
    // 4 entrants, best of 3 until the grand final. Seeds 1 and 4 never come; 2 and 3 are there.
    let rules = Rules { finals_from: 2, ..auto() };
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [0, 1]);
    assert_eq!((run.seat(1), run.seat(3), run.seat(9)), (Some((0, 0)), Some((1, 1)), None));
    assert_eq!(run.next_change(0, rules), Some(300));
    let play = |run: &mut Run, game: u8, end: u64| {
        run.ready(1, 0, end - 140).unwrap();
        assert_eq!(run.ready(1, 1, end - 140), Ok(Step::Start(game)));
        run.game_over(1, 0, end, rules).unwrap()
    };
    assert_eq!(play(&mut run, 1, 150), Step::Nothing);

    // Five minutes in, nobody came to set 0: both forfeit it, and one of them goes on by a coin's
    // toss. Neither is out of the tournament.
    assert_eq!(run.tick(299, rules), []);
    let happened = run.tick(300, rules);
    let [Happened::BothForfeit { set: 0, seeds: [1, 4], advances }] = happened[..] else { panic!("{happened:?}") };
    let dropped = if advances == 1 { 4 } else { 1 };
    assert_eq!(run.bracket().results()[0].unwrap().how, How::BothForfeit);
    assert_eq!(run.ended(0), Some(300));
    assert!(run.bracket().disqualified().is_empty());
    check(&run);

    // The other set ends: its winner meets the one who went on, its loser the one who dropped.
    assert!(matches!(play(&mut run, 2, 400), Step::Over(_)));
    let (winners, losers) = (2, 3);
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [winners, losers]);
    assert_eq!([0, 1].map(|slot| run.bracket().player(winners, slot).unwrap()), [advances, 2]);
    assert_eq!([0, 1].map(|slot| run.bracket().player(losers, slot).unwrap()), [dropped, 3]);
    // They are called again, with their own five minutes from this call; 2 and 3 lock in.
    run.ready(winners, 1, 410).unwrap();
    run.ready(losers, 1, 410).unwrap();
    assert_eq!(run.tick(699, rules), []);
    let expected =
        [Happened::Forfeit { set: winners, loser: advances }, Happened::Forfeit { set: losers, loser: dropped }];
    assert_eq!(run.tick(700, rules), expected);
    // The one who dropped has lost twice and is out the ordinary way; the one who went on has one
    // more set, in the losers' bracket, and does not come to that either.
    let last = 4;
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [last]);
    assert_eq!([0, 1].map(|slot| run.bracket().player(last, slot).unwrap()), [3, advances]);
    run.ready(last, 0, 710).unwrap();
    assert_eq!(run.tick(1000, rules), [Happened::Forfeit { set: last, loser: advances }]);
    assert!(run.bracket().disqualified().is_empty());
    let places: Vec<(Seed, u32)> = run.bracket().placements().iter().map(|p| (p.seed, p.place)).collect();
    assert_eq!(places, [(advances, 3), (dropped, 4)]);

    // The grand final is between the two who were there, called at that moment with its length.
    let called: Vec<SetId> = run.live().keys().copied().collect();
    assert_eq!(called.len(), 1);
    assert_eq!(run.bracket().sets()[called[0] as usize].side, Side::GrandFinal);
    assert_eq!([0, 1].map(|slot| run.bracket().player(called[0], slot).unwrap()), [2, 3]);
    assert_eq!(run.watch(called[0], 1000, rules).unwrap().players.map(|p| p.deadline), [Some(1300); 2]);
    assert_eq!(run.live()[&called[0]].best_of(), 5);
}

#[test]
fn a_set_marked_for_the_stream_is_held_when_it_is_called() {
    let rules = staff();
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    let last = run.bracket().sets().iter().find(|s| s.side == Side::Winners && s.round == 2).unwrap().id;
    // Staff mark the winners' final before its players are known.
    assert!(!run.held(last));
    run.hold(last).unwrap();
    assert!(run.held(last));
    check(&run);
    for id in [0, 1] {
        run.report(id, 0, [2, 0], 100, rules).unwrap();
    }
    // Called into the hold: nobody is absent however long the stream takes.
    assert!(run.live()[&last].held());
    run.answer(last, 0, 200).unwrap();
    assert_eq!(run.ready(last, 0, 200), Err(RunError::Live(LiveError::Held)));
    assert_eq!(run.tick(100_000, rules), []);
    assert_eq!(run.watch(last, 100_000, auto()).unwrap().players.map(|p| p.deadline), [None, None]);
    assert_eq!(run.watch(last, 100_000, auto()).unwrap().verdict, None);
    // The losers' set next to it was called normally.
    let other = *run.live().keys().find(|&&id| id != last).unwrap();
    assert!(!run.held(other));

    run.release(last, 100_000).unwrap();
    assert!(!run.held(last));
    assert_eq!(run.watch(last, 100_000, rules).unwrap().players.map(|p| p.deadline), [Some(100_300); 2]);
    // Staff hold a called set, and call one again.
    run.hold(other).unwrap();
    assert!(run.held(other));
    run.release(other, 100_010).unwrap();
    run.call_again(other, 100_200).unwrap();
    assert_eq!(run.watch(other, 100_200, rules).unwrap().players.map(|p| p.deadline), [Some(100_500); 2]);
    // A set with a result cannot be held.
    assert!(run.hold(0).is_err());
    assert_eq!(run.call_again(0, 0), Err(RunError::NotCalled));
    assert!(run.hold(99).is_err());
}

#[test]
fn a_reset_calls_the_set_again() {
    let rules = staff();
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    run.report(0, 0, [2, 1], 100, rules).unwrap();
    run.report(1, 1, [0, 2], 100, rules).unwrap();
    // The winners' final and the losers' set are called; one player of the final has answered.
    let called: Vec<SetId> = run.live().keys().copied().collect();
    assert_eq!(called.len(), 2);
    run.answer(called[0], 0, 150).unwrap();
    // The first set's result was wrong: nothing was played after it yet, so it alone is reset, and
    // the two sets that were called with its players are called off.
    assert_eq!(run.reset(0, false, 200, rules), Ok(vec![0]));
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [0]);
    check(&run);
    assert_eq!(run.watch(0, 200, rules).unwrap().players.map(|p| p.deadline), [Some(500); 2]);
    // Entered again the other way round: the later sets are called again, with the other players.
    run.report(0, 1, [0, 2], 300, rules).unwrap();
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), called);
    assert_eq!(run.bracket().player(called[0], 0), Some(4));
    assert_eq!(run.live()[&called[0]].owed(0), Some(Owed::Answer));

    // Staff enter results only for called sets, and take a player out.
    let grand = run.bracket().sets().iter().find(|s| s.side == Side::GrandFinal).unwrap().id;
    assert_eq!(run.report(grand, 0, [2, 0], 300, rules), Err(RunError::NotCalled));
    assert!(run.report(99, 0, [2, 0], 300, rules).is_err());
    let forfeited = run.disqualify(4, 400, rules).unwrap();
    assert_eq!(forfeited, [called[0]]);
    check(&run);
    run.reinstate(4).unwrap();
}

#[test]
fn a_stored_run_that_does_not_fit_is_refused() {
    let run = Run::start(DOUBLE, 4, 0, staff()).unwrap();
    let mut stored: serde_json::Value = serde_json::to_value(&run).unwrap();
    assert_eq!(stored["version"], 1);
    assert_eq!(stored["live"].as_object().unwrap().len(), 2);
    // A called set is missing.
    stored["live"].as_object_mut().unwrap().remove("1");
    assert!(serde_json::from_value::<Run>(stored.clone()).is_err());
    // Another generation of brackets.
    let mut other = serde_json::to_value(&run).unwrap();
    other["version"] = 2.into();
    assert!(serde_json::from_value::<Run>(other).is_err());
}

#[test]
fn staff_change_a_result_that_was_entered() {
    let rules = staff();
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    // A called set: the result is entered.
    assert_eq!(run.amend(0, 0, [3, 1], false, 100, rules), Ok(vec![]));
    run.report(1, 0, [3, 0], 100, rules).unwrap();
    let called: Vec<SetId> = run.live().keys().copied().collect();
    run.answer(called[0], 0, 150).unwrap();
    // The games were 3-2, not 3-1: the same winner, so nothing else changes, not even the sets
    // being played with its players.
    let before = run.live().clone();
    assert_eq!(run.amend(0, 0, [3, 2], false, 200, rules), Ok(vec![]));
    assert_eq!(run.bracket().results()[0].unwrap().score, [3, 2]);
    assert_eq!(run.live(), &before);
    assert!(run.amend(0, 0, [2, 3], false, 200, rules).is_err());
    check(&run);

    // The other player won it. Nothing was played after it: the set is reset and entered again,
    // and the sets called with its players are called again with the others.
    assert_eq!(run.amend(0, 1, [1, 3], false, 300, rules), Ok(vec![0]));
    assert_eq!(run.bracket().player(called[0], 0), Some(4));
    assert_eq!(run.live()[&called[0]].owed(0), Some(Owed::Answer));
    check(&run);
    // Once a later set was played, that needs saying; a result that cannot be entered resets nothing.
    run.report(called[0], 0, [3, 0], 400, rules).unwrap();
    let played = run.clone();
    assert!(matches!(run.amend(0, 0, [3, 1], false, 500, rules), Err(RunError::Bracket(_))));
    assert!(run.amend(0, 0, [1, 3], true, 500, rules).is_err());
    assert!(run.amend(0, 2, [3, 1], true, 500, rules).is_err());
    assert_eq!(run, played);
    let cleared = run.amend(0, 0, [3, 1], true, 500, rules).unwrap();
    assert_eq!(cleared, [0, called[0]]);
    assert_eq!(run.bracket().player(called[0], 0), Some(1));
    check(&run);

    // The games so far of a set being played, and a player giving one up.
    let id = called[0];
    assert_eq!(run.set_score(id, [2, 1], 600, rules), Ok(Step::Nothing));
    assert_eq!(run.live()[&id].score(), [2, 1]);
    // (each of them a game that was quit)
    let quit = |run: &mut Run, at: u64| {
        run.ready(id, 0, at).unwrap();
        run.ready(id, 1, at).unwrap();
        run.game_void(id, at + 1).unwrap();
    };
    quit(&mut run, 605);
    assert_eq!(run.concede(id, 0, 610, rules), Ok(Step::Nothing));
    quit(&mut run, 612);
    assert!(matches!(run.concede(id, 1, 620, rules), Ok(Step::Over(_))));
    assert_eq!(run.bracket().results()[id as usize].unwrap().score, [3, 2]);
    check(&run);
    assert_eq!(run.set_score(id, [0, 0], 700, rules), Err(RunError::NotCalled));

    // A disqualified player is put back: the sets to come are theirs to play, and the one that
    // was forfeited is reset by staff.
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    assert_eq!(run.disqualify(4, 10, rules), Ok(vec![0]));
    run.reinstate(4).unwrap();
    assert_eq!(run.reset(0, false, 20, rules), Ok(vec![0]));
    assert_eq!(run.seat(4), Some((0, 1)));
    check(&run);
}

#[test]
fn staff_enter_and_correct_a_result_game_by_game() {
    // tournaments-ui.md §7: a finished set whose score staff corrected lost the order of its
    // games, since `report` took only the games each side won.
    let rules = Rules { finals_from: 0, ..staff() };
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    let winners = |run: &Run, id: SetId| run.games(id).map(|games| games.iter().map(|g| g.winner).collect::<Vec<_>>());
    // A called set's result, game by game: kept in order.
    assert_eq!(run.amend_games(0, 0, &[1, 0, 0], false, 100, rules), Ok(vec![]));
    assert_eq!(run.bracket().results()[0].unwrap().score, [2, 1]);
    assert_eq!(winners(&run, 0), Some(vec![1, 0, 0]));
    assert!(run.games(0).unwrap().iter().all(|g| g.by == tournament::GameBy::Staff));
    check(&run);
    // Played in its room, then corrected for the same winner: the games that stay as they were
    // keep what the room knew of them (game 1's stage and characters).
    run.ready(1, 0, 10).unwrap();
    run.ready(1, 1, 10).unwrap();
    let room = |games: Vec<tournament::Game>| tournament::RoomView {
        playing: false,
        waiting: true,
        games,
        ..Default::default()
    };
    let game = |winner: u8, stage: u16| tournament::Game {
        winner,
        stage: Some(stage),
        characters: [vec![1], vec![2]],
        by: tournament::GameBy::Room,
    };
    run.observe(1, &room(vec![]), 20, rules).unwrap();
    run.observe(1, &room(vec![game(0, 0x21)]), 200, rules).unwrap();
    run.observe(1, &room(vec![game(0, 0x21), game(0, 0x02)]), 400, rules).unwrap();
    assert_eq!(run.bracket().results()[1].unwrap().score, [2, 0]);
    assert_eq!(winners(&run, 1), Some(vec![0, 0]));
    // Game 2 was really the other player's (a quit game nobody reported), and game 3 decided it.
    assert_eq!(run.amend_games(1, 0, &[0, 1, 0], false, 500, rules), Ok(vec![]));
    let games = run.games(1).unwrap();
    assert_eq!((games[0].stage, games[0].by), (Some(0x21), tournament::GameBy::Room));
    assert_eq!((games[1].winner, games[1].stage, games[1].by), (1, None, tournament::GameBy::Staff));
    assert_eq!(winners(&run, 1), Some(vec![0, 1, 0]));
    assert_eq!(run.bracket().results()[1].unwrap().score, [2, 1]);
    check(&run);
    // Another winner resets the set (and needs `with_later` once later sets were played).
    let later = run.later(1);
    assert_eq!(run.amend_games(1, 1, &[0, 1, 1], !later.is_empty(), 600, rules).map(|_| ()), Ok(()));
    assert_eq!(winners(&run, 1), Some(vec![0, 1, 1]));
    assert_eq!(run.games(1).unwrap()[0].stage, Some(0x21));
    check(&run);
    // Games that cannot be a set are refused, and change nothing.
    let before = run.clone();
    for bad in [&[0, 0, 1][..], &[0, 0, 0, 1], &[2, 0], &[0, 1]] {
        assert!(run.amend_games(1, 1, bad, true, 700, rules).is_err(), "{bad:?}");
        assert_eq!(run, before);
    }
    // A plain score afterwards drops the games again (their order is not known).
    run.amend(1, 1, [1, 2], true, 800, rules).unwrap();
    assert_eq!(winners(&run, 1), Some(vec![0, 1, 1]), "the same games");
    run.amend(1, 1, [0, 2], true, 800, rules).unwrap();
    assert_eq!(winners(&run, 1), None);
}

#[test]
fn a_reported_game_goes_to_the_bracket_or_to_staff() {
    let rules = Rules { finals_from: 0, ..staff() };
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    // Set 0 is 1-0 by a played game; the next game is quit and each player says they won it.
    run.ready(0, 0, 10).unwrap();
    run.ready(0, 1, 10).unwrap();
    run.game_over(0, 0, 200, rules).unwrap();
    run.ready(0, 0, 210).unwrap();
    run.ready(0, 1, 210).unwrap();
    run.game_void(0, 300).unwrap();
    run.claim(0, 0, 0, 310, rules).unwrap();
    run.claim(0, 1, 1, 320, rules).unwrap();
    assert!(run.watch(0, 320, rules).unwrap().disputed && run.held(0));
    check(&run);
    // Staff say it counts for nobody; then the player in slot 1 agrees that slot 0 won it after
    // all, which ends the set 2-0 and calls the next ones.
    run.dismiss(0, 400).unwrap();
    assert!(!run.held(0));
    assert_eq!(run.claim(0, 0, 0, 410, rules), Ok(Step::Nothing));
    assert!(matches!(run.claim(0, 1, 0, 420, rules), Ok(Step::Over(_))));
    assert_eq!(run.bracket().results()[0].unwrap().score, [2, 0]);
    assert_eq!(run.ended(0), Some(420));
    check(&run);
    // A reset takes the time it ended away with its result.
    run.reset(0, false, 500, rules).unwrap();
    assert_eq!(run.ended(0), None);
    assert_eq!(run.dismiss(2, 500), Err(RunError::NoObjection));

    // Staff forfeit a set for both players: the same toss for the same set and moment.
    let mut a = run.clone();
    let mut b = run.clone();
    let result = a.forfeit_both(0, 600, rules).unwrap();
    assert_eq!((result.how, result.score), (How::BothForfeit, [0, 0]));
    assert_eq!(b.forfeit_both(0, 600, rules), Ok(result));
    assert_eq!(a, b);
    check(&a);
}

#[test]
fn a_result_stands_at_once_and_an_objection_is_for_staff() {
    // 4 entrants, best of 1; two minutes to object, a minute for a report to count.
    let rules = Rules { best_of: 1, finals_from: 0, ..Rules::default() };
    assert_eq!((rules.confirm_seconds, rules.object_seconds), (60, 120));
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    for id in [0, 1] {
        run.ready(id, 0, 10).unwrap();
        run.ready(id, 1, 10).unwrap();
    }
    // A set that ends in its room has its result at once, and the next sets are called then.
    assert!(matches!(run.game_over(0, 0, 100, rules), Ok(Step::Over(_))));
    assert!(matches!(run.game_over(1, 0, 110, rules), Ok(Step::Over(_))));
    assert_eq!((run.ended(0), run.ended(1)), (Some(100), Some(110)));
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(run.later(0), [2, 3]);

    // The loser of set 0 objects within the two minutes: nothing changes, and it is there to see.
    assert_eq!(run.object(0, 2, 150, rules), Err(RunError::Bracket(tournament::BracketError::BadSlot)));
    assert_eq!(run.object(2, 0, 150, rules), Err(RunError::Bracket(tournament::BracketError::NotDone)));
    run.object(0, 1, 150, rules).unwrap();
    assert_eq!(run.objection(0), Some(Objection { slot: 1, at: 150 }));
    // The first objection is the one kept.
    run.object(0, 0, 160, rules).unwrap();
    assert_eq!(run.objection(0), Some(Objection { slot: 1, at: 150 }));
    assert_eq!(run.bracket().results()[0].map(|r| r.winner), Some(0));
    assert_eq!(run.tick(99_999, rules), []);
    check(&run);
    // After the two minutes it is too late.
    assert_eq!(run.object(1, 1, 229, rules), Ok(()));
    assert_eq!(run.dismiss(1, 229), Ok(()));
    assert_eq!(run.object(1, 1, 230, rules), Err(RunError::TooLate));
    assert_eq!(run.objection(1), None);

    // The sets after it go on meanwhile: the winners' final is played.
    run.ready(2, 0, 300).unwrap();
    run.ready(2, 1, 300).unwrap();
    run.game_over(2, 0, 400, rules).unwrap();
    // Staff find the objection right. The winner changes, which would take the winners' final and
    // the losers' set that is being played with it: they have to say so.
    assert_eq!(run.later(0), [2, 3]);
    let played = run.clone();
    assert!(matches!(run.amend(0, 1, [0, 1], false, 500, rules), Err(RunError::Bracket(_))));
    assert_eq!(run, played);
    assert_eq!(run.amend(0, 1, [0, 1], true, 500, rules), Ok(vec![0, 2]));
    // The objection is answered, and the sets are called again with the players as they are now.
    assert_eq!(run.objection(0), None);
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), [2, 3]);
    assert_eq!(run.bracket().player(2, 0), Some(4));
    check(&run);

    // Or staff turn an objection down: the result stands, and nothing else is touched.
    let mut run = played.clone();
    assert_eq!(run.dismiss(0, 500), Ok(()));
    assert_eq!(run.objection(0), None);
    assert_eq!(run.dismiss(0, 500), Err(RunError::NoObjection));
    assert_eq!(run.bracket().results(), played.bracket().results());
    // Correcting only the games of it answers the objection too.
    let mut run = played.clone();
    run.amend(0, 0, [1, 0], false, 500, rules).unwrap();
    assert_eq!(run.objection(0), None);

    // Without a time to object, nobody can.
    let never = Rules { object_seconds: 0, ..rules };
    let mut run = Run::start(DOUBLE, 4, 0, never).unwrap();
    run.report(0, 0, [1, 0], 100, never).unwrap();
    assert_eq!(run.object(0, 1, 100, never), Err(RunError::TooLate));

    // A reported game nobody answers counts after the minute, and here ends the set.
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    run.ready(0, 0, 10).unwrap();
    run.ready(0, 1, 10).unwrap();
    run.game_void(0, 100).unwrap();
    run.claim(0, 1, 1, 110, rules).unwrap();
    assert_eq!(run.next_change(110, rules), Some(170));
    assert_eq!(run.tick(169, rules), []);
    assert_eq!(run.bracket().results()[0], None);
    assert_eq!(run.tick(170, rules), []);
    assert_eq!(run.bracket().results()[0].map(|r| (r.winner, r.score)), Some((1, [0, 1])));
    assert_eq!(run.ended(0), Some(170));
    check(&run);
}

#[test]
fn the_set_a_player_plays_next() {
    let rules = staff();
    let mut run = Run::start(DOUBLE, 4, 0, rules).unwrap();
    // Everyone starts in a called set.
    assert_eq!(
        [1, 2, 3, 4].map(|seed| run.bracket().next_set(seed)),
        [Some((0, 0)), Some((1, 0)), Some((1, 1)), Some((0, 1))]
    );
    assert_eq!(run.bracket().next_set(9), None);
    run.report(0, 0, [2, 0], 100, rules).unwrap();
    // Seed 1 waits in the winners' final for set 1's winner, seed 4 in the losers' bracket for its loser.
    assert_eq!((run.bracket().next_set(1), run.bracket().next_set(4)), (Some((2, 0)), Some((3, 0))));
    assert_eq!((run.seat(1), run.seat(4)), (None, None));
    assert_eq!(run.bracket().status(2), Ok(tournament::Status::Waiting));
    // Played through with slot 0 winning: the champion and everyone out have no next set, and the
    // second grand final set that is skipped is nobody's.
    for _ in 0..10 {
        let Some(&id) = run.live().keys().next() else { break };
        run.report(id, 0, [2, 0], 200, rules).unwrap();
    }
    assert!(run.bracket().is_complete());
    assert_eq!([1, 2, 3, 4].map(|seed| run.bracket().next_set(seed)), [None; 4]);
}

/// A set's games are kept with its result, and staff open a set again at an earlier score: the
/// crash that lost a game its players agree to play again.
#[test]
fn a_sets_games_and_opening_it_again() {
    use tournament::{Game, GameBy, RoomView};
    let rules = Rules { finals_from: 0, ..Rules::default() };
    let mut run = Run::start(Format::SingleElimination { third_place: false }, 4, 0, rules).unwrap();
    let both = RoomView { here: [true; 2], waiting: true, ..Default::default() };
    let first = Game { winner: 0, stage: Some(0x21), characters: [vec![7], vec![12]], by: GameBy::Room };
    // Set 0 is played in its room: 1-0, then player 2 crashes in game 2 and the room counts it.
    run.observe(0, &both, 10, rules).unwrap();
    run.observe(0, &RoomView { games: vec![first.clone()], ..both.clone() }, 100, rules).unwrap();
    assert_eq!(run.games(0), Some(&[first.clone()][..]));
    let crash = Game::won(0, GameBy::Room);
    let over = run.observe(0, &RoomView { games: vec![first.clone(), crash.clone()], ..both.clone() }, 200, rules);
    assert!(matches!(over, Ok(Step::Over(result)) if result.score == [2, 0]));
    assert_eq!(run.games(0), Some(&[first.clone(), crash][..]));
    assert_eq!(run.games(1), Some(&[][..]), "called, nothing played");
    assert_eq!(run.games(2), None);
    // A score that is no set, or more than was played, opens nothing.
    let before = run.clone();
    assert!(run.reopen(0, [2, 2], false, 250, rules).is_err());
    assert_eq!(run, before);
    // Opened again at 1-0: called, game 1 as it was played, and its winner is the last winner.
    assert_eq!(run.reopen(0, [1, 0], false, 300, rules), Ok(vec![0]));
    let live = &run.live()[&0];
    assert_eq!((live.score(), live.last_winner(), live.won_on()), ([1, 0], Some(0), [Some(0x21), None]));
    assert_eq!((run.games(0), run.bracket().results()[0]), (Some(&[first.clone()][..]), None));
    // Its room has counted two games already: they are not counted again, and the next is.
    let room = RoomView { games: vec![first.clone(), Game::won(0, GameBy::Room)], ..both.clone() };
    run.observe(0, &room, 310, rules).unwrap();
    assert_eq!(run.live()[&0].score(), [1, 0]);
    let mut games = room.games.clone();
    games.push(Game::won(1, GameBy::Room));
    run.observe(0, &RoomView { games, ..both.clone() }, 400, rules).unwrap();
    assert_eq!(run.live()[&0].score(), [1, 1]);
    // Staff enter a result with only its score: the set has no games in order.
    run.amend(0, 1, [1, 2], false, 500, rules).unwrap();
    assert_eq!(run.games(0), None);
    // Once the final is played with its winner, opening it again takes the final with it.
    run.amend(1, 0, [2, 0], false, 510, rules).unwrap();
    run.amend(2, 0, [2, 1], false, 520, rules).unwrap();
    assert!(run.reopen(0, [1, 1], false, 600, rules).is_err());
    assert_eq!(run.reopen(0, [1, 1], true, 600, rules), Ok(vec![0, 2]));
    assert_eq!((run.live()[&0].score(), run.live()[&0].last_winner()), ([1, 1], None));
}

/// An event nothing counts (Other Games): any odd length, sets ended by a player's report, and
/// the other player's objection for staff.
#[test]
fn an_event_reported_by_its_players() {
    let rules = Rules { best_of: 1, finals_best_of: 9, finals_from: 2, manual: true, ..Rules::default() };
    let mut run = Run::start(Format::SingleElimination { third_place: false }, 4, 0, rules).unwrap();
    assert!(run.live().values().all(|set| set.manual()));
    // Reported once its players have been in its room together, not before.
    let both = tournament::RoomView { here: [true; 2], waiting: true, ..Default::default() };
    assert!(run.report_by(0, 1, [0, 1], 50, rules).is_err());
    run.observe(0, &both, 60, rules).unwrap();
    run.observe(1, &both, 60, rules).unwrap();
    // The semifinals are best of 1: one game to none, said by either player.
    assert_eq!(run.report_by(0, 1, [0, 1], 100, rules).map(|r| r.winner), Ok(1));
    assert!(run.report_by(1, 0, [2, 0], 110, rules).is_err());
    run.report_by(1, 0, [1, 0], 110, rules).unwrap();
    // The final is called, best of 9, and nothing but a whole set ends it.
    let last = &run.live()[&2];
    assert_eq!((last.best_of(), last.manual()), (9, true));
    run.observe(2, &both, 150, rules).unwrap();
    assert!(run.report_by(2, 0, [4, 4], 200, rules).is_err());
    run.report_by(2, 0, [5, 4], 200, rules).unwrap();
    assert!(run.bracket().is_complete());
    // The loser says it was not so: staff are told, and enter what it was.
    run.object(2, 1, 250, rules).unwrap();
    assert!(run.objection(2).is_some());
    run.amend(2, 1, [3, 5], false, 300, rules).unwrap();
    assert_eq!(run.bracket().results()[2].map(|r| (r.winner, r.score)), Some((1, [3, 5])));
    // The same call in an event whose rooms count is refused.
    let counted = Rules::default();
    let mut other = Run::start(Format::SingleElimination { third_place: false }, 2, 0, counted).unwrap();
    assert!(other.report_by(0, 0, [2, 0], 10, counted).is_err());
}
