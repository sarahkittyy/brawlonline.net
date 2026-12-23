//! The app's own watch of a start (Play, Create room, a room or invite the game is sent to), from the press to the
//! game. The page names a slow start itself (src/renderer/lib/dolphin/start_watch.ts), and hang_watch.rs the slow
//! calls, threads and runtime; none of them could speak for a page that has stopped, a runtime that runs nothing or a
//! call that never reached the app: bug reports #807, #868 and #991 (Play "just loads forever", the launcher restarted
//! after a minute or two) had no line at all of it.
//!
//! While a start runs, the page says so every few seconds ([`StartWatch::told`]). A thread of its own, which needs
//! neither the runtime nor the window thread, looks each second at when the page, the window thread and the runtime
//! last did anything, and writes one line when the page or the runtime has been silent for a while; another when a
//! start is cut short by the launcher closing ([`StartWatch::closing`]), which is how each of those reports ended.

use crate::hang_watch::Log;
use ppo_common::js;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// What the watch asks of the app. Each hands its answer on when it can: a thread that is stuck never does.
pub struct Probes {
    /// Runs the work on the async runtime.
    pub on_runtime: Box<dyn Fn(Answer) + Send + Sync>,
    /// Runs the work on the window thread, with the window's state in words ("shown, focused").
    pub on_window_thread: Box<dyn Fn(TextAnswer) + Send + Sync>,
    /// Has the page run a script, with what it answered (its `document.visibilityState`).
    pub in_page: Box<dyn Fn(TextAnswer) + Send + Sync>,
}

pub type Answer = Box<dyn FnOnce() + Send>;
pub type TextAnswer = Box<dyn FnOnce(String) + Send>;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// How often the thread looks.
    pub look: Duration,
    /// How long the page or the runtime may be silent (the page speaks every 5 s: start_watch.ts BEAT_MS).
    pub silent: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { look: Duration::from_secs(1), silent: Duration::from_secs(15) }
    }
}

struct Start {
    what: String,
    step: String,
    began: Instant,
    page_spoke: Instant,
    told_silent: bool,
}

/// One thing asked again and again: when it last answered, and whether an answer is awaited.
struct Probe {
    answered: Instant,
    waiting: bool,
    text: String,
}

impl Probe {
    fn new(now: Instant) -> Self {
        Self { answered: now, waiting: false, text: String::new() }
    }

    /// (`fresh`: a question asked this short a while ago is no silence yet.)
    fn line(&self, name: &str, fresh: Duration) -> String {
        let text = if self.text.is_empty() { String::new() } else { format!(" ({})", self.text) };
        if self.waiting && self.answered.elapsed() >= fresh {
            format!("{name} has not answered for {}{text}", seconds(self.answered))
        } else {
            format!("{name} answers{text}")
        }
    }
}

struct State {
    start: Option<Start>,
    /// The page's calls without an answer yet.
    calls: BTreeMap<u64, (String, Instant)>,
    next_call: u64,
    probes: [Probe; 3],
    /// The thread runs.
    watching: bool,
}

const RUNTIME: usize = 0;
const WINDOW: usize = 1;
const PAGE: usize = 2;

struct Inner {
    log: Log,
    probes: Probes,
    limits: Limits,
    state: Mutex<State>,
    changed: Condvar,
}

/// The watch: one for the launcher.
#[derive(Clone)]
pub struct StartWatch(Arc<Inner>);

/// A call of the page's while it has no answer (dropped with the answer, or with the call).
pub struct PageCall(Arc<Inner>, u64);

impl Drop for PageCall {
    fn drop(&mut self) {
        self.0.state().calls.remove(&self.1);
    }
}

fn seconds(since: Instant) -> String {
    format!("{} s", js::to_fixed(since.elapsed().as_millis() as f64 / 1000.0, 1))
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|held| held.into_inner())
    }

    fn answered(&self, which: usize, text: String) {
        let mut state = self.state();
        let probe = &mut state.probes[which];
        (probe.answered, probe.waiting, probe.text) = (Instant::now(), false, text);
    }

    /// Asks each probe that has answered the last time.
    fn ask(self: &Arc<Self>) {
        let ready: Vec<usize> = {
            let mut state = self.state();
            (0..3).filter(|&i| !std::mem::replace(&mut state.probes[i].waiting, true)).collect()
        };
        for which in ready {
            let me = self.clone();
            match which {
                RUNTIME => (self.probes.on_runtime)(Box::new(move || me.answered(RUNTIME, String::new()))),
                WINDOW => (self.probes.on_window_thread)(Box::new(move |text| me.answered(WINDOW, text))),
                _ => (self.probes.in_page)(Box::new(move |text| me.answered(PAGE, text))),
            }
        }
    }

    /// Everything known of a start that is not getting on, on one line.
    fn describe(&self, state: &State, start: &Start) -> String {
        let fresh = self.limits.look * 3;
        let mut parts = vec![
            format!("the page last spoke {} ago, at {}", seconds(start.page_spoke), if start.step.is_empty() { "no step" } else { &start.step }),
            state.probes[PAGE].line("a script in the page", fresh),
            state.probes[WINDOW].line("the window thread", fresh),
            state.probes[RUNTIME].line("the runtime", fresh),
        ];
        let calls: Vec<String> = state.calls.values().map(|(name, asked)| format!("{name} {}", seconds(*asked))).collect();
        parts.push(if calls.is_empty() { "no call of the page's waits".to_owned() } else { format!("the page's calls waiting: {}", calls.join(", ")) });
        parts.join("; ")
    }

    /// One look: the line to write, if any.
    fn look(&self) -> Option<String> {
        let mut state = self.state();
        let runtime_silent = state.probes[RUNTIME].waiting && state.probes[RUNTIME].answered.elapsed() >= self.limits.silent;
        let start = state.start.as_ref()?;
        if start.told_silent || !(runtime_silent || start.page_spoke.elapsed() >= self.limits.silent) {
            return None;
        }
        let line = format!("{}: no sign of it getting on after {}: {}", start.what, seconds(start.began), self.describe(&state, start));
        state.start.as_mut()?.told_silent = true;
        Some(line)
    }

    fn run(self: Arc<Self>) {
        loop {
            self.ask();
            if let Some(line) = self.look() {
                (self.log)(&line);
            }
            let state = self.state();
            let (mut state, _) = self
                .changed
                .wait_timeout_while(state, self.limits.look, |s| s.start.is_some())
                .unwrap_or_else(|held| held.into_inner());
            if state.start.is_none() {
                state.watching = false;
                return;
            }
        }
    }
}

impl StartWatch {
    pub fn new(log: Log, probes: Probes, limits: Limits) -> Self {
        let now = Instant::now();
        let state = State {
            start: None,
            calls: BTreeMap::new(),
            next_call: 0,
            probes: [Probe::new(now), Probe::new(now), Probe::new(now)],
            watching: false,
        };
        Self(Arc::new(Inner { log, probes, limits, state: Mutex::new(state), changed: Condvar::new() }))
    }

    /// The page's word on its start: which one, and the step it waits at; `None`: it has ended.
    pub fn told(&self, start: Option<(&str, &str)>) {
        let mut state = self.0.state();
        let now = Instant::now();
        let Some((what, step)) = start else {
            let ended = state.start.take();
            self.0.changed.notify_all();
            drop(state);
            if let Some(start) = ended.filter(|s| s.told_silent) {
                (self.0.log)(&format!("{}: ended after {}", start.what, seconds(start.began)));
            }
            return;
        };
        match &mut state.start {
            Some(start) if start.what == what => (start.page_spoke, start.step) = (now, step.to_owned()),
            other => {
                *other = Some(Start { what: what.to_owned(), step: step.to_owned(), began: now, page_spoke: now, told_silent: false });
                // What was last heard before this start tells nothing of it.
                for probe in &mut state.probes {
                    if !probe.waiting {
                        probe.answered = now;
                    }
                }
            }
        }
        if !std::mem::replace(&mut state.watching, true) {
            let inner = self.0.clone();
            drop(state);
            if std::thread::Builder::new().name("start-watch".into()).spawn(move || inner.run()).is_err() {
                self.0.state().watching = false;
            }
        }
    }

    /// A call of the page's came in: it is waiting until what this gives is dropped.
    pub fn call(&self, channel: &str) -> PageCall {
        let mut state = self.0.state();
        let id = state.next_call;
        state.next_call += 1;
        state.calls.insert(id, (channel.to_owned(), Instant::now()));
        PageCall(self.0.clone(), id)
    }

    /// The launcher closes: a start still running is cut short.
    pub fn closing(&self) {
        let line = {
            let mut state = self.0.state();
            let Some(start) = state.start.take() else { return };
            self.0.changed.notify_all();
            format!("The launcher closes {} into {}: {}", seconds(start.began), start.what, self.0.describe(&state, &start))
        };
        (self.0.log)(&line);
    }
}
