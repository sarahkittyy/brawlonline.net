//! When the database's opening goes on, as the launcher's start had it in the original.
//!
//! create_database.ts ran on the main process's one thread. `createDatabase(path)`, called by
//! `setupReplaysIpc` while `installModules` ran, did its first steps there and then, before
//! `setupReplaysIpc` returned: "Using database at", the `user_version` read (better-sqlite3 is
//! synchronous), "Current database user version is", and either "Backing up database to" (a file
//! to make anew) or `new Kysely(...)` and "Applying SQLite PRAGMA settings...". Its first `await`
//! came there, and everything after it ran on Node's event loop:
//!
//! - the backup's `rm` and `rename` (`fs/promises`): their answers come back through the loop;
//! - the first statement (`PRAGMA journal_mode = WAL`): kysely-generic-sqlite's driver starts on
//!   the first query, with `import('kysely')`, a dynamic import of kysely's ES module build (about
//!   200 files, each read through the loop), and only then starts kysely-sqlite-worker's thread,
//!   which opens the file. Each statement's answer comes back through the loop.
//!
//! Electron turns the loop only once the app is ready (before `ready`, main.js has run but no
//! answer is taken), so in the original no file call of the opening finished, and no statement was
//! sent, before the app was ready. A second start of the launcher (one that handed its command line
//! to the launcher already running and asked `app.quit()` before it was ready) ended at the first
//! moment its loop had nothing to do after `ready`: the import of kysely's build was still being read
//! then (seen with a probe on every file read: none of the worker's messages ever came, the worker
//! was never made), so its main.log has "Applying SQLite PRAGMA settings..." and nothing of the
//! database after it, and the file was never opened by the worker.
//!
//! This crate opens the file on a thread of its own, so nothing ties it to the app's state unless
//! the app says so:
//!
//! - [`expect_create`] / [`CreateStarted::wait`]: the app waits, around the setup that calls
//!   [`create_database`](crate::create_database), until the call has done what the original did
//!   before its first `await`, so the lines are where they were (before the next module's).
//! - [`MAIN_LOOP`]: held, the backup's file calls wait (the app releases it when the app is ready).
//! - [`DRIVER`]: held, the driver's start waits: the connection is not opened and no statement
//!   runs (the app releases it when the app is ready, and never in a second start, whose end comes
//!   before the original's driver could have started).
//!
//! Both are released unless the app holds them, so a database opened outside the app (tests,
//! tools) opens at once.

use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// A point the opening waits at while it is held.
pub struct Gate {
    held: Mutex<bool>,
    released: Condvar,
}

impl Gate {
    const fn new() -> Self {
        Self { held: Mutex::new(false), released: Condvar::new() }
    }

    /// From now on the opening waits here, until [`Gate::release`].
    pub fn hold(&self) {
        *self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
    }

    /// What waits here goes on, and nothing waits here any more.
    pub fn release(&self) {
        *self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = false;
        self.released.notify_all();
    }

    pub fn is_held(&self) -> bool {
        *self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Returns once the gate is not held (at once when it is not).
    pub(crate) fn pass(&self) {
        let held = self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _released = self.released.wait_while(held, |held| *held).unwrap_or_else(|poisoned| poisoned.into_inner());
    }
}

/// The original's file calls of the opening (the backup's `rm` and `rename`): answered on the main
/// process's loop, which turns once the app is ready.
pub static MAIN_LOOP: Gate = Gate::new();

/// The driver's start (kysely's `import('kysely')`, then the worker that opens the file), and so
/// every statement: on the main process's loop, after the app is ready, and a long way into it.
pub static DRIVER: Gate = Gate::new();

/// The next [`create_database`](crate::create_database) call's first steps, awaited by the app.
static EXPECTED: Mutex<Option<std::sync::mpsc::Sender<()>>> = Mutex::new(None);

/// Made by [`expect_create`]: [`CreateStarted::wait`] returns once the next call of
/// [`create_database`](crate::create_database) has reached the point of the original's first
/// `await`.
pub struct CreateStarted(std::sync::mpsc::Receiver<()>);

/// Call before the setup that will call [`create_database`](crate::create_database) (on a task of
/// its own: `ppo-replays`' `setup`), then [`CreateStarted::wait`] after it.
pub fn expect_create() -> CreateStarted {
    let (started, receiver) = std::sync::mpsc::channel();
    *EXPECTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(started);
    CreateStarted(receiver)
}

impl CreateStarted {
    /// Waits, at most `timeout`, for the expected call's first steps. False when they did not come
    /// (no call was made in that time, or it failed before them).
    pub fn wait(self, timeout: Duration) -> bool {
        let started = self.0.recv_timeout(timeout).is_ok();
        // A call that never came does not take a later expectation's place.
        EXPECTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
        started
    }
}

/// The waiting app's side, taken by a call of `create_database`.
pub(crate) struct FirstAwait(Option<std::sync::mpsc::Sender<()>>);

impl FirstAwait {
    pub(crate) fn take() -> Self {
        Self(EXPECTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take())
    }

    pub(crate) fn none() -> Self {
        Self(None)
    }

    /// The original's first `await`: the app that waits goes on.
    pub(crate) fn reached(&mut self) {
        if let Some(started) = self.0.take() {
            let _ = started.send(());
        }
    }
}

impl Drop for FirstAwait {
    /// A call that ends (or fails) before its first `await` lets the app go on too.
    fn drop(&mut self) {
        self.reached();
    }
}
