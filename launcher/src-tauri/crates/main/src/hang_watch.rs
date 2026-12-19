//! What the launcher logs when its window freezes (bug report #602, launcher
//! 0.2.43, Windows 11: a player's window stopped updating a few minutes after each start and they
//! restarted it, and main.log said nothing). The web view tells the app when the page stops
//! answering input and again when it answers; the page's running JavaScript stack is read then,
//! where the web view can give it. A crashed page or GPU process, and the app itself not
//! running its timers, are logged too. Everything goes to main.log at warn, which bug reports send.
//!
//! The app calls [`WindowWatch::unresponsive`] and the others when its web view reports them
//! (README.md, "What the app must feed").

use futures::future::BoxFuture;
use std::future::Future;
use ppo_common::js;
use regex::Regex;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The Chromium feature that lets the app read a frozen page's JavaScript stack.
pub const JS_CALL_STACKS_FEATURE: &str = "DocumentPolicyIncludeJSCallStacksInCrashReports";

/// The header the page's document is served with so its stack can be read.
pub const JS_CALL_STACKS_POLICY: (&str, &str) = ("Document-Policy", "include-js-call-stacks-in-crash-reports");

/// How long the page's stack is waited for: none comes while no script runs (a hang in layout, paint or the GPU).
pub const STACK_WAIT_MS: f64 = 10_000.0;

/// The longest stack line logged.
const STACK_MAX_CHARS: i64 = 4000;

pub type Log = Arc<dyn Fn(&str) + Send + Sync>;
pub type Now = Arc<dyn Fn() -> f64 + Send + Sync>;

/// The window and its page, as the watch reads them.
pub trait WatchedWindow: Send + Sync {
    fn is_visible(&self) -> bool;
    fn is_minimized(&self) -> bool;
    fn is_focused(&self) -> bool;
    /// `webContents.mainFrame?.collectJavaScriptCallStack?.()`: `None` where the web view has no
    /// such call; else the stack (`Ok(None)`: it resolved with nothing; `Err`: it rejected).
    fn collect_javascript_call_stack(&self) -> Option<BoxFuture<'static, Result<Option<String>, ()>>>;
}

/// `{ reason, exitCode, type?, name? }` of `render-process-gone` and `child-process-gone`.
#[derive(Debug, Clone, PartialEq)]
pub struct GoneDetails {
    pub reason: String,
    pub exit_code: f64,
    pub process_type: Option<String>,
    pub name: Option<String>,
}

/// The page process's running JavaScript, "" when none ran within `waitMs`, `None` when it can't be read.
pub async fn page_stack(window: &dyn WatchedWindow, wait_ms: f64) -> Option<String> {
    stack_of(window.collect_javascript_call_stack(), wait_ms).await
}

/// [`page_stack`] of a call already made (made as the event arrives).
async fn stack_of(collect: Option<BoxFuture<'static, Result<Option<String>, ()>>>, wait_ms: f64) -> Option<String> {
    match tokio::time::timeout(js::timeout_duration(wait_ms), collect?).await {
        Err(_) => Some(String::new()),
        // .then((s) => (s ? s : null))
        Ok(Ok(Some(stack))) if !stack.is_empty() => Some(stack),
        Ok(_) => None,
    }
}

fn window_state(win: &dyn WatchedWindow) -> String {
    let mut parts = vec![if win.is_visible() { "shown" } else { "hidden" }];
    if win.is_minimized() {
        parts.push("minimized");
    }
    parts.push(if win.is_focused() { "focused" } else { "not focused" });
    parts.join(", ")
}

/// What [`watch_window`] gives: the page's events, to be called as they happen.
#[derive(Clone)]
pub struct WindowWatch {
    win: Arc<dyn WatchedWindow>,
    log: Log,
    now: Now,
    wait_ms: f64,
    since: Arc<Mutex<Option<f64>>>,
}

impl WindowWatch {
    /// The page stopped answering input ("unresponsive"). Reads its stack in a task of the runtime
    /// this is called in.
    pub fn unresponsive(&self) {
        {
            let mut since = self.since.lock().unwrap();
            if since.is_some() {
                return;
            }
            *since = Some((self.now)());
        }
        (self.log)(&format!("The launcher's page stopped responding (window {})", window_state(self.win.as_ref())));
        let (collect, log, wait_ms) = (self.win.collect_javascript_call_stack(), self.log.clone(), self.wait_ms);
        tokio::spawn(async move {
            match stack_of(collect, wait_ms).await {
                None => log("The launcher's page: its JavaScript stack could not be read"),
                Some(stack) if stack.is_empty() => log(&format!(
                    "The launcher's page: no JavaScript ran in {} s (stuck outside scripts)",
                    js::number_to_string(js::math_round(wait_ms / 1000.0))
                )),
                Some(stack) => {
                    // stack.trim().replace(/\s*\n\s*/g, " | ")
                    static BREAKS: OnceLock<Regex> = OnceLock::new();
                    let breaks = BREAKS.get_or_init(|| {
                        Regex::new(&format!("{s}*\n{s}*", s = crate::js_regex::S)).expect("a pattern")
                    });
                    let text = breaks.replace_all(js::trim(&stack), " | ");
                    log(&format!("The launcher's page is stuck in: {}", js::slice(&text, 0, Some(STACK_MAX_CHARS))));
                }
            }
        });
    }

    /// The page answers again ("responsive").
    pub fn responsive(&self) {
        let Some(since) = self.since.lock().unwrap().take() else { return };
        (self.log)(&format!("The launcher's page responds again after {} s", js::to_fixed(((self.now)() - since) / 1000.0, 1)));
    }

    /// The page's process ended ("render-process-gone"). An `exit_code` of NaN: the web view gives none (WebKitGTK).
    pub fn render_process_gone(&self, details: &GoneDetails) {
        *self.since.lock().unwrap() = None;
        if details.exit_code.is_nan() {
            (self.log)(&format!("The launcher's page process ended: {}", details.reason));
            return;
        }
        (self.log)(&format!(
            "The launcher's page process ended: {}, exit code {}",
            details.reason,
            js::number_to_string(details.exit_code)
        ));
    }
}

/// Logs the window's page freezing (with its stack), answering again, and its process ending.
/// `now`: `Date.now`; `wait_ms`: [`STACK_WAIT_MS`].
pub fn watch_window(win: Arc<dyn WatchedWindow>, log: Log, now: Now, wait_ms: f64) -> WindowWatch {
    WindowWatch { win, log, now, wait_ms, since: Arc::new(Mutex::new(None)) }
}

/// Logs the launcher's other processes (GPU, network, utility) ending, but not as they close
/// normally: the answer is called for each "child-process-gone".
pub fn watch_child_processes(log: Log) -> impl Fn(&GoneDetails) + Send + Sync {
    move |details| {
        if details.reason == "clean-exit" {
            return;
        }
        let process_type = details.process_type.clone().unwrap_or_else(|| "undefined".to_string());
        let what = match details.name.as_deref().filter(|name| !name.is_empty()) {
            Some(name) => format!("{process_type} ({name})"),
            None => process_type,
        };
        log(&format!(
            "The launcher's {what} process ended: {}, exit code {}",
            details.reason,
            js::number_to_string(details.exit_code)
        ));
    }
}

/// [`watch_main_loop`]'s options: `everyMs` (1000), `logOverMs` (3000) and `now` (`Date.now`).
#[derive(Clone)]
pub struct MainLoopOptions {
    pub every_ms: f64,
    pub log_over_ms: f64,
    pub now: Now,
}

impl Default for MainLoopOptions {
    fn default() -> Self {
        Self { every_ms: 1000.0, log_over_ms: 3000.0, now: Arc::new(js::date_now) }
    }
}

/// Stops the watch (`clearInterval`); dropping it does not.
pub struct StopMainLoopWatch(tokio::task::JoinHandle<()>);

impl StopMainLoopWatch {
    pub fn stop(&self) {
        self.0.abort();
    }
}

/// Logs the app not running its timers for `logOverMs` or more (blocked by its own work; the computer sleeping
/// looks the same). Every IPC answer and window event waits for it, so the window freezes meanwhile.
///
/// Here the timer is a task of the runtime this is called in: it is that runtime's being kept
/// from its tasks that is seen.
pub fn watch_main_loop(log: Log, options: MainLoopOptions) -> StopMainLoopWatch {
    let MainLoopOptions { every_ms, log_over_ms, now } = options;
    let mut last = now();
    let every: Duration = js::timeout_duration(every_ms);
    StopMainLoopWatch(tokio::spawn(async move {
        loop {
            tokio::time::sleep(every).await;
            let at = now();
            let late = at - last - every_ms;
            last = at;
            if late >= log_over_ms {
                log(&format!(
                    "The launcher's main process ran nothing for {} s (busy, or the computer slept)",
                    js::to_fixed(late / 1000.0, 1)
                ));
            }
        }
    }))
}

/// [`watch_window_thread`]'s options: how often the window thread is asked (2 s), how late an answer is logged (5 s),
/// and how long an answer is waited for before a line says the thread is still busy (30 s).
#[derive(Clone)]
pub struct WindowThreadOptions {
    pub every_ms: u64,
    pub log_over_ms: u64,
    pub stuck_ms: u64,
}

impl Default for WindowThreadOptions {
    fn default() -> Self {
        Self { every_ms: 2000, log_over_ms: 5000, stuck_ms: 30_000 }
    }
}

/// Runs the work on the app's window thread (Tauri's `run_on_main_thread`); false when it can't (the app is quitting).
pub type PostToWindowThread = Arc<dyn Fn(Box<dyn FnOnce() + Send>) -> bool + Send + Sync>;

/// Logs the app's window thread (its main thread: the windows' event loop) running nothing for `log_over_ms` or more.
/// [`watch_main_loop`] sees only the runtime's tasks, which go on meanwhile; but every call from the page reaches the
/// app through this thread and every event goes to the page through it, so the page waits on all of them while the
/// window still shows, its spinners turning (bug report #807, launcher 0.2.58, Windows 10: Play and Create room stayed
/// on their spinner for minutes, then started at once, and main.log said nothing). A line comes after `stuck_ms`
/// without an answer, and another when the answer comes.
pub fn watch_window_thread(log: Log, post: PostToWindowThread, options: WindowThreadOptions) -> StopMainLoopWatch {
    watch_round_trips(
        log,
        post,
        options,
        "The launcher's window thread has run nothing for {} s: the window and every call from its page wait for it",
        "The launcher's window thread ran nothing for {} s (the window and every call from its page waited; or the computer slept)",
    )
}

/// Logs the runtime's blocking threads (`spawn_blocking`, which every file call and every name lookup of an HTTP
/// request goes through) taking `log_over_ms` or more to start a no-op: they are all held or queued behind others.
/// The runtime's timers and the window thread go on meanwhile, so neither watch above sees it, but every call from
/// the page that touches a file or the network waits (card of 2026-12-19, launcher 0.2.62, Windows 11: after the
/// update, two Play Unranked presses stayed on their spinner at setGame and prepareRoomLaunch, the page's Twitch
/// poll stopped too, the page's log lines still came, and main.log named neither thread; as in bug report #807).
pub fn watch_blocking_pool(log: Log, options: WindowThreadOptions) -> StopMainLoopWatch {
    watch_round_trips(
        log,
        Arc::new(|work| {
            drop(tokio::task::spawn_blocking(work));
            true
        }),
        options,
        "The launcher's blocking threads have started nothing for {} s: every file and network call waits for them",
        "The launcher's blocking threads started nothing for {} s (every file and network call waited; or the computer slept)",
    )
}

/// Posts a no-op with `post` every `every_ms`: logs `stuck` (its `{}` the seconds) when it has not run after
/// `stuck_ms`, and `late` when it ran `log_over_ms` or more after it was posted. Ends when the work is dropped unrun.
fn watch_round_trips(log: Log, post: PostToWindowThread, options: WindowThreadOptions, stuck: &'static str, late: &'static str) -> StopMainLoopWatch {
    let WindowThreadOptions { every_ms, log_over_ms, stuck_ms } = options;
    StopMainLoopWatch(tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(every_ms)).await;
            let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();
            let asked = tokio::time::Instant::now();
            if !post(Box::new(move || {
                let _ = tx.send(());
            })) {
                return;
            }
            let answered = match tokio::time::timeout(Duration::from_millis(stuck_ms), &mut rx).await {
                Ok(answer) => answer.is_ok(),
                Err(_) => {
                    log(&stuck.replace("{}", &js::to_fixed(stuck_ms as f64 / 1000.0, 1)));
                    rx.await.is_ok()
                }
            };
            // The work was dropped unrun: the app is quitting.
            if !answered {
                return;
            }
            let took = asked.elapsed().as_millis() as f64;
            if took >= log_over_ms as f64 {
                log(&late.replace("{}", &js::to_fixed(took / 1000.0, 1)));
            }
        }
    }))
}

/// How long a call from the page may take before main.log names it.
pub const SLOW_CALL_MS: u64 = 20_000;

/// Awaits `call`, the page's call on `channel`: once it has taken `slow_ms`, a line names it, and another when it
/// ends. The page's start_watch.ts names the step of a slow Play; this names the call under it, whatever the page did.
pub async fn watch_call<T>(log: impl Fn(&str), channel: &str, slow_ms: u64, call: impl Future<Output = T>) -> T {
    let asked = tokio::time::Instant::now();
    let mut call = std::pin::pin!(call);
    match tokio::time::timeout(Duration::from_millis(slow_ms), &mut call).await {
        Ok(answer) => answer,
        Err(_) => {
            log(&format!("The page's call {channel} has no answer after {} s", js::to_fixed(slow_ms as f64 / 1000.0, 1)));
            let answer = call.await;
            log(&format!("The page's call {channel} answered after {} s", js::to_fixed(asked.elapsed().as_millis() as f64 / 1000.0, 1)));
            answer
        }
    }
}
