//! `AbortController` / `AbortSignal`, as far as this folder uses them: `abort()`, `signal.aborted`,
//! and waiting for the abort (a fetch, a child process given the signal).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Default)]
struct Shared {
    aborted: AtomicBool,
    notify: Notify,
}

/// `new AbortController()`.
#[derive(Clone, Default)]
pub struct AbortController(Arc<Shared>);

/// `controller.signal`.
#[derive(Clone, Default)]
pub struct AbortSignal(Arc<Shared>);

impl AbortController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn signal(&self) -> AbortSignal {
        AbortSignal(self.0.clone())
    }

    /// `controller.abort()`.
    pub fn abort(&self) {
        self.0.aborted.store(true, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }
}

impl AbortSignal {
    /// `signal.aborted`.
    pub fn aborted(&self) -> bool {
        self.0.aborted.load(Ordering::SeqCst)
    }

    /// Resolves once the signal is aborted.
    pub async fn wait(&self) {
        loop {
            let notified = self.0.notify.notified();
            if self.aborted() {
                return;
            }
            notified.await;
        }
    }
}
