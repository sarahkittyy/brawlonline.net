//! start_watch.rs: what main.log says of a start whose page, window thread or runtime has stopped.

use ppo_main::start_watch::{Limits, Probes, StartWatch};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Rig {
    watch: StartWatch,
    lines: Arc<Mutex<Vec<String>>>,
    runtime_stuck: Arc<AtomicBool>,
    page_stuck: Arc<AtomicBool>,
}

fn rig() -> Rig {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let (runtime_stuck, page_stuck) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
    let (kept, runtime, page) = (lines.clone(), runtime_stuck.clone(), page_stuck.clone());
    let watch = StartWatch::new(
        Arc::new(move |line: &str| kept.lock().unwrap().push(line.to_owned())),
        Probes {
            // (A stuck one drops the question unanswered.)
            on_runtime: Box::new(move |answer| {
                if !runtime.load(Ordering::SeqCst) {
                    answer()
                }
            }),
            on_window_thread: Box::new(|answer| answer("shown, focused".into())),
            in_page: Box::new(move |answer| {
                if !page.load(Ordering::SeqCst) {
                    answer("\"visible\"".into())
                }
            }),
        },
        Limits { look: Duration::from_millis(10), silent: Duration::from_millis(200) },
    );
    Rig { watch, lines, runtime_stuck, page_stuck }
}

impl Rig {
    fn lines(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }

    /// The page speaks every 20 ms for `ms`.
    fn speaks(&self, ms: u64) {
        for _ in 0..ms / 20 {
            self.watch.told(Some(("Play Unranked", "setGame")));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_start_whose_page_goes_on_speaking_logs_nothing() {
    let rig = rig();
    rig.speaks(500);
    rig.watch.told(None);
    rig.watch.closing();
    assert_eq!(rig.lines(), Vec::<String>::new());
}

#[test]
fn a_page_that_stops_during_a_start_is_named_once_with_what_still_answers() {
    let rig = rig();
    let _call = rig.watch.call("settings_setOnlineGame");
    drop(rig.watch.call("getSettings"));
    rig.speaks(60);
    rig.page_stuck.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(600));
    let lines = rig.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert!(line.starts_with("Play Unranked: no sign of it getting on after 0."), "{line}");
    for part in [
        "at setGame; a script in the page has not answered for 0.",
        "the window thread answers (shown, focused)",
        "the runtime answers",
        "the page's calls waiting: settings_setOnlineGame 0.",
    ] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert!(!line.contains("getSettings"), "{line}");
    // It came back after all.
    rig.watch.told(None);
    let lines = rig.lines();
    assert!(lines[1].starts_with("Play Unranked: ended after 0."), "{lines:?}");
}

#[test]
fn a_runtime_that_runs_nothing_is_named_though_the_page_speaks() {
    let rig = rig();
    rig.runtime_stuck.store(true, Ordering::SeqCst);
    rig.speaks(500);
    let lines = rig.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("the runtime has not answered for 0."), "{}", lines[0]);
}

#[test]
fn a_launcher_closed_during_a_start_says_so() {
    let rig = rig();
    rig.speaks(60);
    rig.watch.closing();
    let lines = rig.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("The launcher closes 0."), "{}", lines[0]);
    assert!(lines[0].contains(" s into Play Unranked: the page last spoke 0."), "{}", lines[0]);
    assert!(lines[0].contains("no call of the page's waits"), "{}", lines[0]);
    // Said once.
    rig.watch.closing();
    assert_eq!(rig.lines().len(), 1);
}
