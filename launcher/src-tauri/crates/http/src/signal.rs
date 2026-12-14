//! `AbortSignal`: `AbortController.abort()` and `AbortSignal.timeout(ms)`.

use crate::error::HttpError;
use std::time::Duration;
use tokio::sync::watch;

/// Why a signal is aborted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Abort,
    Timeout,
}

impl Reason {
    /// The DOMException the stacks reject with.
    pub fn error(self) -> HttpError {
        match self {
            Reason::Abort => HttpError::abort(),
            Reason::Timeout => HttpError::timeout(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Signal(watch::Receiver<Option<Reason>>);

pub struct AbortController(watch::Sender<Option<Reason>>);

impl AbortController {
    pub fn new() -> Self {
        AbortController(watch::channel(None).0)
    }

    pub fn signal(&self) -> Signal {
        Signal(self.0.subscribe())
    }

    pub fn abort(&self) {
        self.0.send_if_modified(|reason| reason.is_none() && {
            *reason = Some(Reason::Abort);
            true
        });
    }
}

impl Default for AbortController {
    fn default() -> Self {
        Self::new()
    }
}

impl Signal {
    /// `AbortSignal.timeout(ms)`, counting from now.
    pub fn timeout(ms: u64) -> Signal {
        let (tx, rx) = watch::channel(None);
        tokio::spawn(async move {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(ms)) => { let _ = tx.send(Some(Reason::Timeout)); }
                _ = tx.closed() => {}
            }
        });
        Signal(rx)
    }

    pub fn reason(&self) -> Option<Reason> {
        *self.0.borrow()
    }

    /// Resolves when the signal is aborted (never, if it cannot be any more).
    pub async fn aborted(&mut self) -> Reason {
        loop {
            if let Some(reason) = *self.0.borrow_and_update() {
                return reason;
            }
            if self.0.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

/// Waits for `signal`, or forever without one.
pub async fn aborted(signal: &mut Option<Signal>) -> Reason {
    match signal {
        Some(signal) => signal.aborted().await,
        None => std::future::pending().await,
    }
}
