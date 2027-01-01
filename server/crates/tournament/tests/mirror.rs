//! A platform's bracket run here (`docs/design/tournaments.md` §7.1): three real start.gg
//! brackets as its API gave them on 2026-11-19 (one finished, one being played, one not started),
//! with no names and each entrant's id replaced by 1000 + their seed, and a few made by hand.

use std::collections::BTreeMap;

use serde::Deserialize;
use tournament::{
    mirror, Bracket, Feed, Format, MirrorError, PlatformSet, PlatformSlot, Rules, Run, Seed, SetId, Side, Source,
    Status,
};

#[derive(Deserialize)]
struct Fixture {
    seeds: u32,
    /// The platform's round to its best-of, where the platform has one.
    rounds: BTreeMap<String, u8>,
    sets: Vec<PlatformSet>,
    /// (entrant, place) as the platform ranks them.
    standings: Vec<(u64, u32)>,
}

fn fixture(name: &str) -> Fixture {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The fixtures' entrants are 1000 + their seed.
fn entrant(seed: Seed) -> u64 {
    1000 + seed as u64
}

/// Every set of a mirrored bracket whose players are known has the players the platform has in
/// it, slot for slot.
fn same_players(bracket: &Bracket, m: &tournament::Mirror, platform: &[PlatformSet]) -> usize {
    let mut checked = 0;
    for set in bracket.sets() {
        let theirs = platform.iter().find(|p| p.id == m.platform[set.id as usize]).unwrap();
        for slot in 0..2 {
            let platform_slot = if m.flipped[set.id as usize] { 1 - slot } else { slot };
            let ours = bracket.player(set.id, slot).map(entrant);
            assert_eq!(ours, theirs.slots[platform_slot].entrant, "set {} ({}) slot {slot}", set.id, theirs.id);
            checked += ours.is_some() as usize;
        }
    }
    checked
}

#[test]
fn a_finished_bracket_of_48_is_the_platforms() {
    let f = fixture("startgg_finished_48");
    let m = mirror(&f.sets).unwrap();
    // 190 sets with the byes, 94 played. The reset was not needed, and a finished bracket no
    // longer lists it.
    assert_eq!((f.sets.len(), m.sets.len(), m.entrants), (190, 94, f.seeds));
    assert_eq!(m.format, Format::DoubleElimination { grand_final_reset: false });
    // In order: a set's players come from sets before it (the engine checks it too).
    for set in &m.sets {
        for source in set.slots {
            assert!(
                matches!(source, Source::Seed(_))
                    || matches!(source, Source::Winner(a) | Source::Loser(a) if a < set.id)
            );
        }
    }
    let sides = |side: Side| m.sets.iter().filter(|set| set.side == side).count();
    assert_eq!(
        (sides(Side::Winners), sides(Side::Losers), sides(Side::GrandFinal), sides(Side::GrandFinalReset)),
        (47, 46, 1, 0)
    );
    // Every seed from 33 to 48 plays in round 1; the 16 best have a bye and first play in round 2.
    let first: BTreeMap<Seed, u32> = m
        .sets
        .iter()
        .flat_map(|set| {
            set.slots
                .into_iter()
                .filter_map(move |s| if let Source::Seed(seed) = s { Some((seed, set.round)) } else { None })
        })
        .collect();
    assert!((1..=16).all(|seed| first[&seed] == 2) && (17..=48).all(|seed| first[&seed] == 1));

    // Run with the platform's results: every set has the platform's players, the bracket is
    // complete, nothing is called.
    let rules = Rules::default();
    let run = Run::mirror(&m, BTreeMap::new(), 100, rules).unwrap();
    let bracket = run.bracket();
    assert_eq!(same_players(bracket, &m, &f.sets), 2 * 94);
    assert!(bracket.is_complete() && run.live().is_empty());
    // The placings are the platform's standings, all 48 of them.
    let mut ours: Vec<(u64, u32)> = bracket.placements().iter().map(|p| (entrant(p.seed), p.place)).collect();
    let mut theirs = f.standings.clone();
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs);
    assert_eq!(bracket.champion(), Some(1));
    // The sets that were not played out are forfeits here, their loser still placed.
    let forfeits = bracket.results().iter().flatten().filter(|r| r.how == tournament::How::Forfeit).count();
    assert_eq!(forfeits, f.sets.iter().filter(|set| set.forfeit).count());
    assert!(forfeits > 10);

    // Stored and read back, it is the same run with the same given sets.
    let stored = serde_json::to_value(&run).unwrap();
    assert_eq!(stored["sets"].as_array().map(Vec::len), Some(94));
    let back: Run = serde_json::from_value(stored).unwrap();
    assert_eq!(back, run);
}

#[test]
fn a_bracket_being_played_is_followed_from_where_it_is() {
    let f = fixture("startgg_live_11");
    let m = mirror(&f.sets).unwrap();
    assert_eq!((m.entrants, m.format), (11, Format::DoubleElimination { grand_final_reset: true }));
    // Each platform round's best-of, were there any (this event set none): by the rules then.
    assert!(f.rounds.is_empty());
    let rules = Rules { finals_from: 0, ..Rules::default() };
    let mut run = Run::mirror(&m, BTreeMap::new(), 100, rules).unwrap();
    same_players(run.bracket(), &m, &f.sets);
    // What is called here is what can be played there: both players known, no result.
    let ready: Vec<&str> = run.live().keys().map(|&id| m.platform[id as usize].as_str()).collect();
    let mut theirs: Vec<&str> = f
        .sets
        .iter()
        .filter(|set| set.winner.is_none() && set.slots.iter().all(|slot| slot.entrant.is_some()))
        .map(|set| set.id.as_str())
        .collect();
    theirs.sort();
    let mut ours = ready.clone();
    ours.sort();
    assert_eq!(ours, theirs);
    assert_eq!(ours.len(), 1, "the losers' quarter-final being played");
    // Everyone who is out has the platform's place.
    let standing: BTreeMap<u64, u32> = f.standings.iter().copied().collect();
    for placed in run.bracket().placements() {
        assert_eq!(standing[&entrant(placed.seed)], placed.place, "seed {}", placed.seed);
    }
    // Played on here to its end: the sets come up in the order the structure gives, and the
    // losers' side winning the grand final brings the reset.
    for _ in 0..8 {
        let Some((&id, _)) = run.live().iter().next() else { break };
        let side = run.bracket().sets()[id as usize].side;
        // The losers' side (slot 1) takes the first grand final.
        let winner = if side == Side::GrandFinal { 1 } else { 0 };
        let mut score = [0, 0];
        score[winner] = 2;
        run.amend(id, winner, score, false, 200, rules).unwrap();
    }
    assert!(run.bracket().is_complete());
    let reset = m.sets.iter().find(|set| set.side == Side::GrandFinalReset).unwrap().id;
    assert_eq!(run.bracket().status(reset), Ok(Status::Done));
    assert_eq!(run.bracket().placements().len(), 11);
}

#[test]
fn a_bracket_that_has_not_started_has_its_seeds_in_place() {
    let f = fixture("startgg_created_19");
    assert!(f.sets.iter().all(|set| set.id.starts_with("preview_")), "no real ids before the start");
    let m = mirror(&f.sets).unwrap();
    assert_eq!((m.entrants, m.format), (19, Format::DoubleElimination { grand_final_reset: true }));
    // A double elimination of 19 has 2 * 19 - 2 sets and the reset.
    assert_eq!(m.sets.len(), 2 * 19 - 2 + 1);
    assert!(m.results.iter().all(Option::is_none), "the byes the platform marks as done are not sets");
    // Each platform round's own best-of, given per set.
    let lengths: BTreeMap<SetId, u8> = BTreeMap::from([(0, 5)]);
    let rules = Rules::default();
    let run = Run::mirror(&m, lengths, 100, rules).unwrap();
    assert_eq!(run.best_of(0, rules), Ok(5));
    assert_eq!(same_players(run.bracket(), &m, &f.sets), 19);
    // Three sets in round 1 (seeds 14 to 19), called at once; everyone else waits for them or
    // meets in round 2.
    let called: Vec<SetId> = run.live().keys().copied().collect();
    let round_one = m.sets.iter().filter(|set| set.side == Side::Winners && set.round == 1).count();
    assert_eq!(round_one, 3);
    assert!(called.len() >= round_one);
    assert!(Run::mirror(&m, BTreeMap::from([(0, 4)]), 100, rules).is_err(), "a set is not best of 4");
}

/// A test bracket of nine on start.gg (tournament/test-9197), started there and then played
/// to its end by this project's own reports through start.gg's API (2026-11-19): a set reported
/// game by game, one as won and lost only, a disqualification, the losers' side taking the first
/// grand final and the reset played.
#[test]
fn a_bracket_reported_through_the_api_with_its_reset_played() {
    let f = fixture("startgg_reset_9");
    let m = mirror(&f.sets).unwrap();
    assert_eq!((m.entrants, m.format), (9, Format::DoubleElimination { grand_final_reset: true }));
    // 2 * 9 - 2 sets and the reset.
    assert_eq!(m.sets.len(), 17);
    let rules = Rules::default();
    let run = Run::mirror(&m, BTreeMap::new(), 100, rules).unwrap();
    let bracket = run.bracket();
    assert_eq!(same_players(bracket, &m, &f.sets), 2 * 17);
    assert!(bracket.is_complete() && run.live().is_empty());
    // The first grand final went to the losers' side (slot 1 here), 3-0; the reset to the
    // winners' side's player, who is its second slot: the first is the grand final's winner.
    let grand = m.sets.iter().find(|set| set.side == Side::GrandFinal).unwrap().id as usize;
    let reset = m.sets.iter().find(|set| set.side == Side::GrandFinalReset).unwrap().id as usize;
    assert_eq!(bracket.results()[grand].map(|r| (r.winner, r.score)), Some((1, [0, 3])));
    assert_eq!(bracket.status(reset as SetId), Ok(Status::Done));
    assert_eq!(bracket.results()[reset].map(|r| (r.winner, r.score)), Some((1, [0, 3])));
    assert_eq!((bracket.player(reset as SetId, 0), bracket.player(reset as SetId, 1)), (Some(2), Some(1)));
    // The placings are start.gg's standings.
    let mut ours: Vec<(u64, u32)> = bracket.placements().iter().map(|p| (entrant(p.seed), p.place)).collect();
    let mut theirs = f.standings.clone();
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs);
    assert_eq!(bracket.champion(), Some(1));
    // One set was a disqualification: a forfeit here, its loser still in the losers' side.
    let forfeits: Vec<_> = bracket.results().iter().flatten().filter(|r| r.how == tournament::How::Forfeit).collect();
    assert_eq!(forfeits.len(), 1);
    // The set reported as won and lost only has no games on start.gg: one game to none here.
    assert!(bracket
        .results()
        .iter()
        .flatten()
        .all(|r| r.how != tournament::How::Played || r.score[r.winner as usize] > 0));
}

fn slot(feed: Feed) -> PlatformSlot {
    PlatformSlot { feed, score: None, entrant: None }
}

fn set(id: &str, round: i32, a: Feed, b: Feed) -> PlatformSet {
    PlatformSet {
        id: id.into(),
        round,
        slots: [slot(a), slot(b)],
        winner: None,
        forfeit: false,
        winner_place: None,
        loser_place: None,
    }
}

fn of(id: &str, place: u8) -> Feed {
    Feed::Set { set: id.into(), place }
}

#[test]
fn brackets_made_by_hand() {
    // A single elimination of three: 2 against 3, the winner against 1 (who had a bye).
    let three = vec![
        set("bye", 1, Feed::Seed(1), Feed::Nobody),
        set("semi", 1, Feed::Seed(2), Feed::Seed(3)),
        PlatformSet { winner_place: Some(1), loser_place: Some(2), ..set("final", 2, of("bye", 1), of("semi", 1)) },
    ];
    let m = mirror(&three).unwrap();
    assert_eq!((m.format, m.entrants, m.sets.len()), (Format::SingleElimination { third_place: false }, 3, 2));
    assert_eq!(m.platform, vec!["semi", "final"]);
    assert_eq!(m.sets[1].slots, [Source::Seed(1), Source::Winner(0)]);
    assert_eq!((m.sets[1].winner_place, m.sets[1].loser_place, m.sets[0].loser_place), (Some(1), Some(2), None));
    // With a third place set: both semifinals' losers.
    let four = vec![
        set("a", 1, Feed::Seed(1), Feed::Seed(4)),
        set("b", 1, Feed::Seed(2), Feed::Seed(3)),
        set("final", 2, of("a", 1), of("b", 1)),
        set("third", 2, of("a", 2), of("b", 2)),
    ];
    let m = mirror(&four).unwrap();
    assert_eq!(m.format, Format::SingleElimination { third_place: true });
    assert_eq!(
        m.sets.iter().find(|set| set.side == Side::ThirdPlace).map(|set| set.slots),
        Some([Source::Loser(0), Source::Loser(1)])
    );
    // A double elimination of two whose platform lists the grand final's players the other way
    // round: the winners' side is the first slot here all the same, and a result follows it.
    let mut two = vec![
        set("w", 1, Feed::Seed(1), Feed::Seed(2)),
        set("l-bye", -1, of("w", 2), Feed::Nobody),
        set("gf", 2, of("l-bye", 1), of("w", 1)),
        set("reset", 3, of("gf", 2), of("gf", 1)),
    ];
    two[0].winner = Some(11);
    two[0].slots[0].entrant = Some(11);
    two[0].slots[1].entrant = Some(12);
    two[0].slots[0].score = Some(2);
    two[2].winner = Some(12);
    two[2].slots[0].entrant = Some(12);
    two[2].slots[1].entrant = Some(11);
    two[2].slots[0].score = Some(3);
    two[2].slots[1].score = Some(1);
    let m = mirror(&two).unwrap();
    assert_eq!(m.format, Format::DoubleElimination { grand_final_reset: true });
    assert_eq!(m.platform, vec!["w", "gf", "reset"]);
    assert_eq!(m.sets[1].slots, [Source::Winner(0), Source::Loser(0)]);
    assert_eq!((m.flipped.clone(), m.sets[2].slots), (vec![false, true, true], [Source::Winner(1), Source::Loser(1)]));
    // The loser of the first set won the grand final 3-1: slot 1 here, so the reset is on.
    let gf = m.results[1].unwrap();
    assert_eq!((gf.winner, gf.score), (1, [1, 3]));
    let run = Run::mirror(&m, BTreeMap::new(), 0, Rules::default()).unwrap();
    assert_eq!(run.live().keys().copied().collect::<Vec<_>>(), vec![2]);

    // What is not a bracket.
    assert_eq!(mirror(&[]), Err(MirrorError::Empty));
    let lost = vec![set("a", 1, Feed::Seed(1), of("gone", 1))];
    assert_eq!(mirror(&lost), Err(MirrorError::Unknown("a".into(), "gone".into())));
    let circle = vec![set("a", 1, of("b", 1), Feed::Seed(1)), set("b", 1, of("a", 1), Feed::Seed(2))];
    assert_eq!(mirror(&circle), Err(MirrorError::Circle));
    let twice = vec![set("a", 1, Feed::Seed(1), Feed::Seed(2)), set("b", 1, Feed::Seed(1), Feed::Seed(3))];
    assert_eq!(mirror(&twice), Err(MirrorError::Seeds));
    let gap = vec![set("a", 1, Feed::Seed(1), Feed::Seed(3))];
    assert_eq!(mirror(&gap), Err(MirrorError::Seeds));
    let byes_only = vec![set("a", 1, Feed::Seed(1), Feed::Nobody)];
    assert_eq!(mirror(&byes_only), Err(MirrorError::Empty));
    // The engine refuses sets that are no bracket, however they were made.
    let mut sets = mirror(&four).unwrap().sets;
    sets[2].slots[0] = Source::Winner(3);
    assert!(Bracket::with_sets(Format::SingleElimination { third_place: true }, 4, sets).is_err());
}
