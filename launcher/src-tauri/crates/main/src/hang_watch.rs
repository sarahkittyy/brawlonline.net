//! main/hang_watch.ts: what the launcher logs when its window freezes (bug report #602, launcher
//! 0.2.43, Windows 11: a player's window stopped updating a few minutes after each start and they
//! restarted it, and main.log said nothing). The web view tells the app when the page stops
//! answering input and again when it answers; the page's running JavaScript stack is read then,
//! where the web view can give it. A crashed page or GPU process, and the main process itself not
//! running its timers, are logged too. Everything goes to main.log at warn, which bug reports send.
//!
//! Electron's events are calls here: the app calls [`WindowWatch::unresponsive`] and the others
//! when its web view reports them (PORT_NOTES.md, "What the app must feed").

use futures::future::BoxFuture;
use ppo_common::js;
use regex::Regex;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// The Chromium feature that lets the main process read a frozen page's JavaScript stack.
pub const JS_CALL_STACKS_FEATURE: &str = "DocumentPolicyIncludeJSCallStacksInCrashReports";

/// The header the page's document is served with so its stack can be read (app_scheme.ts).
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

/// [`page_stack`] of a call already made (the original makes it as the event arrives).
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

    /// The page's process ended ("render-process-gone").
    pub fn render_process_gone(&self, details: &GoneDetails) {
        *self.since.lock().unwrap() = None;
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

/// Logs the main process not running its timers for `logOverMs` or more (blocked by its own work; the computer sleeping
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
