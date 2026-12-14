//! electron-log 5.4.3's console transport (src/node/transports/console.js): every line, as
//! `10:04:05.678 (scope) > text`, errors and warnings on stderr and the rest on stdout, the time and
//! scope in the level's colour when the stream is a terminal.
//!
//! stdout and stderr can close while the launcher runs: the terminal that started the AppImage is
//! closed, or whatever started it stops reading. main.ts turns the console transport off at the
//! first failed write (each one was an uncaught error, player report 2026-10-13); so does this.

use super::format::console_line;
use super::time::local_time;
use super::Message;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct ConsoleTransport {
    /// `log.transports.console.level = false`.
    off: AtomicBool,
}

impl Default for ConsoleTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleTransport {
    pub fn new() -> Self {
        Self { off: AtomicBool::new(false) }
    }

    pub fn is_off(&self) -> bool {
        self.off.load(Ordering::Relaxed)
    }

    pub fn turn_off(&self) {
        self.off.store(true, Ordering::Relaxed);
    }

    pub fn write(&self, message: &Message, label_length: usize) {
        if self.is_off() {
            return;
        }
        // console.error and console.warn write to stderr, console.info and console.debug to stdout.
        let use_stderr = message.level == "error" || message.level == "warn";
        let is_tty = if use_stderr { std::io::stderr().is_terminal() } else { std::io::stdout().is_terminal() };
        let mut line = console_line(&local_time(message.date), &message.level, message.scope.as_deref(), label_length, message.console_data.as_ref().unwrap_or(&message.data), is_tty);
        line.push('\n');
        let written = if use_stderr {
            std::io::stderr().lock().write_all(line.as_bytes())
        } else {
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(line.as_bytes()).and_then(|()| stdout.flush())
        };
        if written.is_err() {
            self.turn_off();
        }
    }
}
