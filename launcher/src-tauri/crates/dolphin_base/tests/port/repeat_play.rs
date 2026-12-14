//! repeat_play.test.ts

use ppo_dolphin_base::repeat_play::{repeats_start, NetplayStart, SharedStart, STARTING_GRACE_MS};
use std::cell::Cell;
use tokio::sync::oneshot;

// describe("repeatsStart")

#[test]
fn keeps_a_dolphin_play_started_moments_ago_with_or_without_the_game() {
    assert!(repeats_start(Some(&NetplayStart { boots_game: false, at: 1000 }), false, 1200));
    assert!(repeats_start(Some(&NetplayStart { boots_game: true, at: 1000 }), true, 1000 + STARTING_GRACE_MS - 1));
}

#[test]
fn restarts_one_started_long_enough_ago_its_game_was_stopped_or_by_configure() {
    assert!(!repeats_start(Some(&NetplayStart { boots_game: true, at: 1000 }), true, 1000 + STARTING_GRACE_MS));
    assert!(!repeats_start(None, false, 1000));
}

#[test]
fn restarts_one_opened_without_the_game_when_the_new_play_boots_it_and_the_other_way() {
    assert!(!repeats_start(Some(&NetplayStart { boots_game: false, at: 1000 }), true, 1200));
    assert!(!repeats_start(Some(&NetplayStart { boots_game: true, at: 1000 }), false, 1200));
}

// describe("SharedStart")

type Outcome = Result<String, String>;

#[tokio::test]
async fn gives_a_call_while_a_start_with_the_same_key_runs_that_starts_result() {
    let shared: SharedStart<bool, Outcome> = SharedStart::new();
    let starts = Cell::new(0);
    let start = |finish: oneshot::Receiver<Outcome>| {
        let starts = &starts;
        move || {
            starts.set(starts.get() + 1);
            async move { finish.await.unwrap() }
        }
    };
    let joins = Cell::new(0);
    let (finish, finished) = oneshot::channel();
    let (_unused, never) = oneshot::channel();
    let first = shared.run(false, start(finished), None);
    let second = shared.run(false, start(never), Some(&|| joins.set(joins.get() + 1)));
    finish.send(Ok("started".to_string())).unwrap();
    assert_eq!(first.await, Ok("started".to_string()));
    assert_eq!(second.await, Ok("started".to_string()));
    assert_eq!(starts.get(), 1);
    assert_eq!(joins.get(), 1);

    // Once it has finished, the next call starts again.
    let (finish, finished) = oneshot::channel();
    let third = shared.run(false, start(finished), None);
    finish.send(Ok("again".to_string())).unwrap();
    assert_eq!(third.await, Ok("again".to_string()));
    assert_eq!(starts.get(), 2);
}

#[tokio::test]
async fn starts_a_call_with_another_key_on_its_own_and_passes_errors_to_every_caller() {
    let shared: SharedStart<bool, Outcome> = SharedStart::new();
    let (fail, failed) = oneshot::channel::<Outcome>();
    let failing = shared.run(false, || async move { failed.await.unwrap() }, None);
    let joined = shared.run(false, || async { Ok("never".to_string()) }, None);
    let other = shared.run(true, || async { Ok("booted".to_string()) }, None);
    assert_eq!(other.await, Ok("booted".to_string()));
    fail.send(Err("no disc".to_string())).unwrap();
    assert_eq!(failing.await, Err("no disc".to_string()));
    assert_eq!(joined.await, Err("no disc".to_string()));
    assert_eq!(shared.run(false, || async { Ok("next".to_string()) }, None).await, Ok("next".to_string()));
}
