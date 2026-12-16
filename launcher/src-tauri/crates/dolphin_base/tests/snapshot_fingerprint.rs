//! The makers' fingerprint (SnapshotMakersOptions::fingerprint): a look whose fingerprint, targets' files and record
//! are as the last whole look that left nothing to do sets nothing up again (board card, 2026-12-15). Without a
//! fingerprint every look is whole.

use ppo_dolphin_base::node_path;
use ppo_dolphin_base::snapshot_makers::{
    snapshot_key_file, SnapshotEngine, SnapshotMakers, SnapshotMakersOptions, SnapshotTarget, SNAPSHOT_FULL_CHECK_MS, SNAPSHOT_REMAKE_MS,
};
use std::sync::{Arc, Mutex};

/// A folder of the system's temp folder, removed at the end.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ppo-snapshot-fingerprint-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn str(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct State {
    /// None: the fingerprint can't be trusted now.
    fingerprint: Option<String>,
    inputs: String,
    ok: bool,
    busy: bool,
    now: i64,
    /// How many looks set the games up (`targets`).
    setups: usize,
    made: usize,
}

type Shared = Arc<Mutex<State>>;

struct Rig {
    _dir: Scratch,
    card: String,
    sav: String,
    state: Shared,
    makers: SnapshotMakers,
}

fn rig(name: &str, with_fingerprint: bool) -> Rig {
    let dir = Scratch::new(name);
    let card = node_path::join(&[&dir.str(), "sd.raw"]);
    let boot = node_path::join(&[&dir.str(), "boot.dol"]);
    std::fs::write(&card, "card").unwrap();
    std::fs::write(&boot, "boot").unwrap();
    let target = SnapshotTarget {
        engine: SnapshotEngine::Dolphin,
        key: "Cobalt:ee8a6422b0cd2077861a51574b09e742".into(),
        name: "Cobalt X".into(),
        card: card.clone(),
        boot,
        folder: None,
    };
    let sav_of = {
        let dir = dir.str();
        move |t: &SnapshotTarget| node_path::join(&[&dir, "snap", t.engine.as_str(), &format!("{}.sav", snapshot_key_file(&t.key))])
    };
    let sav = sav_of(&target);
    let state: Shared = Arc::new(Mutex::new(State { fingerprint: Some("f1".into()), inputs: "save 1".into(), ok: true, ..Default::default() }));
    let makers = SnapshotMakers::new(SnapshotMakersOptions {
        busy: {
            let state = state.clone();
            Box::new(move || state.lock().unwrap().busy)
        },
        targets: {
            let state = state.clone();
            Box::new(move || {
                state.lock().unwrap().setups += 1;
                let target = target.clone();
                Box::pin(async move { Ok(vec![target]) })
            })
        },
        inputs: {
            let state = state.clone();
            Box::new(move |_| {
                let inputs = state.lock().unwrap().inputs.clone();
                Box::pin(async move { Ok(vec![inputs]) })
            })
        },
        snapshot_path: Box::new(sav_of.clone()),
        make: {
            let state = state.clone();
            Box::new(move |t, _| {
                let (state, sav) = (state.clone(), sav_of(&t));
                Box::pin(async move {
                    let ok = {
                        let mut state = state.lock().unwrap();
                        state.made += 1;
                        state.ok
                    };
                    if ok {
                        std::fs::create_dir_all(node_path::dirname(&sav)).unwrap();
                        std::fs::write(&sav, "sav").unwrap();
                        std::fs::write(sav.replace(".sav", ".json"), "{}").unwrap();
                    }
                    Ok(ok)
                })
            })
        },
        record_file: {
            let dir = dir.str();
            Box::new(move || node_path::join(&[&dir, "snap", "made.json"]))
        },
        parts_file: None,
        input_names: &[],
        log: Box::new(|_| {}),
        interval_ms: None,
        fingerprint: with_fingerprint.then(|| {
            let state = state.clone();
            Box::new(move || {
                let fingerprint = state.lock().unwrap().fingerprint.clone();
                Box::pin(async move { fingerprint }) as futures::future::BoxFuture<'static, Option<String>>
            }) as Box<dyn Fn() -> futures::future::BoxFuture<'static, Option<String>> + Send + Sync>
        }),
        idle_ms: Some(0),
        now: Some({
            let state = state.clone();
            Arc::new(move || state.lock().unwrap().now)
        }),
    });
    Rig { _dir: dir, card, sav, state, makers }
}

impl Rig {
    /// One look, waited for.
    async fn look(&self) {
        self.makers.kick();
        // (stop() waits for the look; nothing runs a maker that a stop would end here but the tests that hold one.)
        self.makers.stop().await;
    }

    fn setups(&self) -> usize {
        self.state.lock().unwrap().setups
    }

    fn made(&self) -> usize {
        self.state.lock().unwrap().made
    }

    fn set(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
    }
}

/// Settles: the look that makes the snapshot, the one after it (the record and the snapshot are new), then quiet.
async fn settled(name: &str) -> Rig {
    let r = rig(name, true);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (1, 1));
    r.look().await;
    assert_eq!((r.setups(), r.made()), (2, 1), "the look after a snapshot is made is whole once");
    r.look().await;
    r.look().await;
    assert_eq!((r.setups(), r.made()), (2, 1), "nothing changed: no setup");
    r
}

#[tokio::test]
async fn without_a_fingerprint_every_look_sets_the_games_up() {
    let r = rig("none", false);
    for _ in 0..4 {
        r.look().await;
    }
    assert_eq!((r.setups(), r.made()), (4, 1));
}

#[tokio::test]
async fn the_same_fingerprint_sets_nothing_up_again_and_a_new_one_does() {
    let r = settled("changed").await;
    // A changed input (the save) shows in the fingerprint: a whole look at once, which waits out the maker's last run
    // (SNAPSHOT_REMAKE_MS, as before), then makes the snapshot again.
    r.set(|s| {
        s.fingerprint = Some("f2".into());
        s.inputs = "save 2".into();
        s.now = 1;
    });
    r.look().await;
    assert_eq!((r.setups(), r.made()), (3, 1));
    r.set(|s| s.now = SNAPSHOT_REMAKE_MS - 1);
    r.look().await;
    assert_eq!(r.setups(), 3, "settled until the maker may run again");
    r.set(|s| s.now = SNAPSHOT_REMAKE_MS);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (4, 2));
}

#[tokio::test]
async fn a_fingerprint_that_cant_be_trusted_makes_every_look_whole() {
    let r = settled("untrusted").await;
    r.set(|s| s.fingerprint = None);
    r.look().await;
    r.look().await;
    assert_eq!((r.setups(), r.made()), (4, 1));
}

#[tokio::test]
async fn a_changed_card_or_a_missing_snapshot_makes_a_whole_look() {
    let r = settled("files").await;
    std::fs::write(&r.card, "card, longer now").unwrap();
    r.set(|s| s.now = 1);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (3, 1), "a changed card: a whole look at once");
    r.set(|s| s.now = SNAPSHOT_REMAKE_MS);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (4, 2), "the card is in the snapshot's stamp: made again");
    r.look().await;
    r.look().await;
    let setups = r.setups();
    std::fs::remove_file(&r.sav).unwrap();
    r.set(|s| s.now = SNAPSHOT_REMAKE_MS + 1);
    r.look().await;
    assert_eq!(r.setups(), setups + 1, "a snapshot gone: a whole look at once");
    r.set(|s| s.now = 2 * SNAPSHOT_REMAKE_MS);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (setups + 2, 3), "and it is made again");
}

#[tokio::test]
async fn a_whole_look_comes_anyway_after_the_full_check_time() {
    let r = settled("timer").await;
    r.set(|s| s.now = SNAPSHOT_FULL_CHECK_MS - 1);
    r.look().await;
    assert_eq!(r.setups(), 2);
    r.set(|s| s.now = SNAPSHOT_FULL_CHECK_MS);
    r.look().await;
    assert_eq!((r.setups(), r.made()), (3, 1));
}

#[tokio::test]
async fn a_maker_that_failed_is_tried_again_when_its_wait_ends_not_before() {
    let r = rig("failed", true);
    r.set(|s| s.ok = false);
    r.look().await;
    r.look().await;
    r.look().await;
    // One whole look: it failed, and nothing changes before the failure's wait or the full check time ends.
    assert_eq!((r.setups(), r.made()), (1, 1));
    let quiet = r.setups();
    r.set(|s| {
        s.ok = true;
        s.now = SNAPSHOT_FULL_CHECK_MS;
    });
    r.look().await;
    // The same stamp waits RETRY_AFTER_FAILURE_MS (an hour) as before: the whole look makes nothing yet.
    assert_eq!((r.setups(), r.made()), (quiet + 1, 1));
}

#[tokio::test]
async fn no_look_while_a_game_runs_then_the_same_as_at_the_start() {
    let r = rig("busy", true);
    r.set(|s| s.busy = true);
    r.look().await;
    assert_eq!(r.setups(), 0, "busy: no look at all");
    r.set(|s| s.busy = false);
    r.look().await;
    r.look().await;
    r.look().await;
    assert_eq!((r.setups(), r.made()), (2, 1));
}
