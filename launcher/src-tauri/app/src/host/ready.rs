//! The app's readiness: a wait every module may take, ended once the app is ready.
//! Several crates take it (`ppo-brawlback`'s `when_ready`, `ppo-game-assets`' `when_ready`), and
//! `ppo-dolphin-games` and `ppo-accounts` have work the app starts at that moment
//! (`GamesHandle::when_ready()`, `prefetch_at_start`). [`WhenReady::set`] is called once, in
//! Tauri's `setup` (main.rs), after the modules are installed and before the window is made.

use futures::future::BoxFuture;
use futures::FutureExt;
use std::sync::Arc;
use tokio::sync::watch;

/// The readiness, shared.
#[derive(Clone)]
pub struct WhenReady {
    tx: Arc<watch::Sender<bool>>,
}

impl Default for WhenReady {
    fn default() -> Self {
        Self::new()
    }
}

impl WhenReady {
    pub fn new() -> Self {
        Self { tx: Arc::new(watch::channel(false).0) }
    }

    /// The app is ready: every wait ends, and every later one ends at once. A second call does
    /// nothing (the app is ready once).
    pub fn set(&self) {
        self.tx.send_if_modified(|ready| !std::mem::replace(ready, true));
    }

    /// Whether the app is ready.
    pub fn is_ready(&self) -> bool {
        *self.tx.borrow()
    }

    /// A future that ends once the app is ready.
    pub fn wait(&self) -> BoxFuture<'static, ()> {
        let mut rx = self.tx.subscribe();
        async move {
            // (The sender lives as long as any `WhenReady`; if all were gone nothing would ever be
            // ready, and the wait ends rather than hang.)
            let _ = rx.wait_for(|ready| *ready).await;
        }
        .boxed()
    }

    /// The wait as a function, as `ppo-brawlback`'s `BrawlbackSetup::when_ready` takes it.
    pub fn as_fn(&self) -> Arc<dyn Fn() -> BoxFuture<'static, ()> + Send + Sync> {
        let this = self.clone();
        Arc::new(move || this.wait())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn a_wait_ends_when_the_app_is_ready_and_not_before() {
        let ready = WhenReady::new();
        let waiting = tokio::spawn(ready.wait());
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished());
        assert!(!ready.is_ready());
        ready.set();
        tokio::time::timeout(Duration::from_secs(5), waiting).await.unwrap().unwrap();
        assert!(ready.is_ready());
    }

    #[tokio::test]
    async fn a_wait_begun_after_ready_ends_at_once_and_a_second_set_changes_nothing() {
        let ready = WhenReady::new();
        ready.set();
        ready.set();
        tokio::time::timeout(Duration::from_secs(5), ready.wait()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), (ready.as_fn())()).await.unwrap();
    }

    #[tokio::test]
    async fn every_clone_hears_the_same_ready() {
        let ready = WhenReady::new();
        let other = ready.clone();
        let waits: Vec<_> = (0..3).map(|_| tokio::spawn(other.wait())).collect();
        ready.set();
        for wait in waits {
            tokio::time::timeout(Duration::from_secs(5), wait).await.unwrap().unwrap();
        }
    }
}
