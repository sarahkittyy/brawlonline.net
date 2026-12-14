//! launcher/src/dolphin/repeat_play.ts
//!
//! Play pressed again while the netplay Dolphin is still starting. Bug report #209 (2026-10-31,
//! "Dolphin insta-crashes after resetting settings"): Play clicks wait their turn (DolphinManager's
//! `sdCardStarts`), and the next one asked the Dolphin the last one had just started to close if
//! idle (quit_if_idle.ts). A Dolphin that is starting has no game yet (none in the Launch Dolphin
//! mode, and none until it boots P+ otherwise), so it closed 0.2 s after it opened, the player
//! pressed Play again while it closed, and that click closed the next one too.
//!
//! Now a Play while one is being started waits for that start, and a Play with the same boot
//! choice within `STARTING_GRACE_MS` of the start keeps the Dolphin it started. Later, a Dolphin
//! without a game still closes and starts again (its game was stopped: the user, 2026-10-18).

use futures::future::{BoxFuture, FutureExt, Shared};
use std::future::Future;
use std::sync::Mutex;

/// How long after Play started the netplay Dolphin another Play keeps it instead of restarting it.
pub const STARTING_GRACE_MS: i64 = 10_000;

/// The netplay Dolphin Play started: whether it boots P+, and when (ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetplayStart {
    pub boots_game: bool,
    pub at: i64,
}

/// True when a Play that boots P+ or not (`bootsGame`) at `now` repeats `start` and keeps its Dolphin.
pub fn repeats_start(start: Option<&NetplayStart>, boots_game: bool, now: i64) -> bool {
    match start {
        Some(start) => start.boots_game == boots_game && now - start.at < STARTING_GRACE_MS,
        None => false,
    }
}

struct Running<K, T: Clone> {
    key: K,
    id: u64,
    promise: Shared<BoxFuture<'static, T>>,
}

/// One start at a time per boot choice: a call while one with the same `key` runs gets its result
/// instead of starting again. (`T` is the start's result, an error included: every caller gets it.)
pub struct SharedStart<K, T: Clone> {
    running: Mutex<(u64, Option<Running<K, T>>)>,
}

impl<K: PartialEq, T: Clone + Send + Sync + 'static> Default for SharedStart<K, T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: PartialEq, T: Clone + Send + Sync + 'static> SharedStart<K, T> {
    pub fn new() -> Self {
        Self { running: Mutex::new((0, None)) }
    }

    /// As the TypeScript's `run` up to its first `await`, the call itself joins the running start
    /// or calls `start`; the future it returns waits for the result. (A start goes on only while
    /// one of its callers is awaited: there are no promises running by themselves here.)
    pub fn run<'a, F, Fut>(&'a self, key: K, start: F, on_join: Option<&dyn Fn()>) -> impl Future<Output = T> + 'a
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = T> + Send + 'static,
    {
        let (promise, own_id) = {
            let mut state = self.running.lock().unwrap();
            match &state.1 {
                Some(running) if running.key == key => {
                    if let Some(on_join) = on_join {
                        on_join();
                    }
                    (running.promise.clone(), None)
                }
                _ => {
                    let promise = start().boxed().shared();
                    state.0 += 1;
                    let id = state.0;
                    state.1 = Some(Running { key, id, promise: promise.clone() });
                    (promise, Some(id))
                }
            }
        };
        async move {
            let result = promise.await;
            if let Some(id) = own_id {
                let mut state = self.running.lock().unwrap();
                if state.1.as_ref().map(|r| r.id) == Some(id) {
                    state.1 = None;
                }
            }
            result
        }
    }
}
