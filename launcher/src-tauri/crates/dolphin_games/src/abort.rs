//! `AbortController` with its `reason` (`abort(reason)`, `signal.throwIfAborted()` throws it), on
//! ppo-dolphin-base's flag, which remote_zip takes. Not a file of the TypeScript.

use crate::error::{GamesError, GamesResult};
use ppo_dolphin_base::abort::{AbortController, AbortSignal};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Controller {
    inner: AbortController,
    reason: Arc<Mutex<Option<GamesError>>>,
}

impl Controller {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn signal(&self) -> Signal {
        Signal { inner: self.inner.signal(), reason: self.reason.clone() }
    }

    /// `controller.abort(reason)`; `None`: `abort()` (an `AbortError`). A second call changes nothing.
    pub fn abort(&self, reason: Option<GamesError>) {
        if self.inner.signal().aborted() {
            return;
        }
        *self.reason.lock().unwrap() = Some(reason.unwrap_or_else(abort_error));
        self.inner.abort();
    }
}

/// `new DOMException("This operation was aborted", "AbortError")`.
pub fn abort_error() -> GamesError {
    GamesError::named("AbortError", "This operation was aborted")
}

#[derive(Clone, Default)]
pub struct Signal {
    inner: AbortSignal,
    reason: Arc<Mutex<Option<GamesError>>>,
}

impl Signal {
    pub fn aborted(&self) -> bool {
        self.inner.aborted()
    }

    /// `signal.reason` (an `AbortError` when it is not aborted: not asked then).
    pub fn reason(&self) -> GamesError {
        self.reason.lock().unwrap().clone().unwrap_or_else(abort_error)
    }

    /// `signal.throwIfAborted()`.
    pub fn throw_if_aborted(&self) -> GamesResult<()> {
        if self.aborted() {
            Err(self.reason())
        } else {
            Ok(())
        }
    }

    /// Returns once the signal is aborted.
    pub async fn cancelled(&self) {
        self.inner.cancelled().await
    }

    /// The flag alone, for the modules that take ppo-dolphin-base's signal.
    pub fn base(&self) -> &AbortSignal {
        &self.inner
    }
}

/// `signal?.throwIfAborted()`.
pub fn throw_if_aborted(signal: Option<&Signal>) -> GamesResult<()> {
    signal.map_or(Ok(()), Signal::throw_if_aborted)
}
