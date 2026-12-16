//! The launcher's log, as the modules write to it: an unscoped log and named scopes
//! (`Scope::new("accounts").info(...)`). Where the lines go (the log file, in electron-log's line
//! format, and the console) is the app's choice: it installs a [`Sink`] at start. Before that, and in tests, lines go to stderr; a test can also
//! collect them ([`capture`]).

use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// The log levels (electron-log's, as the log file names them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
    Verbose,
    Debug,
    Silly,
}

impl Level {
    pub fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Verbose => "verbose",
            Level::Debug => "debug",
            Level::Silly => "silly",
        }
    }
}

/// One call of a log function.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub level: Level,
    /// The scope's name, or "" for the unscoped log.
    pub scope: &'static str,
    pub text: String,
}

pub trait Sink: Send + Sync {
    fn write(&self, line: &Line);
}

fn sink() -> &'static RwLock<Option<Arc<dyn Sink>>> {
    static SINK: OnceLock<RwLock<Option<Arc<dyn Sink>>>> = OnceLock::new();
    SINK.get_or_init(|| RwLock::new(None))
}

/// Where every line goes from now on.
pub fn set_sink(new: Arc<dyn Sink>) {
    *sink().write().unwrap() = Some(new);
}

fn write(line: Line) {
    let current = sink().read().unwrap().clone();
    match current {
        Some(sink) => sink.write(&line),
        None => {
            if line.scope.is_empty() {
                eprintln!("[{}] {}", line.level.name(), line.text);
            } else {
                eprintln!("[{}] ({}) {}", line.level.name(), line.scope, line.text);
            }
        }
    }
}

/// A module's log: `const LOG: Scope = Scope::new("accounts");` then `LOG.info(format!("..."))`.
/// `Scope::new("")` is the unscoped log.
#[derive(Debug, Clone, Copy)]
pub struct Scope(&'static str);

impl Scope {
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }

    pub fn log(&self, level: Level, text: impl Into<String>) {
        write(Line { level, scope: self.0, text: text.into() });
    }

    pub fn error(&self, text: impl Into<String>) {
        self.log(Level::Error, text);
    }

    pub fn warn(&self, text: impl Into<String>) {
        self.log(Level::Warn, text);
    }

    pub fn info(&self, text: impl Into<String>) {
        self.log(Level::Info, text);
    }

    pub fn verbose(&self, text: impl Into<String>) {
        self.log(Level::Verbose, text);
    }

    pub fn debug(&self, text: impl Into<String>) {
        self.log(Level::Debug, text);
    }
}

/// A [`Sink`] that keeps the lines, for tests that check what was logged.
#[derive(Default)]
pub struct Captured(Mutex<Vec<Line>>);

impl Captured {
    pub fn take(&self) -> Vec<Line> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

impl Sink for Captured {
    fn write(&self, line: &Line) {
        self.0.lock().unwrap().push(line.clone());
    }
}

/// Installs a collecting sink and returns it. The sink is one for the whole process: tests that use
/// this must not run beside others that log (put them in one `#[test]`, or use a lock).
pub fn capture() -> Arc<Captured> {
    let captured = Arc::new(Captured::default());
    set_sink(captured.clone());
    captured
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_writes_its_name_and_level() {
        let captured = capture();
        const LOG: Scope = Scope::new("accounts");
        LOG.info("Accounts API: https://example.invalid");
        Scope::new("").warn(format!("{} left", 2));
        assert_eq!(
            captured.take(),
            vec![
                Line { level: Level::Info, scope: "accounts", text: "Accounts API: https://example.invalid".into() },
                Line { level: Level::Warn, scope: "", text: "2 left".into() },
            ]
        );
    }
}
