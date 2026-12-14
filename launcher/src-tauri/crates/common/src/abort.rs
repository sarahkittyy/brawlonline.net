//! JavaScript's `AbortController` and `AbortSignal`, as far as this crate's files use them: a flag
//! that is set once, and a wait for it (`signal.addEventListener("abort", ...)`). (From
//! ppo-dolphin-base's copy.)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::Notify;

#[derive(Default)]
struct Inner {
    aborted: AtomicBool,
    notify: Notify,
}

#[derive(Clone, Default)]
pub struct AbortSignal(Arc<Inner>);

impl AbortSignal {
    /// `signal.aborted`.
    pub fn aborted(&self) -> bool {
        self.0.aborted.load(Ordering::SeqCst)
    }

    /// Returns once the signal is aborted (at once when it already is).
    pub async fn cancelled(&self) {
        loop {
            let notified = self.0.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if self.aborted() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Clone, Default)]
pub struct AbortController(AbortSignal);

impl AbortController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn signal(&self) -> AbortSignal {
        self.0.clone()
    }

    pub fn abort(&self) {
        self.0 .0.aborted.store(true, Ordering::SeqCst);
        self.0 .0.notify.notify_waiters();
    }
}
