//! transition_window.ts has no test file of its own: these check the port's logic against what the
//! original's code does, with a stand-in for the app's windows.

use ppo_brawlback::transition_window::*;
use ppo_brawlback::types::{BrawlbackMatch, MatchPhase};
use ppo_brawlback::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Window {
    destroyed: AtomicBool,
    loads: Mutex<Vec<String>>,
}

impl HandOverWindow for Window {
    fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::SeqCst)
    }
    fn load_url(&self, url: String) -> BoxFuture<'_, Result<(), String>> {
        self.loads.lock().unwrap().push(url);
        Box::pin(async { Err("Error: ERR_ABORTED (-3)".to_string()) })
    }
    fn destroy(&self) {
        self.destroyed.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Windows {
    opened: Mutex<Vec<(WindowPlace, Arc<Window>)>>,
    asked: Mutex<Vec<Option<(f64, f64)>>>,
    fail: AtomicBool,
}

impl HandOverWindows for Windows {
    fn work_area_near(&self, point: Option<(f64, f64)>) -> Result<WorkArea, String> {
        self.asked.lock().unwrap().push(point);
        Ok(WorkArea { x: 1920.0, y: 0.0, width: 1280.0, height: 984.0 })
    }
    fn open(&self, place: WindowPlace) -> Result<Arc<dyn HandOverWindow>, String> {
        if self.fail.load(Ordering::SeqCst) {
            return Err("no screen".into());
        }
        let window = Arc::new(Window::default());
        self.opened.lock().unwrap().push((place, window.clone()));
        Ok(window)
    }
}

fn a_match(id: &str, phase: MatchPhase) -> BrawlbackMatch {
    BrawlbackMatch { id: id.into(), opponents: vec!["Två".into()], phase }
}

#[tokio::test]
async fn follows_the_match_to_the_game_in_one_window_whole_on_the_screen() {
    let windows = Arc::new(Windows::default());
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let near = Arc::new(Mutex::new(Some((3190.0, 10.0))));
    let (s, n) = (said.clone(), near.clone());
    let transition = TransitionWindow::new(
        windows.clone(),
        TransitionOptions {
            theme_color: Arc::new(|| None),
            near: Arc::new(move || *n.lock().unwrap()),
            log: Arc::new(move |m: &str| s.lock().unwrap().push(m.to_string())),
        },
    );
    transition.follow(Some(&a_match("m1", MatchPhase::Closing)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    {
        let opened = windows.opened.lock().unwrap();
        assert_eq!(opened.len(), 1);
        // Near the right edge and the top: kept whole inside the work area.
        assert_eq!(opened[0].0, WindowPlace { width: 340, height: 92, x: 1920 + 1280 - 340, y: 0 });
        let loads = opened[0].1.loads.lock().unwrap();
        assert_eq!(loads.len(), 1);
        assert!(loads[0].starts_with("data:text/html;charset=utf-8,%3C"));
        assert!(loads[0].contains("Tv%C3%A5"));
    }
    assert_eq!(*said.lock().unwrap(), vec!["The hand-over window did not load: Error: ERR_ABORTED (-3)".to_string()]);
    // The same text again: nothing; another phase: the page again, in the same window.
    transition.follow(Some(&a_match("m1", MatchPhase::Closing)));
    transition.follow(Some(&a_match("m1", MatchPhase::Connecting)));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(windows.opened.lock().unwrap().len(), 1);
    assert_eq!(windows.opened.lock().unwrap()[0].1.loads.lock().unwrap().len(), 2);
    // Another match: a new window, in the middle of the screen when our game's place is not known.
    *near.lock().unwrap() = None;
    transition.follow(Some(&a_match("m2", MatchPhase::Starting)));
    {
        let opened = windows.opened.lock().unwrap();
        assert_eq!(opened.len(), 2);
        assert!(opened[0].1.is_destroyed());
        assert_eq!(opened[1].0, WindowPlace { width: 340, height: 92, x: 1920 + 640 - 170, y: 492 - 46 });
    }
    assert_eq!(*windows.asked.lock().unwrap(), vec![Some((3190.0, 10.0)), None]);
    // Playing: gone.
    transition.follow(Some(&a_match("m2", MatchPhase::Playing)));
    assert!(windows.opened.lock().unwrap()[1].1.is_destroyed());
    // A window that can't be made: said, and the match goes on.
    windows.fail.store(true, Ordering::SeqCst);
    transition.follow(Some(&a_match("m3", MatchPhase::Closing)));
    assert_eq!(said.lock().unwrap().last().unwrap(), "The hand-over window could not be shown: no screen");
}

#[tokio::test(start_paused = true)]
async fn is_gone_after_ninety_seconds_whatever_happens() {
    let windows = Arc::new(Windows::default());
    let transition = TransitionWindow::new(
        windows.clone(),
        TransitionOptions { theme_color: Arc::new(|| Some("#ff0000".into())), near: Arc::new(|| None), log: Arc::new(|_: &str| {}) },
    );
    transition.follow(Some(&a_match("m1", MatchPhase::Synchronizing)));
    tokio::time::sleep(Duration::from_millis(89_999)).await;
    assert!(!windows.opened.lock().unwrap()[0].1.is_destroyed());
    tokio::time::sleep(Duration::from_millis(2)).await;
    assert!(windows.opened.lock().unwrap()[0].1.is_destroyed());
}
