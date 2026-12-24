//! Who may hold the player's GameCube adapter: the games the launcher starts, before the launcher.
//!
//! One program at a time can have a GameCube adapter (Wii U mode) open. The launcher's controller mode reads it for its
//! menus (app/src/gamecube_adapter.rs), and EmissaryRecomp looks for it once, as it starts: an adapter still held then
//! was lost to the game for good. So every game process waits here first ([`ControllerGate::before_game`]), until the
//! launcher has let go, and the launcher can't take the adapter ([`ControllerGate::take`]) until the last game closed.
//! A Dolphin left open without a game (stopped with its Stop hotkey) lets go of it too and counts as closed meanwhile
//! ([`GameOpen::set_has_game`], bug report #1006).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;

/// The longest a game's start waits for the launcher to let go (it takes a few ms): a game that starts without the
/// adapter is better than one that doesn't start.
pub const LET_GO_AT_MOST: Duration = Duration::from_millis(1000);

/// The launcher's one gate.
pub static CONTROLLERS: ControllerGate = ControllerGate::new();

#[derive(Clone, Copy, Default)]
struct State {
    games: usize,
    held: bool,
    /// Controller mode is on and the launcher's window is in front.
    wanted: bool,
}

pub struct ControllerGate {
    state: Mutex<State>,
    told: Mutex<Option<watch::Sender<State>>>,
}

/// A game's process, from before its start until it is dropped (at its end).
#[must_use]
pub struct GameOpen<'a> {
    gate: &'a ControllerGate,
    /// Counted in `State::games`: false while its process has no game.
    counted: AtomicBool,
}

/// The launcher's hold on the adapter, from before it opens it until it is dropped (once it is closed).
#[must_use]
pub struct AdapterHeld<'a>(&'a ControllerGate);

impl ControllerGate {
    pub const fn new() -> Self {
        ControllerGate { state: Mutex::new(State { games: 0, held: false, wanted: false }), told: Mutex::new(None) }
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let mut state = self.state.lock().unwrap();
        change(&mut state);
        // (Told under the lock, so the listeners hear the changes in their order.)
        if let Some(told) = &*self.told.lock().unwrap() {
            told.send_replace(*state);
        }
    }

    fn listen(&self) -> watch::Receiver<State> {
        let state = self.state.lock().unwrap();
        self.told.lock().unwrap().get_or_insert_with(|| watch::channel(*state).0).subscribe()
    }

    /// Before a game's process starts: the launcher's hold on the adapter ends, and it takes no other until the answer
    /// is dropped. Returns at once when the launcher holds none.
    pub async fn before_game(&self) -> GameOpen<'_> {
        self.change(|state| state.games += 1);
        let open = GameOpen { gate: self, counted: AtomicBool::new(true) };
        if self.state.lock().unwrap().held {
            let mut state = self.listen();
            let let_go = tokio::time::timeout(LET_GO_AT_MOST, state.wait_for(|state| !state.held)).await;
            if let_go.is_err() {
                ppo_core::Scope::new("controllers").warn("The GameCube adapter was not let go in time for the game");
            }
        }
        open
    }

    /// The launcher's hold on the adapter, asked for before it opens it; none while a game is open.
    pub fn take(&self) -> Option<AdapterHeld<'_>> {
        let mut taken = false;
        self.change(|state| {
            if state.games == 0 && !state.held {
                state.held = true;
                taken = true;
            }
        });
        taken.then(|| AdapterHeld(self))
    }

    pub fn game_open(&self) -> bool {
        self.state.lock().unwrap().games > 0
    }

    /// Returns once a game is open (`open`), or none is.
    pub async fn until_game_open(&self, open: bool) {
        let _ = self.listen().wait_for(|state| (state.games > 0) == open).await;
    }
}

impl ControllerGate {
    /// Controller mode is on and the launcher's window is in front, or no longer.
    pub fn set_wanted(&self, wanted: bool) {
        self.change(|state| state.wanted = wanted);
    }

    /// Returns once controllers are wanted (`wanted`), or no longer are.
    pub async fn until_wanted(&self, wanted: bool) {
        let _ = self.listen().wait_for(|state| state.wanted == wanted).await;
    }
}

impl GameOpen<'_> {
    /// Whether the process has a game: one without counts as closed, until it has one again.
    pub fn set_has_game(&self, has_game: bool) {
        if self.counted.swap(has_game, Ordering::SeqCst) != has_game {
            self.gate.change(|state| if has_game { state.games += 1 } else { state.games -= 1 });
        }
    }
}

impl Default for ControllerGate {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for GameOpen<'_> {
    fn drop(&mut self) {
        self.set_has_game(false);
    }
}

impl Drop for AdapterHeld<'_> {
    fn drop(&mut self) {
        self.0.change(|state| state.held = false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::sync::Arc;
    use std::task::{Context, Waker};

    #[tokio::test]
    async fn a_game_starts_at_once_when_the_launcher_holds_nothing() {
        let gate = ControllerGate::new();
        let mut starts = std::pin::pin!(gate.before_game());
        let std::task::Poll::Ready(game) = starts.as_mut().poll(&mut Context::from_waker(Waker::noop())) else { panic!("it waited") };
        assert!(gate.game_open());
        assert!(gate.take().is_none(), "not while the game is open");
        drop(game);
        assert!(!gate.game_open());
        assert!(gate.take().is_some());
    }

    #[tokio::test]
    async fn a_game_waits_until_the_launcher_let_go() {
        let gate = Arc::new(ControllerGate::new());
        let reader = gate.clone();
        let (taken, ready) = tokio::sync::oneshot::channel();
        let let_go = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let was_let_go = let_go.clone();
        let reading = tokio::spawn(async move {
            let held = reader.take().expect("free");
            let _ = taken.send(());
            reader.until_game_open(true).await;
            tokio::time::sleep(Duration::from_millis(20)).await;
            was_let_go.store(true, std::sync::atomic::Ordering::SeqCst);
            drop(held);
        });
        ready.await.unwrap();
        let game = gate.before_game().await;
        assert!(let_go.load(std::sync::atomic::Ordering::SeqCst));
        reading.await.unwrap();
        // Two games: free again only once both have closed.
        let second = gate.before_game().await;
        drop(game);
        assert!(gate.take().is_none());
        drop(second);
        gate.until_game_open(false).await;
        assert!(gate.take().is_some());
    }

    #[tokio::test]
    async fn a_dolphin_without_a_game_counts_as_closed_until_it_has_one_again() {
        let gate = ControllerGate::new();
        let dolphin = gate.before_game().await;
        dolphin.set_has_game(false);
        dolphin.set_has_game(false);
        assert!(!gate.game_open());
        drop(gate.take().expect("free"));
        dolphin.set_has_game(true);
        assert!(gate.take().is_none());
        // Closed without a game: it is not counted off twice.
        dolphin.set_has_game(false);
        let other = gate.before_game().await;
        drop(dolphin);
        assert!(gate.game_open());
        drop(other);
        assert!(!gate.game_open());
    }

    #[tokio::test(start_paused = true)]
    async fn a_hold_that_never_ends_does_not_keep_the_game_from_starting() {
        let gate = ControllerGate::new();
        let _held = gate.take().unwrap();
        let _game = gate.before_game().await;
        assert!(gate.game_open());
    }
}
