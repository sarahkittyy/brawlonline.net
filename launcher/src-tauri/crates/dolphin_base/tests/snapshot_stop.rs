//! A launch stops the snapshot makers wherever their look is (SnapshotMakers::stop, SnapshotMakers::hold): also while
//! it sets the games up or reads what went into a snapshot, when no maker runs yet. Such a stop was lost: the look went
//! on, started its hidden game, and the launch waited for it, up to SNAPSHOT_MAKER_TIMEOUT_MS (found with bug report
//! #991).

use ppo_dolphin_base::snapshot_makers::{SnapshotEngine, SnapshotMakers, SnapshotMakersOptions, SnapshotTarget};
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

#[derive(Clone, Copy, PartialEq)]
enum HeldAt {
    Targets,
    Inputs,
}

struct Rig {
    makers: Arc<SnapshotMakers>,
    /// The look has come to where it is held.
    reached: Arc<Semaphore>,
    /// Lets it go on.
    go_on: Arc<Semaphore>,
    made: Arc<AtomicUsize>,
    now: Arc<AtomicI64>,
}

fn rig(held_at: HeldAt) -> Rig {
    let (reached, go_on) = (Arc::new(Semaphore::new(0)), Arc::new(Semaphore::new(0)));
    let (made, now) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicI64::new(0)));
    let hold = {
        let (reached, go_on) = (reached.clone(), go_on.clone());
        move |here: bool| {
            let (reached, go_on) = (reached.clone(), go_on.clone());
            async move {
                if here {
                    reached.add_permits(1);
                    go_on.acquire().await.unwrap().forget();
                }
            }
        }
    };
    let missing = std::env::temp_dir().join(format!("ppo-snapshot-stop-{}-none", std::process::id())).to_string_lossy().into_owned();
    let target = SnapshotTarget {
        engine: SnapshotEngine::Dolphin,
        key: "pplus".into(),
        name: "Project+".into(),
        card: format!("{missing}.raw"),
        boot: format!("{missing}.dol"),
        folder: None,
    };
    let makers = SnapshotMakers::new(SnapshotMakersOptions {
        busy: Box::new(|| false),
        targets: {
            let hold = hold.clone();
            Box::new(move || {
                let (held, target) = (hold(held_at == HeldAt::Targets), target.clone());
                Box::pin(async move {
                    held.await;
                    Ok(vec![target])
                })
            })
        },
        inputs: Box::new(move |_| {
            let held = hold(held_at == HeldAt::Inputs);
            Box::pin(async move {
                held.await;
                Ok(vec!["save".into()])
            })
        }),
        snapshot_path: Box::new({
            let missing = missing.clone();
            move |_| format!("{missing}.sav")
        }),
        make: {
            let made = made.clone();
            Box::new(move |_, _| {
                made.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { Ok(false) })
            })
        },
        record_file: Box::new(move || format!("{missing}.json")),
        parts_file: None,
        input_names: &["Brawl save"],
        log: Box::new(|_| {}),
        interval_ms: Some(3_600_000),
        fingerprint: None,
        idle_ms: Some(1000),
        now: Some({
            let now = now.clone();
            Arc::new(move || now.load(Ordering::SeqCst))
        }),
    });
    Rig { makers: Arc::new(makers), reached, go_on, made, now }
}

/// A look held where it is, then a stop, then the clock past the idle time (a slow set-up) and the look let go on.
async fn stopped_while(held_at: HeldAt) -> usize {
    let rig = rig(held_at);
    rig.now.store(5000, Ordering::SeqCst);
    rig.makers.kick();
    rig.reached.acquire().await.unwrap().forget();
    let makers = rig.makers.clone();
    let launch = tokio::spawn(async move { makers.stop().await });
    tokio::task::yield_now().await;
    rig.now.store(60_000, Ordering::SeqCst);
    rig.go_on.add_permits(1);
    tokio::time::timeout(Duration::from_secs(5), launch).await.expect("the launch goes on").unwrap();
    rig.made.load(Ordering::SeqCst)
}

#[tokio::test]
async fn a_launch_while_the_games_are_set_up_starts_no_maker() {
    assert_eq!(stopped_while(HeldAt::Targets).await, 0);
}

#[tokio::test]
async fn a_launch_while_a_snapshots_inputs_are_read_starts_no_maker() {
    assert_eq!(stopped_while(HeldAt::Inputs).await, 0);
}

#[tokio::test]
async fn without_a_launch_the_maker_runs() {
    let rig = rig(HeldAt::Inputs);
    rig.now.store(5000, Ordering::SeqCst);
    rig.makers.kick();
    rig.reached.acquire().await.unwrap().forget();
    rig.go_on.add_permits(1);
    for _ in 0..200 {
        if rig.made.load(Ordering::SeqCst) == 1 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("no maker ran");
}
