//! The launcher's log: main.log and the console, in main.log's line format (electron-log 5.4.3's:
//! its file and console transports, as the launcher sets them up), so bug reports read as they
//! always did (people and tools know its lines).
//!
//! ```text
//! [2026-12-13 10:04:05.678] [info]  (accounts)                     Accounts API: https://...
//! [2026-12-13 10:04:05.678] [error]                                Could not ...
//! ```
//!
//! * [`format`]: a line from a log call's arguments ([`Arg`]), as the format's transforms and
//!   Node's `util.format` make it.
//! * [`file`]: the file transport (main.log, main.old.log past 1 MiB, the level filter).
//! * [`console`]: the console transport.
//! * [`renderer`]: the page's log calls (`__ELECTRON_LOG__`).
//! * [`Log`] puts them together as the app's [`ppo_core::log::Sink`]; [`install`] installs it.
//!
//! Other code logs through `ppo_core::Scope` (one text). A call with several arguments
//! (`log.error("Could not ...:", err)`) writes the same line with
//! `LOG.error(format_text(&["Could not ...:".into(), Arg::Error(stack)]))`, or goes to
//! [`Log::log`] directly.
//!
//! What the lines cannot have:
//!
//! * A Rust error has no JavaScript stack: an `Arg::Error` for one is `Error: <message>` (or
//!   `<Name>: <message>`), with no `    at ...` lines under it. So is a page error report that has a
//!   message and no stack. A panic line is `Unhandled Error: <message>` and `    at
//!   <file>:<line>:<column>` of the Rust source.
//! * Every line is padded for the longest scope of the launcher's own ([`MAIN_SCOPE_LABEL_LENGTH`])
//!   from the first line on.
//! * A value that is in the argument list twice cannot be told apart (`Arg::Json` holds no shared
//!   objects); a BigInt argument writes `123n`.
//! * The console colours the time and the scope by level; values are plain. The console is turned
//!   off at its first failed write.
//! * [`inspect`]'s width of a character (for aligning lists of more than 6 items) uses the East
//!   Asian wide ranges of Node's fallback, not ICU's table: rare wide or combining characters could
//!   be aligned otherwise.
//! * A page message whose `date` is a text other than `toISOString`'s form gets the present time.
//!   A page message with a level the log does not know is written as `info` and passes the file's
//!   level filter; a Map or a Set the page logs is `{}` on the console and has its entries in
//!   main.log; in an `ipc` message that is not the page logger's, a `variables` that is a typed
//!   array is not spread by index.
//! * The workspace's `serde_json` has no `float_roundtrip`, so a number read from JSON can be one
//!   step off (`123456789012345680000` reads as the double JavaScript writes as
//!   `123456789012345670000`).

pub mod console;
pub mod file;
pub mod format;
pub mod inspect;
pub mod ipc;
pub mod preload;
pub mod renderer;
pub mod time;

pub use format::{format_text, ipc_rejection_line, Arg};
pub use time::LocalTime;

use ppo_core::log::{Level, Line, Sink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};

/// The longest scope label of the launcher's own (`Scope::new`): `replay_indexing_pool_manager`.
/// main.log pads every scope to the longest one, so every line has
/// this padding (or a longer one, once the page has logged under a longer label).
pub const MAIN_SCOPE_LABEL_LENGTH: usize = 28;

/// The log's levels, most important first.
pub const LEVELS: [&str; 6] = ["error", "warn", "info", "verbose", "debug", "silly"];

/// `logger.compareLevels(passLevel, checkLevel)`: whether a message of `check_level` passes a
/// transport set to `pass_level`. A level the log does not know passes.
pub fn compare_levels(pass_level: &str, check_level: &str) -> bool {
    let pass = LEVELS.iter().position(|l| *l == pass_level);
    let check = LEVELS.iter().position(|l| *l == check_level);
    match (pass, check) {
        (Some(pass), Some(check)) => check <= pass,
        _ => true,
    }
}

/// One message on its way to the transports (`LogMessage`).
#[derive(Debug, Clone)]
pub struct Message {
    /// The level it is written with.
    pub level: String,
    /// `Some("")` and `None` are both the unscoped log.
    pub scope: Option<String>,
    /// `message.date`, in milliseconds since 1970.
    pub date: i64,
    pub data: Vec<Arg>,
    /// What the console transport writes, when that is not `data`: it copies each argument's own
    /// fields before the pass through JSON, so a Map or a Set (the page can send them) is `{}` on
    /// the console while main.log has its entries.
    pub console_data: Option<Vec<Arg>>,
    /// The page's message as it came (the bridge's encoding), when the page sent it; `None` for a
    /// message of this process.
    pub page: Option<serde_json::Value>,
}

impl Message {
    pub fn new(level: impl Into<String>, scope: Option<String>, date: i64, data: Vec<Arg>) -> Self {
        Self { level: level.into(), scope, date, data, console_data: None, page: None }
    }
}

/// How the log is set up at start.
#[derive(Debug, Clone)]
pub struct LogOptions {
    /// main.log's path: [`default_log_file`], or `<userData>/logs/main.log` in test mode
    /// (`log.transports.file.resolvePathFn`).
    pub file: PathBuf,
    /// Whether this process writes the file (false: the console only, and [`Log::file`] is
    /// `None`). Two processes must not append to one main.log: each would rotate it on its own
    /// count of its size.
    pub write_file: bool,
    /// `log.transports.file.level`: "info" in development and test mode, else "warn".
    pub file_level: Level,
    /// Whether the console gets every line.
    pub console: bool,
}

/// main.log's level: test mode logs at info level too, so a test can
/// read the Dolphin command line from main.log.
pub fn file_level(is_development: bool, test_mode_active: bool) -> Level {
    if is_development || test_mode_active {
        Level::Info
    } else {
        Level::Warn
    }
}

/// Where main.log is by default: `<app.getPath("userData")>/logs/main.log`, and on macOS
/// `~/Library/Logs/<app name>/main.log`.
pub fn default_log_file(app: &ppo_core::AppInfo) -> PathBuf {
    match app.platform {
        ppo_core::Platform::Mac => app.paths.home.join("Library/Logs").join(&app.name).join("main.log"),
        _ => app.paths.user_data.join("logs").join("main.log"),
    }
}

/// The launcher's log: the file and the console.
pub struct Log {
    file: Option<file::FileTransport>,
    console: Option<console::ConsoleTransport>,
    /// `scope.maxLabelLength`.
    label_length: AtomicUsize,
    /// The `ipc` transport, when it is on ([`ipc::transport_on`]).
    ipc: RwLock<Option<ipc::Sender>>,
    /// The messages being written now, for [`Log::flush`].
    in_flight: InFlight,
}

/// How many messages are being written (on any thread), and whether the log has ended.
#[derive(Default)]
struct InFlight {
    state: Mutex<InFlightState>,
    idle: Condvar,
}

#[derive(Default)]
struct InFlightState {
    count: usize,
    ended: bool,
}

/// One message being written: counted out when dropped.
struct MessageInFlight<'a>(&'a InFlight);

impl Drop for MessageInFlight<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.count -= 1;
        if state.count == 0 {
            self.0.idle.notify_all();
        }
    }
}

impl Log {
    pub fn new(options: &LogOptions) -> Self {
        Self {
            file: options.write_file.then(|| file::FileTransport::new(options.file.clone(), options.file_level.name())),
            console: options.console.then(console::ConsoleTransport::new),
            label_length: AtomicUsize::new(MAIN_SCOPE_LABEL_LENGTH),
            ipc: RwLock::new(None),
            in_flight: InFlight::default(),
        }
    }

    /// Returns once every message begun before it (on any thread) is written to each transport.
    ///
    /// Lines are logged from many threads, so a process that ends at once (`std::process::exit`)
    /// could cut one between the console and the file (seen in a second start: "Game asset cache" on
    /// stdout, not in main.log). It calls this (or [`Log::end`], which also keeps any later line
    /// from being begun) first, so each line is written everywhere or nowhere.
    pub fn flush(&self) {
        let state = self.in_flight.state.lock().unwrap();
        let _idle = self.in_flight.idle.wait_while(state, |state| state.count > 0).unwrap();
    }

    /// [`Log::flush`], and no message is begun after it: a thread that logs from now on waits for
    /// the process's end, so the last line is whole in every transport. For a process that ends
    /// right after (the thread that called this must not log again).
    pub fn end(&self) {
        let mut state = self.in_flight.state.lock().unwrap();
        state.ended = true;
        let _idle = self.in_flight.idle.wait_while(state, |state| state.count > 0).unwrap();
    }

    /// Counts a message in while it is written; after [`Log::end`] waits for the process's end.
    fn begin_message(&self) -> MessageInFlight<'_> {
        let mut state = self.in_flight.state.lock().unwrap();
        while state.ended {
            state = self.in_flight.idle.wait(state).unwrap();
        }
        state.count += 1;
        MessageInFlight(&self.in_flight)
    }

    /// The file transport, when this process writes the file.
    pub fn file(&self) -> Option<&file::FileTransport> {
        self.file.as_ref()
    }

    /// `log.scope(label)`: a scope's label widens the padding of every line after it.
    pub fn note_scope(&self, label: &str) {
        self.label_length.fetch_max(ppo_common::js::length(label), Ordering::Relaxed);
    }

    pub fn label_length(&self) -> usize {
        self.label_length.load(Ordering::Relaxed)
    }

    /// `logger.processMessage(message)`: to each transport whose level lets it through.
    /// `filter_level` is the level the message was sent with (a level the log does not know
    /// passes every filter and is written as "info").
    pub fn process_message(&self, message: &Message, filter_level: &str) {
        let _in_flight = self.begin_message();
        let label_length = self.label_length();
        if let Some(console) = &self.console {
            // The console's level is "silly": everything passes.
            console.write(message, label_length);
        }
        if let Some(file) = &self.file {
            if compare_levels(&file.level(), filter_level) {
                let report = |problem: &str, error: Option<String>| {
                    // electron-log.transports.file's logConsole: on the console only.
                    if let Some(console) = &self.console {
                        let mut data = vec![Arg::text(format!("electron-log.transports.file: {problem}"))];
                        data.extend(error.map(|message| Arg::Error(format!("Error: {message}"))));
                        console.write(&Message::new("error", None, time::now_millis(), data), label_length);
                    }
                };
                file.write(message, label_length, &report);
            }
        }
        let ipc = self.ipc.read().unwrap().clone();
        if let Some(send) = ipc {
            if compare_levels(ipc::LEVEL, filter_level) {
                if let Some(value) = ipc::message_value(message) {
                    send(value);
                }
            }
        }
    }

    /// The `ipc` transport: on with a sender (the app's, which hands each message to every window's
    /// page on [`ipc::CHANNEL`]), off with `None`. Off until set; the app turns it on when
    /// [`crate::startup::Prepared::log_ipc`] says so.
    pub fn set_ipc(&self, sender: Option<ipc::Sender>) {
        *self.ipc.write().unwrap() = sender;
    }

    /// A log call with several arguments (`log.error("Could not ...:", err)`).
    pub fn log(&self, level: Level, scope: &str, data: Vec<Arg>) {
        self.note_scope(scope);
        let message = Message::new(level.name(), Some(scope.to_string()), time::now_millis(), data);
        self.process_message(&message, level.name());
    }
}

impl Log {
    /// An error nothing caught (`errorHandler.handle(error, { errorName })`): the line
    /// `Unhandled Error: ...` at error level. `stack` is what stands for the Error's stack. The app
    /// shows the error box ("A JavaScript error occurred in the browser process").
    pub fn unhandled(&self, error_name: &str, stack: &str) {
        let error = Arg::Error(stack.to_string());
        let data = if error_name.is_empty() { vec![error] } else { vec![Arg::text(error_name), error] };
        self.process_message(&Message::new("error", None, time::now_millis(), data), "error");
    }
}

/// The text a panic is logged with, in the form of a JavaScript stack: the message, then where.
pub fn panic_stack(info: &std::panic::PanicHookInfo) -> String {
    let payload = info.payload();
    let message = payload.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".to_string());
    match info.location() {
        Some(at) => format!("Error: {message}\n    at {}:{}:{}", at.file(), at.line(), at.column()),
        None => format!("Error: {message}"),
    }
}

/// `log.errorHandler.startCatching()`, as far as Rust has it: a panic on any thread is written to
/// the log as `Unhandled Error: <message>` with the place it happened, and then goes on to the
/// hook that was there before (which prints it to stderr).
pub fn install_panic_hook(log: Arc<Log>) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log.unhandled("Unhandled", &panic_stack(info));
        previous(info);
    }));
}

impl Sink for Log {
    fn write(&self, line: &Line) {
        self.log(line.level, line.scope, vec![Arg::text(line.text.clone())]);
    }
}

/// Makes the log and installs it as where every [`ppo_core::Scope`] writes from now on.
pub fn install(options: &LogOptions) -> Arc<Log> {
    let log = Arc::new(Log::new(options));
    ppo_core::log::set_sink(log.clone());
    log
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_by_level() {
        assert!(compare_levels("warn", "error"));
        assert!(compare_levels("warn", "warn"));
        assert!(!compare_levels("warn", "info"));
        assert!(compare_levels("info", "info"));
        assert!(!compare_levels("info", "verbose"));
        assert!(compare_levels("silly", "debug"));
        // A level of the page's own making passes.
        assert!(compare_levels("warn", "notice"));
        assert_eq!(file_level(false, false), Level::Warn);
        assert_eq!(file_level(true, false), Level::Info);
        assert_eq!(file_level(false, true), Level::Info);
    }

    #[test]
    fn the_scope_padding_is_the_longest_scope_label() {
        // Every scope of the launcher is a literal: Scope::new("name").
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut longest = 0;
        let mut pending = vec![root.join("app").join("src"), root.join("crates")];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    if name != "tests" {
                        pending.push(path);
                    }
                } else if name.ends_with(".rs") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    for (at, _) in text.match_indices("Scope::new(\"") {
                        let label = &text[at + 12..];
                        let label = &label[..label.find('"').unwrap_or(0)];
                        longest = longest.max(label.len());
                    }
                }
            }
        }
        assert_eq!(longest, MAIN_SCOPE_LABEL_LENGTH);
    }

    #[test]
    fn flush_waits_for_the_lines_being_written_and_end_holds_later_ones() {
        let dir = std::env::temp_dir().join(format!("ppo-platform-flush-{}", std::process::id()));
        let log = Arc::new(Log::new(&LogOptions { file: dir.join("main.log"), write_file: true, file_level: Level::Info, console: false }));
        let read = || std::fs::read_to_string(dir.join("main.log")).unwrap_or_default();

        // A message counted in (as while another thread writes it): flush waits for its end.
        let writing = log.begin_message();
        let flushed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flusher = {
            let (log, flushed) = (log.clone(), flushed.clone());
            std::thread::spawn(move || {
                log.flush();
                flushed.store(true, Ordering::SeqCst);
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!flushed.load(Ordering::SeqCst), "flush returned while a line was being written");
        drop(writing);
        flusher.join().unwrap();
        assert!(flushed.load(Ordering::SeqCst));

        // Lines from many threads are all in the file after flush.
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let log = log.clone();
                std::thread::spawn(move || log.write(&Line { level: Level::Info, scope: "", text: format!("line {n}") }))
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        log.flush();
        assert_eq!(read().lines().count(), 8);

        // After end, a line logged on another thread is never begun: the file stays as it was.
        log.end();
        let late = {
            let log = log.clone();
            std::thread::spawn(move || log.write(&Line { level: Level::Info, scope: "", text: "after the end".into() }))
        };
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(!late.is_finished());
        assert!(!read().contains("after the end"));
        assert_eq!(read().lines().count(), 8);
        // (The waiting thread is left behind: in the app the process ends.)
        drop(late);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
