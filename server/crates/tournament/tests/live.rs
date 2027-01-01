//! A set being played, on a made-up clock: every way a player can be missing
//! (`docs/design/tournaments.md` §4.1).

use tournament::{
    Absence, Bracket, Format, How, LiveError, LiveSet, Owed, Phase, SetResult, Status, Step, Verdict, Watch,
};

/// Five minutes for each thing a player owes; staff decide.
const STAFF: Absence = Absence { seconds: 300, forfeits: false };
/// The same five minutes; the absent player forfeits by itself.
const AUTO: Absence = Absence { seconds: 300, forfeits: true };

fn absent(set: &LiveSet, now: u64) -> [bool; 2] {
    set.watch(now, STAFF).players.map(|p| p.absent)
}

fn deadlines(set: &LiveSet, now: u64) -> [Option<u64>; 2] {
    set.watch(now, STAFF).players.map(|p| p.deadline)
}

/// Both players answer and lock in: the game starts.
fn start(set: &mut LiveSet, now: u64) {
    set.answer(0, now).unwrap();
    set.answer(1, now).unwrap();
    assert_eq!(set.ready(0, now), Ok(Step::Nothing));
    assert_eq!(set.ready(1, now), Ok(Step::Start(set.game())));
    assert_eq!(set.phase(), Phase::Playing);
}

#[test]
fn the_defaults() {
    assert_eq!(Absence::default(), STAFF);
    for best_of in [0, 2, 4, 10, 11] {
        assert_eq!(LiveSet::call(best_of, 0, false), Err(LiveError::BestOf));
    }
    for best_of in [1, 3, 5, 7, 9] {
        assert!(LiveSet::call(best_of, 0, false).is_ok());
    }
}

/// Checked in to the tournament and then away from the desk for good, or the launcher is closed:
/// the set is called and one player never presses Play.
#[test]
fn a_player_never_answers() {
    let mut set = LiveSet::call(3, 1000, false).unwrap();
    assert_eq!([set.owed(0), set.owed(1)], [Some(Owed::Answer); 2]);
    assert_eq!(deadlines(&set, 1000), [Some(1300); 2]);

    // Player 0 presses Play after 20 s and locks in: nothing is owed by them any more.
    set.answer(0, 1020).unwrap();
    assert_eq!(set.owed(0), Some(Owed::Ready));
    assert_eq!(deadlines(&set, 1020), [Some(1320), Some(1300)]);
    assert_eq!(set.ready(0, 1050), Ok(Step::Nothing));
    assert_eq!(deadlines(&set, 1050), [None, Some(1300)]);

    assert_eq!(absent(&set, 1299), [false, false]);
    assert_eq!(set.next_change(1299, AUTO), Some(1300));
    assert_eq!(absent(&set, 1300), [false, true]);
    // Staff decide: nothing happens by itself, however long.
    assert_eq!(set.watch(99_999, STAFF).verdict, None);
    assert_eq!(set.next_change(1300, STAFF), None);
    // Or the tournament has absent players forfeit: at the five minutes, since player 0 is there.
    assert_eq!(set.watch(1299, AUTO).verdict, None);
    assert_eq!(set.watch(1300, AUTO).verdict, Some(Verdict::Forfeit(1)));

    let result = set.forfeit(1).unwrap();
    assert_eq!(result, SetResult { winner: 0, score: [0, 0], how: How::Forfeit });
    assert_eq!((set.phase(), set.result()), (Phase::Over, Some(result)));
    assert_eq!(
        set.watch(99_999, AUTO),
        Watch {
            players: set.watch(0, AUTO).players,
            verdict: None,
            cannot_connect: false,
            claims: [None, None],
            disputed: false,
            confirm_by: None,
        }
    );
    assert_eq!(absent(&set, 99_999), [false, false]);
}

/// Neither player comes.
#[test]
fn nobody_comes() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    assert_eq!(absent(&set, 299), [false, false]);
    assert_eq!(absent(&set, 300), [true, true]);
    // Where absent players forfeit, both do, at the same moment as one would.
    assert_eq!(set.watch(299, AUTO).verdict, None);
    assert_eq!(set.next_change(0, AUTO), Some(300));
    assert_eq!(set.watch(300, AUTO).verdict, Some(Verdict::BothForfeit));
    assert_eq!(set.next_change(300, AUTO), None);
    // Where staff decide, nothing happens, and one who turns up late has a new five minutes while
    // the other stays absent.
    assert_eq!(set.watch(99_999, STAFF).verdict, None);
    let mut late = set.clone();
    late.answer(0, 450).unwrap();
    assert_eq!(absent(&late, 450), [false, true]);
    assert_eq!(deadlines(&late, 450), [Some(750), Some(300)]);

    // Both forfeit: the set has a result, and its winner is only who goes on in the bracket.
    let result = set.forfeit_both(1).unwrap();
    assert_eq!(result, SetResult { winner: 1, score: [0, 0], how: How::BothForfeit });
    assert_eq!((set.phase(), set.result()), (Phase::Over, Some(result)));
    assert_eq!(set.forfeit_both(0), Err(LiveError::Over));
}

/// Pressed Play, is in the room, and then walked away without locking in.
#[test]
fn in_the_room_and_gone() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(0, 30).unwrap();
    set.answer(1, 40).unwrap();
    assert_eq!(set.ready(0, 60), Ok(Step::Nothing));
    // Their clock started when they answered, not when the set was called.
    assert_eq!(deadlines(&set, 60), [None, Some(340)]);
    assert_eq!(absent(&set, 339), [false, false]);
    assert_eq!(absent(&set, 340), [false, true]);
    assert_eq!(set.watch(340, AUTO).verdict, Some(Verdict::Forfeit(1)));
}

/// In the room and busy (the coin is put down, the character changes) without locking in: there.
#[test]
fn busy_is_not_absent() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(0, 10).unwrap();
    set.answer(1, 10).unwrap();
    set.ready(0, 20).unwrap();
    for now in (100..2000).step_by(100) {
        set.seen(1, now).unwrap();
        assert_eq!(absent(&set, now + 99), [false, false]);
        assert_eq!(set.watch(now + 99, AUTO).verdict, None);
    }
    // Taking the ready back to change character is being there too.
    set.unready(0, 2000).unwrap();
    assert_eq!(deadlines(&set, 2000), [Some(2300), Some(2200)]);
    // A sign of life does not stand in for pressing Play.
    let mut called = LiveSet::call(3, 0, false).unwrap();
    called.seen(0, 200).unwrap();
    assert_eq!(deadlines(&called, 200), [Some(300); 2]);
}

/// Waiting in the room for the set to go on stream.
#[test]
fn held_for_the_stream() {
    // Called into a hold: no clock runs, however long the stream takes.
    let mut set = LiveSet::call(5, 0, true).unwrap();
    assert!(set.held());
    set.answer(0, 10).unwrap();
    assert_eq!(set.owed(0), Some(Owed::Ready));
    assert_eq!(deadlines(&set, 50_000), [None, None]);
    assert_eq!(set.watch(50_000, AUTO).verdict, None);
    assert_eq!(set.next_change(50_000, AUTO), None);
    // Nothing starts in a hold; locking in only says "here".
    set.answer(1, 20).unwrap();
    assert_eq!(set.ready(0, 30), Err(LiveError::Held));
    assert_eq!(set.ready(1, 30), Err(LiveError::Held));
    assert_eq!(set.phase(), Phase::Setup);

    // Released after half an hour: everyone is asked again from now. Player 0 was here before the
    // hold and has walked away since; player 1 locks in.
    set.release(1800).unwrap();
    assert_eq!(deadlines(&set, 1800), [Some(2100); 2]);
    assert_eq!(set.ready(1, 1820), Ok(Step::Nothing));
    assert_eq!(absent(&set, 2099), [false, false]);
    assert_eq!(absent(&set, 2100), [true, false]);
    assert_eq!(set.watch(2100, AUTO).verdict, Some(Verdict::Forfeit(0)));

    // A player who never answered during the hold owes the answer from the release.
    let mut set = LiveSet::call(5, 0, true).unwrap();
    set.release(1800).unwrap();
    assert_eq!([set.owed(0), set.owed(1)], [Some(Owed::Answer); 2]);
    assert_eq!(deadlines(&set, 1800), [Some(2100); 2]);
}

/// Staff hold a set that was already called (a dispute, or the stream is not free after all).
#[test]
fn a_hold_stops_the_clocks() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(0, 10).unwrap();
    assert_eq!(set.ready(0, 20), Ok(Step::Nothing));
    set.hold().unwrap();
    assert_eq!(deadlines(&set, 10_000), [None, None]);
    // The release takes the ready back: the player locked in before the hold is asked again.
    set.release(10_000).unwrap();
    assert_eq!([set.owed(0), set.owed(1)], [Some(Owed::Ready), Some(Owed::Answer)]);
    assert_eq!(deadlines(&set, 10_000), [Some(10_300); 2]);

    // Held during a game: the game goes on, and the hold is there when it ends.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.hold().unwrap();
    assert_eq!(set.game_over(0, 200), Ok(Step::Nothing));
    assert_eq!((set.phase(), set.held()), (Phase::Setup, true));
    assert_eq!(deadlines(&set, 10_000), [None, None]);
    set.release(10_000).unwrap();
    assert_eq!(deadlines(&set, 10_000), [Some(10_300); 2]);

    // Staff call a set again: the running clocks start over, a ready stays.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(0, 10).unwrap();
    set.ready(0, 20).unwrap();
    set.call_again(280).unwrap();
    assert_eq!(deadlines(&set, 280), [None, Some(580)]);
    assert_eq!(set.owed(0), None);
}

/// When the players were last asked to play it: what a launcher tells them again by.
#[test]
fn when_a_set_was_called() {
    let mut set = LiveSet::call(3, 100, false).unwrap();
    assert_eq!(set.called_at(), 100);
    // The players' own steps are no call, and neither is a clock that runs again.
    set.answer(0, 110).unwrap();
    set.left(0, 120).unwrap();
    set.stop_clock().unwrap();
    set.start_clock(130).unwrap();
    assert_eq!((set.called_at(), deadlines(&set, 130)), (100, [Some(430); 2]));
    set.call_again(140).unwrap();
    assert_eq!(set.called_at(), 140);
    // Twice in a second are two calls.
    set.call_again(140).unwrap();
    assert_eq!(set.called_at(), 141);
    // Held: calling it says nothing; the end of the hold does.
    set.hold().unwrap();
    set.call_again(150).unwrap();
    assert_eq!(set.called_at(), 141);
    set.release(160).unwrap();
    assert_eq!(set.called_at(), 160);
    // A hold that ends while a game is played asks nobody.
    start(&mut set, 170);
    set.hold().unwrap();
    set.release(180).unwrap();
    assert_eq!(set.called_at(), 160);
}

/// Away after game 1.
#[test]
fn gone_after_a_game() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    assert_eq!(set.game_over(1, 400), Ok(Step::Nothing));
    assert_eq!((set.score(), set.game(), set.phase()), ([0, 1], 2, Phase::Setup));
    // Both are asked to lock in for game 2 from the end of game 1.
    assert_eq!([set.owed(0), set.owed(1)], [Some(Owed::Ready); 2]);
    assert_eq!(deadlines(&set, 400), [Some(700); 2]);
    assert_eq!(set.ready(0, 420), Ok(Step::Nothing));
    // Game 1's winner is the one who left.
    assert_eq!(absent(&set, 700), [false, true]);
    assert_eq!(set.watch(700, STAFF).verdict, None);
    assert_eq!(set.watch(700, AUTO).verdict, Some(Verdict::Forfeit(1)));

    // The forfeit keeps the game they won, and the bracket takes it.
    let result = set.forfeit(1).unwrap();
    assert_eq!(result, SetResult { winner: 0, score: [0, 1], how: How::Forfeit });
    let mut bracket = Bracket::new(Format::DoubleElimination { grand_final_reset: true }, 4).unwrap();
    bracket.record(0, result).unwrap();
    assert_eq!(bracket.status(0), Ok(Status::Done));
    assert_eq!((bracket.player(2, 0), bracket.player(3, 0)), (Some(1), Some(4)));
}

/// Away during a game: the game itself deals with it (they lose it, or the time runs out).
#[test]
fn nothing_is_owed_during_a_game() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    assert_eq!([set.owed(0), set.owed(1)], [None, None]);
    assert_eq!(deadlines(&set, 99_999), [None, None]);
    assert_eq!(set.watch(99_999, AUTO).verdict, None);
    assert_eq!(set.next_change(10, AUTO), None);
    assert_eq!(set.ready(0, 20), Err(LiveError::Playing));
    assert_eq!(set.unready(0, 20), Err(LiveError::Playing));
}

/// The connection drops (or the player leaves the room) in the middle of a game.
#[test]
fn a_player_drops_mid_game() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.left(1, 200).unwrap();
    // The room counts the game as their loss.
    assert_eq!(set.game_over(0, 205), Ok(Step::Nothing));
    assert_eq!([set.owed(0), set.owed(1)], [Some(Owed::Ready), Some(Owed::Answer)]);
    // Their time to come back runs from the drop.
    assert_eq!(deadlines(&set, 205), [Some(505), Some(500)]);

    // Back after a minute and a half: the set goes on.
    let mut back = set.clone();
    back.answer(1, 290).unwrap();
    assert_eq!(deadlines(&back, 290), [Some(505), Some(590)]);
    back.ready(0, 300).unwrap();
    assert_eq!(back.ready(1, 310), Ok(Step::Start(2)));

    // Not back: absent five minutes after the drop.
    set.ready(0, 300).unwrap();
    assert_eq!(absent(&set, 499), [false, false]);
    assert_eq!(set.watch(500, AUTO).verdict, Some(Verdict::Forfeit(1)));

    // Back in the room while the game they dropped from is still being counted: nothing is owed
    // until it ends.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.left(1, 200).unwrap();
    set.answer(1, 203).unwrap();
    assert_eq!(set.owed(1), None);
    set.game_over(0, 205).unwrap();
    assert_eq!(deadlines(&set, 205), [Some(505); 2]);
}

/// Leaving the room is not being there: it never buys time.
#[test]
fn leaving_does_not_restart_a_clock() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(1, 10).unwrap();
    assert_eq!(deadlines(&set, 10), [Some(300), Some(310)]);
    set.left(1, 305).unwrap();
    assert_eq!(set.owed(1), Some(Owed::Answer));
    assert_eq!(deadlines(&set, 305), [Some(300), Some(310)]);
    // A player who was locked in and leaves starts owing at that moment.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.ready(1, 10).unwrap();
    set.left(1, 100).unwrap();
    assert_eq!(deadlines(&set, 100), [Some(300), Some(400)]);
}

/// Both are there and the game does not start: their connection to each other fails.
#[test]
fn the_players_cannot_connect() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.start_failed(40).unwrap();
    assert_eq!((set.phase(), set.game()), (Phase::Setup, 1));
    assert_eq!(deadlines(&set, 40), [Some(340); 2]);
    assert!(!set.watch(40, AUTO).cannot_connect);
    set.ready(0, 50).unwrap();
    assert_eq!(set.ready(1, 50), Ok(Step::Start(1)));
    set.start_failed(80).unwrap();
    // Twice: staff are told. Nobody is absent and nobody forfeits for it.
    let watch = set.watch(80, AUTO);
    assert!(watch.cannot_connect);
    assert_eq!((watch.verdict, watch.players.map(|p| p.absent)), (None, [false, false]));
    // A game that does start clears it.
    set.ready(0, 90).unwrap();
    set.ready(1, 90).unwrap();
    set.game_over(0, 300).unwrap();
    assert!(!set.watch(300, AUTO).cannot_connect);
    assert_eq!(set.start_failed(300), Err(LiveError::NotPlaying));
}

/// A game that does not count (quit from the pause screen, a desync) is set up again.
#[test]
fn a_game_that_did_not_count() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.game_void(100).unwrap();
    assert_eq!((set.phase(), set.game(), set.score()), (Phase::Setup, 1, [0, 0]));
    assert_eq!(deadlines(&set, 100), [Some(400); 2]);
    assert_eq!(set.game_void(100), Err(LiveError::NotPlaying));
}

#[test]
fn a_set_is_played() {
    let mut set = LiveSet::call(5, 0, false).unwrap();
    // Locking in counts as the answer.
    assert_eq!(set.ready(0, 5), Ok(Step::Nothing));
    assert_eq!(set.ready(1, 6), Ok(Step::Start(1)));
    assert_eq!(set.game_over(0, 200), Ok(Step::Nothing));
    for (game, winner, now) in [(2, 1, 400), (3, 0, 600)] {
        set.ready(0, now - 100).unwrap();
        assert_eq!(set.ready(1, now - 100), Ok(Step::Start(game)));
        assert_eq!(set.game_over(winner, now), Ok(Step::Nothing));
    }
    set.ready(1, 700).unwrap();
    assert_eq!(set.ready(0, 700), Ok(Step::Start(4)));
    let result = SetResult { winner: 0, score: [3, 1], how: How::Played };
    assert_eq!(set.game_over(0, 900), Ok(Step::Over(result)));
    assert_eq!((set.phase(), set.result()), (Phase::Over, Some(result)));

    // Nothing more happens to a set that is over.
    assert_eq!(set.answer(0, 901), Err(LiveError::Over));
    assert_eq!(set.ready(0, 901), Err(LiveError::Over));
    assert_eq!(set.seen(0, 901), Err(LiveError::Over));
    assert_eq!(set.left(0, 901), Err(LiveError::Over));
    assert_eq!(set.game_over(0, 901), Err(LiveError::Over));
    assert_eq!(set.forfeit(0), Err(LiveError::Over));
    assert_eq!(set.hold(), Err(LiveError::Over));
    assert_eq!(set.release(901), Err(LiveError::Over));
    assert_eq!(set.call_again(901), Err(LiveError::Over));
    assert_eq!(set.answer(2, 0), Err(LiveError::BadSlot));

    let mut bracket = Bracket::new(Format::SingleElimination { third_place: false }, 2).unwrap();
    bracket.record(0, result).unwrap();
    assert_eq!(bracket.champion(), Some(1));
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

#[test]
fn anything_in_any_order() {
    let mut rng = Rng(0x11FE);
    for round in 0..3000 {
        let best_of = [1, 3, 5][rng.below(3) as usize];
        let mut now = rng.below(1000);
        let confirm = [0, 60][rng.below(2) as usize];
        let mut set = LiveSet::call(best_of, now, rng.below(4) == 0).unwrap().with_confirm(confirm);
        for _ in 0..rng.below(60) {
            now += rng.below(200);
            let slot = rng.below(2) as usize;
            // Whatever is refused changes nothing that matters here.
            let _ = match rng.below(17) {
                0 => set.answer(slot, now).map(|_| Step::Nothing),
                1 | 2 => set.ready(slot, now),
                3 => set.unready(slot, now).map(|_| Step::Nothing),
                4 => set.seen(slot, now).map(|_| Step::Nothing),
                5 => set.left(slot, now).map(|_| Step::Nothing),
                6 | 7 => set.game_over(slot, now),
                8 => set.game_void(now).map(|_| Step::Nothing),
                9 => set.start_failed(now).map(|_| Step::Nothing),
                10 => set.hold().map(|_| Step::Nothing),
                11 => set.concede(slot, now),
                13 => set.claim(slot, rng.below(2) as usize, now),
                14 => set.dismiss(now).map(|_| Step::Nothing),
                15 => set.accept(now),
                12 => set.set_score([rng.below(3) as u8, rng.below(3) as u8], now),
                _ => set.release(now).map(|_| Step::Nothing),
            };

            let wins = best_of / 2 + 1;
            assert_eq!(set.phase() == Phase::Over, set.result().is_some(), "round {round}");
            assert_eq!(set.game(), set.score()[0] + set.score()[1] + 1);
            match set.result() {
                Some(result) => assert_eq!(result.score[result.winner as usize], wins),
                None => assert!(set.score().iter().all(|&games| games < wins), "round {round}: {set:?}"),
            }

            for absence in [STAFF, AUTO] {
                let watch = set.watch(now, absence);
                for player in watch.players {
                    assert!(!player.absent || player.deadline.is_some_and(|deadline| deadline <= now));
                    assert!(player.deadline.is_none() || player.owed.is_some());
                }
                // A dispute holds the set.
                assert!(!set.disputed() || set.held());
                let waiting = set.phase() == Phase::Setup && !set.held();
                if !waiting {
                    assert!(watch.players.iter().all(|p| p.deadline.is_none()), "round {round}: {set:?}");
                    assert_eq!(watch.verdict, None);
                }
                // The confirm time is the tournament's: without one nothing counts by itself.
                assert!(confirm > 0 || watch.confirm_by.is_none());
                match watch.verdict {
                    Some(Verdict::Forfeit(loser)) => {
                        assert!(absence.forfeits && watch.players[loser].absent && !watch.players[1 - loser].absent)
                    }
                    Some(Verdict::BothForfeit) => {
                        assert!(absence.forfeits && watch.players.iter().all(|p| p.absent))
                    }
                    Some(Verdict::Accept) => {
                        assert!(set.phase() == Phase::Setup && watch.confirm_by.is_some_and(|at| at <= now))
                    }
                    None => {}
                }
                // Nothing changes by itself before the moment `next_change` names, and something does then.
                let changes =
                    |at: u64| (set.watch(at, absence).players.map(|p| p.absent), set.watch(at, absence).verdict);
                match set.next_change(now, absence) {
                    Some(at) => {
                        assert!(at > now);
                        assert_eq!(changes(at - 1), changes(now), "round {round}: {set:?} at {now}, next {at}");
                        assert_ne!(changes(at), changes(now), "round {round}: {set:?} at {now}, next {at}");
                    }
                    None => assert_eq!(changes(now + 1_000_000), changes(now), "round {round}: {set:?} at {now}"),
                }
            }

            let stored = serde_json::to_string(&set).unwrap();
            assert_eq!(serde_json::from_str::<LiveSet>(&stored).unwrap(), set);
        }
    }
}

/// A game quit from the pause screen does not count, whoever was winning it: hand warmers before
/// the set are quit out of this way. When it was a real game, the player who quit gives it up, or
/// staff set the count.
#[test]
fn a_game_that_was_quit_is_given_up_or_set_by_staff() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    // A hand warmer: started and quit, twice. The score does not move.
    for now in [10, 100] {
        start(&mut set, now);
        set.game_void(now + 60).unwrap();
        assert_eq!((set.score(), set.game()), ([0, 0], 1));
    }
    start(&mut set, 200);
    set.game_over(0, 400).unwrap();
    // Game 2 is quit at the last stock by the player in slot 1: the room counts nothing.
    start(&mut set, 420);
    assert_eq!(set.concede(1, 500), Err(LiveError::Playing));
    // (Nor can game 2 be reported before it was played.)
    set.game_void(600).unwrap();
    assert_eq!((set.score(), set.game()), ([1, 0], 2));

    // They give it up themselves: that was the set.
    let mut given = set.clone();
    let result = SetResult { winner: 0, score: [2, 0], how: How::Played };
    assert_eq!(given.concede(1, 620), Ok(Step::Over(result)));
    // Had the other player given one up, it would be 1-1 and both asked to lock in for game 3.
    let mut other = set.clone();
    other.ready(0, 610).unwrap();
    assert_eq!(other.concede(0, 620), Ok(Step::Nothing));
    assert_eq!((other.score(), other.game()), ([1, 1], 3));
    assert_eq!([other.owed(0), other.owed(1)], [Some(Owed::Ready); 2]);
    assert_eq!(deadlines(&other, 620), [Some(920); 2]);

    // Or staff set the games, whatever the room counted.
    assert_eq!(set.set_score([1, 1], 700), Ok(Step::Nothing));
    assert_eq!((set.score(), set.game()), ([1, 1], 3));
    for bad in [[2, 2], [3, 0], [0, 3]] {
        assert_eq!(set.set_score(bad, 700), Err(LiveError::BadScore));
    }
    // During a game: the game goes on and counts on top.
    start(&mut set, 710);
    assert_eq!(set.set_score([0, 1], 720), Ok(Step::Nothing));
    assert_eq!(set.phase(), Phase::Playing);
    assert_eq!(set.game_over(0, 900), Ok(Step::Nothing));
    assert_eq!(set.score(), [1, 1]);
    // A count that is a whole set ends it.
    let result = SetResult { winner: 1, score: [1, 2], how: How::Played };
    assert_eq!(set.set_score([1, 2], 910), Ok(Step::Over(result)));
    assert_eq!(set.set_score([0, 0], 920), Err(LiveError::Over));
    assert_eq!(set.concede(0, 920), Err(LiveError::Over));
}

/// Both players report a game the room did not count, each for themselves, as on start.gg: when
/// they agree it counts, and when they do not, the set waits for staff.
#[test]
fn players_report_a_game_and_staff_settle_a_disagreement() {
    let quit = |now: u64| {
        let mut set = LiveSet::call(5, 0, false).unwrap();
        start(&mut set, 10);
        set.game_void(now).unwrap();
        set
    };
    let claims = |set: &LiveSet| set.watch(0, STAFF).claims;

    // One says they won it; the other agrees by saying the same: the game counts.
    let mut set = quit(100);
    assert_eq!(set.claim(0, 0, 110), Ok(Step::Nothing));
    assert_eq!((set.score(), claims(&set), set.disputed()), ([0, 0], [Some(0), None], false));
    // Their claim is a sign of life; the set is not held and the game can simply be played.
    assert_eq!(deadlines(&set, 110), [Some(410), Some(400)]);
    assert_eq!(set.claim(1, 0, 120), Ok(Step::Nothing));
    assert_eq!((set.score(), set.game(), claims(&set)), ([1, 0], 2, [None, None]));
    assert_eq!(deadlines(&set, 120), [Some(420); 2]);

    // Nobody answers the claim and they play the game instead: it is dropped.
    let mut set = quit(100);
    set.claim(1, 1, 110).unwrap();
    set.ready(0, 120).unwrap();
    assert_eq!(set.ready(1, 120), Ok(Step::Start(1)));
    assert_eq!(claims(&set), [None, None]);
    assert_eq!(set.claim(0, 0, 130), Err(LiveError::Playing));
    assert_eq!(set.claim(0, 2, 130), Err(LiveError::BadSlot));

    // A game that was not played is not reported, by either word: the first, and the one after a
    // reported one. Nor one whose start failed.
    let mut set = LiveSet::call(5, 0, false).unwrap();
    assert!(!set.reportable());
    assert_eq!(set.claim(0, 0, 5), Err(LiveError::NotPlayed));
    assert_eq!(set.claim(0, 1, 5), Err(LiveError::NotPlayed));
    start(&mut set, 10);
    set.start_failed(12).unwrap();
    assert_eq!(set.claim(0, 0, 13), Err(LiveError::NotPlayed));
    start(&mut set, 20);
    set.game_void(100).unwrap();
    assert!(set.reportable());
    set.claim(0, 1, 110).unwrap();
    assert_eq!((set.score(), set.reportable()), ([0, 1], false));
    assert_eq!(set.claim(0, 1, 120), Err(LiveError::NotPlayed));
    // A report that stands is answered in a new room too (matchmaking crashed), which saw no game.
    start(&mut set, 130);
    set.game_void(140).unwrap();
    set.claim(0, 0, 150).unwrap();
    set.observe(&tournament::RoomView { here: [true; 2], waiting: true, ..Default::default() }, 160).unwrap();
    set.claim(1, 0, 170).unwrap();
    assert_eq!((set.score(), set.reportable()), ([1, 1], false));

    // Each says they won it: a dispute. The set is held, no clock runs, nothing starts.
    let mut set = quit(100);
    set.claim(0, 0, 110).unwrap();
    assert_eq!(set.claim(1, 1, 120), Ok(Step::Nothing));
    assert!(set.disputed() && set.held());
    assert_eq!(set.watch(99_999, AUTO).claims, [Some(0), Some(1)]);
    assert_eq!((deadlines(&set, 99_999), set.watch(99_999, AUTO).verdict), ([None, None], None));
    assert_eq!(set.ready(0, 130), Err(LiveError::Held));
    // Staff decide who won it: the count is set, the set goes on, both are asked again from then.
    let mut decided = set.clone();
    assert_eq!(decided.set_score([0, 1], 5000), Ok(Step::Nothing));
    assert!(!decided.disputed() && !decided.held());
    assert_eq!((decided.score(), claims(&decided)), ([0, 1], [None, None]));
    assert_eq!(deadlines(&decided, 5000), [Some(5300); 2]);
    // Or that it counts for nobody: it is played again.
    let mut again = set.clone();
    assert_eq!(again.dismiss(5000), Ok(()));
    assert!(!again.disputed() && !again.held());
    assert_eq!((again.score(), deadlines(&again, 5000)), ([0, 0], [Some(5300); 2]));
    // Or one of them backs down, which settles it without staff.
    let mut backed = set.clone();
    assert_eq!(backed.claim(1, 0, 200), Ok(Step::Nothing));
    assert!(!backed.disputed() && !backed.held());
    assert_eq!(backed.score(), [1, 0]);

    // A dispute in a set that staff were already holding leaves their hold in place.
    let mut held = quit(100);
    held.hold().unwrap();
    held.claim(0, 0, 110).unwrap();
    held.claim(1, 1, 120).unwrap();
    // A dispute is decided, not released.
    assert_eq!(held.release(150), Err(LiveError::Disputed));
    held.dismiss(200).unwrap();
    assert!(held.held() && !held.disputed());
}

/// The confirm time (a minute): a reported game nobody answers counts by itself.
#[test]
fn a_report_nobody_answers_counts_after_the_confirm_time() {
    let mut set = LiveSet::call(3, 0, false).unwrap().with_confirm(60);
    start(&mut set, 10);
    set.game_void(100).unwrap();
    set.claim(0, 0, 110).unwrap();
    let watch = set.watch(110, STAFF);
    assert_eq!((watch.claims, watch.confirm_by, watch.verdict), ([Some(0), None], Some(170), None));
    assert_eq!(set.next_change(110, STAFF), Some(170));
    assert_eq!(set.watch(169, STAFF).verdict, None);
    // It counts whether or not absent players forfeit: this clock is the players' word, not absence.
    assert_eq!(set.watch(170, STAFF).verdict, Some(Verdict::Accept));
    assert_eq!(set.accept(170), Ok(Step::Nothing));
    assert_eq!((set.score(), set.watch(170, STAFF).claims), ([1, 0], [None, None]));
    assert_eq!(set.accept(171), Err(LiveError::NoClaim));

    // Answered in time by the other saying the same of themselves: a dispute, and no clock.
    let mut set = LiveSet::call(3, 0, false).unwrap().with_confirm(60);
    start(&mut set, 10);
    set.game_void(100).unwrap();
    set.claim(0, 0, 110).unwrap();
    set.claim(1, 1, 150).unwrap();
    let watch = set.watch(99_999, AUTO);
    assert_eq!((watch.disputed, watch.confirm_by, watch.verdict), (true, None, None));
    assert_eq!(set.accept(99_999), Err(LiveError::NoClaim));

    // A hold stops this clock too; the release starts it again.
    let mut set = LiveSet::call(3, 0, false).unwrap().with_confirm(60);
    start(&mut set, 10);
    set.game_void(100).unwrap();
    set.claim(0, 0, 110).unwrap();
    set.hold().unwrap();
    assert_eq!(set.watch(99_999, STAFF).confirm_by, None);
    set.release(1000).unwrap();
    assert_eq!(set.watch(1000, STAFF).confirm_by, Some(1060));

    // The reported game that is the set's last ends it.
    let mut set = LiveSet::call(3, 0, false).unwrap().with_confirm(60);
    start(&mut set, 10);
    set.game_over(1, 100).unwrap();
    start(&mut set, 110);
    set.game_void(200).unwrap();
    set.claim(1, 1, 210).unwrap();
    let result = SetResult { winner: 1, score: [0, 2], how: How::Played };
    assert_eq!(set.accept(270), Ok(Step::Over(result)));

    // Without a confirm time a report waits for its answer for as long as it takes.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    start(&mut set, 10);
    set.game_void(100).unwrap();
    set.claim(0, 0, 110).unwrap();
    assert_eq!((set.watch(99_999, STAFF).confirm_by, set.watch(99_999, STAFF).verdict), (None, None));
}

// ---- the set follows its room (LiveSet::observe)

fn room() -> tournament::RoomView {
    tournament::RoomView { waiting: true, ..Default::default() }
}

/// Games the room counted, by their winners.
fn won(winners: &[u8]) -> Vec<tournament::Game> {
    winners.iter().map(|&winner| tournament::Game::won(winner, tournament::GameBy::Room)).collect()
}

#[test]
fn a_set_follows_its_room() {
    use tournament::RoomView;
    let mut set = LiveSet::call(3, 0, false).unwrap();
    // An empty room changes nothing: both still owe their answer on the clock of the call.
    set.observe(&room(), 100).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 100)), (Some(Owed::Answer), [Some(300), Some(300)]));
    // Player 1 comes in: that is their answer, and they owe being ready from then.
    let mut view = RoomView { here: [true, false], ..room() };
    set.observe(&view, 100).unwrap();
    assert_eq!((set.owed(0), set.owed(1)), (Some(Owed::Ready), Some(Owed::Answer)));
    assert_eq!(deadlines(&set, 100), [Some(400), Some(300)]);
    // Looking again changes nothing, and neither does something they did a moment ago.
    let before = set.clone();
    view.active = [Some(105), None];
    set.observe(&view, 106).unwrap();
    assert_eq!(set, before);
    // Something they did later restarts their clock; locking in ends it.
    view.active = [Some(150), None];
    set.observe(&view, 151).unwrap();
    assert_eq!(deadlines(&set, 151), [Some(450), Some(300)]);
    view.ready = [true, false];
    set.observe(&view, 160).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 160)), (None, [None, Some(300)]));
    // Taking it back owes it again; going out of the room owes the answer again.
    view.ready = [false, false];
    set.observe(&view, 170).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 170)), (Some(Owed::Ready), [Some(470), Some(300)]));
    view.here = [false, false];
    set.observe(&view, 180).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 180)), (Some(Owed::Answer), [Some(470), Some(300)]));
    // Both in and locked in: the room starts the game, and nothing is owed during it.
    let view = RoomView { here: [true; 2], ready: [true; 2], ..room() };
    set.observe(&view, 200).unwrap();
    assert_eq!((set.phase(), set.owed(0), set.owed(1)), (Phase::Setup, None, None));
    let starting = RoomView { here: [true; 2], starting: true, ..Default::default() };
    assert_eq!(set.observe(&starting, 201).unwrap(), Step::Start(1));
    assert_eq!(set.phase(), Phase::Playing);
    // The start fails (they could not connect): both are asked again, and twice says so.
    let back = RoomView { here: [true; 2], ..room() };
    set.observe(&back, 210).unwrap();
    assert_eq!((set.phase(), deadlines(&set, 210)), (Phase::Setup, [Some(510), Some(510)]));
    assert!(!set.watch(210, STAFF).cannot_connect);
    set.observe(&starting, 220).unwrap();
    set.observe(&back, 230).unwrap();
    assert!(set.watch(230, STAFF).cannot_connect);
    // It starts and is played; quit, it did not happen and is not a failed start.
    let playing = RoomView { here: [true; 2], playing: true, ..Default::default() };
    set.observe(&starting, 240).unwrap();
    set.observe(&playing, 245).unwrap();
    set.observe(&back, 300).unwrap();
    assert_eq!((set.phase(), set.score(), set.game()), (Phase::Setup, [0, 0], 1));
    // Played to its end: the room counted it. Its players' games are still connected, and set the
    // next one up between themselves. The room can't tell who of them is waited for: both clocks run, and nobody
    // forfeits by theirs.
    set.observe(&playing, 310).unwrap();
    let counted = RoomView { here: [true; 2], games: won(&[0]), ..Default::default() };
    assert_eq!(set.observe(&counted, 500).unwrap(), Step::Nothing);
    assert_eq!((set.phase(), set.score(), deadlines(&set, 500)), (Phase::Setup, [1, 0], [Some(800), Some(800)]));
    let late = set.watch(800, AUTO);
    assert_eq!((late.players[0].absent, late.players[1].absent, late.verdict), (true, true, None));
    // The same look again counts nothing twice.
    set.observe(&counted, 501).unwrap();
    assert_eq!(set.score(), [1, 0]);
    // Game 2 in the same session, quit in it: it can be reported there. Played again, what was said
    // of it is dropped, and a long game is nobody's absence.
    let playing = RoomView { playing: true, ..counted.clone() };
    assert_eq!(set.observe(&playing, 560).unwrap(), Step::Start(2));
    assert!(!set.reportable());
    let quit = RoomView { quit_stage: Some(0x2E), ..counted.clone() };
    set.observe(&quit, 600).unwrap();
    assert_eq!((set.phase(), set.reportable()), (Phase::Setup, true));
    set.claim(0, 0, 610).unwrap();
    set.observe(&quit, 611).unwrap();
    assert_eq!(set.watch(611, STAFF).claims, [Some(0), None]);
    set.observe(&RoomView { quit_stage: Some(0x2E), ..playing.clone() }, 620).unwrap();
    assert_eq!((set.phase(), set.watch(5000, STAFF).claims), (Phase::Playing, [None, None]));
    set.observe(&quit, 5000).unwrap();
    // Back on the room's character select a clock that runs out counts again.
    set.observe(&RoomView { waiting: true, ready: [true, false], ..quit.clone() }, 5010).unwrap();
    assert_eq!(set.watch(5300, AUTO).verdict, Some(Verdict::Forfeit(1)));
    set.observe(&playing, 5020).unwrap();
    // A game whose start and end both fell between two looks counts all the same and ends the set.
    let done = RoomView { here: [true; 2], games: won(&[0, 0]), ..room() };
    let step = set.observe(&done, 900).unwrap();
    assert!(matches!(step, Step::Over(result) if result.winner == 0 && result.score == [2, 0]));
    assert_eq!(set.observe(&done, 901).unwrap(), Step::Nothing);
}

#[test]
fn a_held_set_and_another_room() {
    use tournament::RoomView;
    // Held: coming in is the answer and nothing runs; out again, still nothing runs.
    let mut set = LiveSet::call(3, 0, true).unwrap();
    let both = RoomView { here: [true; 2], ready: [true; 2], ..room() };
    set.observe(&both, 50).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 50)), (None, [None, None]));
    set.observe(&RoomView { here: [true, false], ready: [true, false], ..room() }, 60).unwrap();
    assert_eq!((set.owed(1), deadlines(&set, 5000)), (Some(Owed::Answer), [None, None]));
    // Released: everyone is asked from then, the one who is out for their answer.
    set.release(6000).unwrap();
    assert_eq!(deadlines(&set, 6000), [Some(6300), Some(6300)]);
    assert_eq!((set.owed(0), set.owed(1)), (Some(Owed::Ready), Some(Owed::Answer)));
    // The room says the first one is still locked in.
    set.observe(&RoomView { here: [true, false], ready: [true, false], ..room() }, 6001).unwrap();
    assert_eq!(deadlines(&set, 6001), [None, Some(6300)]);
    // A game is counted, then matchmaking starts again and the set has a new room, whose count
    // starts over: nothing is counted for that, and the next game it counts is one more.
    let mut set = LiveSet::call(3, 0, false).unwrap();
    assert_eq!((set.room_games(), set.room_code()), (None, None));
    set.observe(&RoomView { here: [true; 2], code: Some("KLMN".into()), ..room() }, 50).unwrap();
    assert_eq!(set.room_code(), Some("KLMN"), "what a room made in its place is asked to be");
    set.observe(&RoomView { here: [true; 2], games: won(&[1]), ..Default::default() }, 100).unwrap();
    assert_eq!((set.score(), set.room_games()), ([0, 1], Some(1)));
    set.observe(&RoomView { here: [true; 2], ..room() }, 200).unwrap();
    assert_eq!(set.score(), [0, 1]);
    set.observe(&RoomView { here: [true; 2], games: won(&[0]), ..Default::default() }, 300).unwrap();
    assert_eq!(set.score(), [1, 1]);
    // A set called again (staff reset it) in a room that has counted games: those were the
    // set before it, not this one's.
    let mut again = LiveSet::call(3, 0, false).unwrap();
    again.observe(&RoomView { here: [true; 2], games: won(&[0, 0, 1]), ..room() }, 400).unwrap();
    assert_eq!((again.score(), again.room_games()), ([0, 0], Some(3)));
    again.observe(&RoomView { here: [true; 2], games: won(&[0, 0, 1, 1]), ..Default::default() }, 500).unwrap();
    assert_eq!(again.score(), [0, 1]);
    // A set that is over is not changed by its room.
    set.forfeit(0).unwrap();
    let over = set.clone();
    set.observe(&RoomView { here: [true; 2], games: won(&[0, 0, 0]), ..room() }, 400).unwrap();
    assert_eq!(set, over);
}

// ---- the games in order: who won the last one decides how the next is struck

#[test]
fn the_order_of_the_games_is_kept_while_it_is_known() {
    use tournament::{Game, GameBy, RoomView};
    let winners = |set: &LiveSet| set.games().iter().map(|game| game.winner).collect::<Vec<_>>();
    let mut set = LiveSet::call(5, 0, false).unwrap();
    assert_eq!((set.last_winner(), set.order_known()), (None, true));
    // Game 1 is played in the room: its winner, stage and characters are the room's.
    let both = RoomView { here: [true; 2], ..room() };
    set.observe(&both, 10).unwrap();
    let first = Game { winner: 1, stage: Some(0x21), characters: [vec![7], vec![12]], by: GameBy::Room };
    set.observe(&RoomView { games: vec![first.clone()], ..both.clone() }, 100).unwrap();
    assert_eq!((set.score(), set.last_winner(), set.won_on()), ([0, 1], Some(1), [None, Some(0x21)]));
    // Game 2 is quit on 0x2E and player 2 gives it to player 1: it is a game of the players', on
    // the stage that was quit.
    let quit = RoomView { games: vec![first.clone()], quit_stage: Some(0x2E), ..both.clone() };
    set.observe(&quit, 200).unwrap();
    set.concede(1, 210).unwrap();
    assert_eq!((set.score(), set.last_winner(), set.won_on()), ([1, 1], Some(0), [Some(0x2E), Some(0x21)]));
    assert_eq!((set.games()[1].by, set.games()[0].clone()), (GameBy::Players, first.clone()));
    // Staff give player 1 another game: one more game, in order.
    set.set_score([2, 1], 300).unwrap();
    assert_eq!((winners(&set), set.games()[2].by, set.order_known()), (vec![1, 0, 0], GameBy::Staff, true));
    // Staff take the last two back: what is known of game 1 stays, and its winner is the last.
    set.set_score([0, 1], 310).unwrap();
    assert_eq!((set.games().to_vec(), set.last_winner()), (vec![first.clone()], Some(1)));
    // A score that does not say how it came about: nobody is known to have won the last game,
    // so the next one is struck from the start.
    set.set_score([2, 2], 320).unwrap();
    assert_eq!(
        (winners(&set), set.last_winner(), set.order_known(), set.won_on()),
        (vec![], None, false, [None, None])
    );
    // Staff say it game by game instead (W L W L, as start.gg takes it).
    assert_eq!(set.set_games(&[0, 2], 330), Err(LiveError::BadSlot));
    assert_eq!(
        set.set_games(&[0, 0, 0, 1], 330),
        Err(LiveError::BadScore),
        "nothing is played after the game that wins it"
    );
    set.set_games(&[1, 0, 1, 0], 330).unwrap();
    assert_eq!((set.score(), set.last_winner(), set.order_known()), ([2, 2], Some(0), true));
    // A game played after a score without its order is known again from there.
    set.set_score([1, 0], 340).unwrap();
    set.set_score([2, 2], 341).unwrap();
    set.observe(&RoomView { games: vec![first.clone(), Game::won(0, GameBy::Room)], ..both.clone() }, 400).unwrap();
    assert_eq!((set.score(), set.last_winner(), set.order_known()), ([3, 2], Some(0), false));
    assert_eq!(set.result().map(|result| result.winner), Some(0));
}

/// Staff stop a set's clocks: nobody is absent however long they take, and games start as usual.
#[test]
fn staff_stop_the_clocks() {
    let mut set = LiveSet::call(3, 0, false).unwrap();
    set.answer(0, 100).unwrap();
    assert_eq!(deadlines(&set, 200), [Some(400), Some(300)]);
    // Four minutes in, with a minute left for player 2, staff stop the clocks.
    set.stop_clock().unwrap();
    assert!(set.clock_stopped());
    assert_eq!((deadlines(&set, 240), absent(&set, 99_999)), ([None, None], [false, false]));
    assert_eq!(set.watch(99_999, AUTO).verdict, None);
    assert_eq!(set.next_change(240, AUTO), None);
    // Unlike a hold, the game starts when both are ready, and the next game's readies are not
    // timed either.
    set.answer(1, 5000).unwrap();
    set.ready(0, 5000).unwrap();
    assert_eq!(set.ready(1, 5001), Ok(Step::Start(1)));
    set.game_over(0, 6000).unwrap();
    assert_eq!((set.owed(0), deadlines(&set, 9000)), (Some(Owed::Ready), [None, None]));
    // Started again: what is owed is owed from then.
    set.start_clock(10_000).unwrap();
    assert!(!set.clock_stopped());
    assert_eq!(deadlines(&set, 10_000), [Some(10_300), Some(10_300)]);
    assert_eq!(absent(&set, 10_300), [true, true]);
    // Starting clocks that run changes nothing; a set that is over has none.
    set.seen(0, 10_100).unwrap();
    set.start_clock(10_200).unwrap();
    assert_eq!(deadlines(&set, 10_200), [Some(10_400), Some(10_300)]);
    set.forfeit(1).unwrap();
    assert_eq!((set.stop_clock(), set.start_clock(1)), (Err(LiveError::Over), Err(LiveError::Over)));
}

/// A set nothing counts the games of (an Other Games event): being in the room is all that is
/// asked, and a player says how it ended.
#[test]
fn a_set_nothing_counts_is_reported_by_a_player() {
    use tournament::RoomView;
    let mut set = LiveSet::call(5, 0, false).unwrap().with_manual(true);
    assert!(set.manual());
    // Nobody reports a set whose players have not met in its room.
    assert_eq!((set.reportable(), set.report_by(0, [3, 0])), (false, Err(LiveError::NotPlayed)));
    // Called: both owe coming to the room, on the clock. One comes: nothing more is owed of them.
    set.observe(&RoomView { here: [true, false], ..room() }, 100).unwrap();
    assert_eq!((set.owed(0), set.owed(1), deadlines(&set, 100)), (None, Some(Owed::Answer), [None, Some(300)]));
    assert_eq!(set.phase(), Phase::Setup);
    // Both in: it is being played, whatever the room shows; no game the room names is counted.
    let both = RoomView { here: [true; 2], games: won(&[0, 0, 0]), ..room() };
    assert_eq!(set.observe(&both, 200).unwrap(), Step::Start(1));
    assert_eq!((set.phase(), set.score(), absent(&set, 99_999)), (Phase::Playing, [0, 0], [false, false]));
    assert_eq!(set.observe(&both, 201).unwrap(), Step::Nothing);
    // One goes: they owe coming back, on a clock from then; the other owes nothing.
    set.observe(&RoomView { here: [true, false], ..room() }, 1000).unwrap();
    assert_eq!((set.phase(), deadlines(&set, 1000)), (Phase::Setup, [None, Some(1300)]));
    assert_eq!(absent(&set, 1300), [false, true]);
    // A score that is no whole set of this length is no report; a whole one is the result at
    // once, in the room or out of it.
    assert_eq!(set.report_by(0, [2, 1]), Err(LiveError::BadScore));
    assert_eq!(set.report_by(0, [3, 3]), Err(LiveError::BadScore));
    assert_eq!(set.report_by(2, [3, 0]), Err(LiveError::BadSlot));
    let result = set.report_by(1, [3, 1]).unwrap();
    assert_eq!((result.winner, result.score, result.how), (0, [3, 1], How::Played));
    assert_eq!((set.phase(), set.report_by(0, [3, 0])), (Phase::Over, Err(LiveError::Over)));
    // A set its room counts takes no such report.
    let mut counted = LiveSet::call(3, 0, false).unwrap();
    assert_eq!(counted.report_by(0, [2, 0]), Err(LiveError::Counted));
}
