//! When the database's opening goes on during the launcher's start.
//!
//! A call of [`create_database`](crate::create_database) first does its first steps: "Using
//! database at", the `user_version` read, "Current database user version is", and either "Backing
//! up database to" (a file to make anew) or "Applying SQLite PRAGMA settings...". The rest waits
//! for the app to be ready:
//!
//! - the backup's file calls (removing an old backup, moving the file aside);
//! - opening the connection, and so every statement (the first is `PRAGMA journal_mode = WAL`).
//!
//! So nothing of the database is touched before the app is ready, and a second start of the
//! launcher (one that hands its command line to the launcher already running and quits before it
//! is ready) never opens the file: its main.log has "Applying SQLite PRAGMA settings..." and
//! nothing of the database after it.
//!
//! The file is opened on a thread of its own, so nothing ties it to the app's state unless the app
//! says so:
//!
//! - [`expect_create`] / [`CreateStarted::wait`]: the app waits, around the setup that calls
//!   [`create_database`](crate::create_database), until the call has done its first steps, so
//!   their lines come before the next module's.
//! - [`MAIN_LOOP`]: held, the backup's file calls wait (the app releases it when it is ready).
//! - [`DRIVER`]: held, the connection is not opened and no statement runs (the app releases it
//!   when it is ready, and never in a second start).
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

/// The opening's file calls (the backup's removal of an old backup and move of the file): held
/// until the app is ready.
pub static MAIN_LOOP: Gate = Gate::new();

/// Opening the connection, and so every statement: held until the app is ready, and for good in a
/// second start.
pub static DRIVER: Gate = Gate::new();

/// The next [`create_database`](crate::create_database) call's first steps, awaited by the app.
static EXPECTED: Mutex<Option<std::sync::mpsc::Sender<()>>> = Mutex::new(None);

/// Made by [`expect_create`]: [`CreateStarted::wait`] returns once the next call of
/// [`create_database`](crate::create_database) has done its first steps.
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
pub(crate) struct FirstSteps(Option<std::sync::mpsc::Sender<()>>);

impl FirstSteps {
    pub(crate) fn take() -> Self {
        Self(EXPECTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take())
    }

    pub(crate) fn none() -> Self {
        Self(None)
    }

    /// The call's first steps are done: the app that waits goes on.
    pub(crate) fn reached(&mut self) {
        if let Some(started) = self.0.take() {
            let _ = started.send(());
        }
    }
}

impl Drop for FirstSteps {
    /// A call that ends (or fails) before its first `await` lets the app go on too.
    fn drop(&mut self) {
        self.reached();
    }
}
