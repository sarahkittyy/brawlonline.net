//! launcher/src/dolphin/setup_progress.ts
//!
//! How the set-up steps' progress reaches the Play button (Slippi's Dolphin download progress):
//! DOWNLOAD_START when a step starts doing something, DOWNLOAD_PROGRESS with the step's phase,
//! DOWNLOAD_COMPLETE when it ends.

use crate::js::date_now;
use crate::types::{DolphinLaunchType, DolphinSetupPhase};
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// `createProgressThrottle`'s function: call [`ProgressThrottle::send`].
pub struct ProgressThrottle {
    interval_ms: f64,
    now: Box<dyn Fn() -> f64 + Send + Sync>,
    last: HashMap<DolphinLaunchType, (f64, Option<DolphinSetupPhase>)>,
}

/// Decides which progress reports are sent: at most one every `intervalMs` per launch type (a 2 GB
/// step reports thousands of chunks), but always a step's first (0) and last (`current >= total`)
/// value and the first value of a new phase, so the button never misses a label or the end.
/// `now`: the clock in milliseconds (`None`: `Date.now`).
pub fn create_progress_throttle(interval_ms: f64, now: Option<Box<dyn Fn() -> f64 + Send + Sync>>) -> ProgressThrottle {
    ProgressThrottle { interval_ms, now: now.unwrap_or_else(|| Box::new(|| date_now() as f64)), last: HashMap::new() }
}

impl ProgressThrottle {
    /// True when this report is to be sent.
    pub fn send(&mut self, dolphin_type: DolphinLaunchType, current: f64, total: f64, phase: Option<DolphinSetupPhase>) -> bool {
        let t = (self.now)();
        if let Some((at, prev_phase)) = self.last.get(&dolphin_type) {
            if *prev_phase == phase && current > 0.0 && current < total && t - at < self.interval_ms {
                return false;
            }
        }
        self.last.insert(dolphin_type, (t, phase));
        true
    }
}

/// `runWithProgress`'s `events`.
pub struct ProgressEvents {
    pub start: Box<dyn Fn() + Send + Sync>,
    pub progress: Box<dyn Fn(f64, f64) + Send + Sync>,
    pub complete: Box<dyn Fn() + Send + Sync>,
}

/// What a step is given to report its progress with: `(current, total)`.
pub type OnProgress = Arc<dyn Fn(f64, f64) + Send + Sync>;

struct Completes {
    started: Arc<AtomicBool>,
    events: Arc<ProgressEvents>,
}

impl Drop for Completes {
    fn drop(&mut self) {
        // The TypeScript's `finally`: also when the step fails (or is dropped half way).
        if self.started.load(Ordering::SeqCst) {
            (self.events.complete)();
        }
    }
}

/// Runs a step that may report progress. The button shows the step from its first report and is
/// ready again when the step ends, also when it fails. A step with nothing to do (no report)
/// leaves the button alone.
pub async fn run_with_progress<T, F, Fut>(step: F, events: ProgressEvents) -> T
where
    F: FnOnce(OnProgress) -> Fut,
    Fut: Future<Output = T>,
{
    let events = Arc::new(events);
    let started = Arc::new(AtomicBool::new(false));
    let _completes = Completes { started: started.clone(), events: events.clone() };
    let on_progress: OnProgress = Arc::new(move |current, total| {
        if !started.swap(true, Ordering::SeqCst) {
            (events.start)();
        }
        (events.progress)(current, total);
    });
    step(on_progress).await
}
