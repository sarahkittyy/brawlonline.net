//! maker_process.ts.
//!
//! The hidden game switch snapshot makers' processes (manager._makeDolphinSnapshot, _makeEmissarySnapshot): how one
//! is ended, and that none outlives the launcher. A maker runs unseen, so one left running runs until the PC shuts
//! down: a Linux PC's EmissaryRecomp v0.7.18 maker, started a minute before its launcher quit, ran on for days and
//! wrote 56 GiB into its console.log (Brawl Online's board, 2026-12-15). That release kept no snapshots on Linux, so
//! it never stopped by itself, and nothing ended it when the launcher quit.
//!
//! The module's `running` Set is the process's: [`track_maker`] adds to it, [`kill_makers_now`] (the app calls it
//! when the launcher quits and at the process's exit, as main.ts does) empties it.

use ppo_dolphin_base::node_spawn::{NodeChild, NodeExit, NodeKiller};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A listener of `once("exit")` or `once("error")`.
pub type MakerListener = Box<dyn FnOnce() + Send>;

/// The part of a ChildProcess a maker's end needs (`MakerChild`).
pub trait MakerChild: Send + Sync + 'static {
    /// `child.pid`.
    fn pid(&self) -> Option<u32>;
    /// `child.exitCode`.
    fn exit_code(&self) -> Option<i64>;
    /// `child.signalCode`.
    fn signal_code(&self) -> Option<String>;
    /// `child.kill(signal)`: true when it was sent.
    fn kill(&self, signal: &str) -> bool;
    /// `child.once("exit", listener)`.
    fn once_exit(&self, listener: MakerListener);
    /// `child.once("error", listener)`.
    fn once_error(&self, listener: MakerListener);
}

/// A maker asked to end (SIGTERM) and still running after this long is killed (SIGKILL).
pub const MAKER_END_GRACE_MS: u64 = 5000;

/// The `running` Set: each maker with its identity (the address of what its `Arc` holds).
static RUNNING: Mutex<Vec<(usize, Arc<dyn MakerChild>)>> = Mutex::new(Vec::new());

fn running() -> std::sync::MutexGuard<'static, Vec<(usize, Arc<dyn MakerChild>)>> {
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn identity(child: &Arc<dyn MakerChild>) -> usize {
    Arc::as_ptr(child) as *const u8 as usize
}

fn ended(child: &dyn MakerChild) -> bool {
    child.exit_code().is_some() || child.signal_code().is_some()
}

/// A maker just started: killed with the launcher ([`kill_makers_now`]) unless it has ended by then.
pub fn track_maker(child: Arc<dyn MakerChild>) {
    let key = identity(&child);
    {
        let mut running = running();
        if !running.iter().any(|(k, _)| *k == key) {
            running.push((key, child.clone()));
        }
    }
    let forget = move || running().retain(|(k, _)| *k != key);
    child.once_exit(Box::new(forget));
    child.once_error(Box::new(forget));
}

/// Ends a maker: SIGTERM (Windows: TerminateProcess), then SIGKILL if it is still running `grace_ms` later. On Linux
/// and macOS EmissaryRecomp takes SIGTERM as its window's close, which its game's thread handles: one stuck there
/// never ends from it. (The original's `graceMs = MAKER_END_GRACE_MS`: the manager passes [`MAKER_END_GRACE_MS`].)
/// Needs the tokio runtime (the grace's timer, which keeps nothing running, as the original's `unref()`ed one).
pub fn end_maker(child: Arc<dyn MakerChild>, log: impl Fn(&str) + Send + Sync + 'static, grace_ms: u64) {
    if ended(&*child) {
        return;
    }
    child.kill("SIGTERM");
    // (The timer's time starts now, as setTimeout's.)
    let grace = tokio::time::sleep(Duration::from_millis(grace_ms));
    let of = child.clone();
    let timer = tokio::spawn(async move {
        grace.await;
        if !ended(&*of) {
            let pid = of.pid().map(|p| p.to_string()).unwrap_or_else(|| "undefined".to_owned());
            log(&format!("A game switch snapshot maker (pid {pid}) did not end {grace_ms} ms after it was asked to: killed"));
            of.kill("SIGKILL");
        }
    });
    let timer = timer.abort_handle();
    child.once_exit(Box::new(move || timer.abort()));
}

/// The launcher quits: every maker still running is killed at once. Synchronous: callable at the process's exit,
/// with or without a runtime.
pub fn kill_makers_now() {
    // (Taken out first: a maker's exit listener takes the list's lock.)
    let all = std::mem::take(&mut *running());
    for (_, child) in all {
        if !ended(&*child) {
            // (A kill that cannot be sent: gone meanwhile.)
            child.kill("SIGKILL");
        }
    }
}

/// How many makers run now (tests).
pub fn makers_running() -> usize {
    running().len()
}

/// What a [`SpawnedMaker`]'s wait came to: its exit as Node's `exit` event gives it, or the wait's error.
type Outcome = Option<Result<NodeExit, String>>;

#[derive(Default)]
struct Events {
    on_exit: Vec<MakerListener>,
    on_error: Vec<MakerListener>,
}

/// A maker started by node_spawn, as the manager's `child` is: its exit is waited for from its start, and
/// `exitCode`/`signalCode` are set when it is (libuv's exit callback). Listeners added after its exit or error are
/// called at once (an EventEmitter would never call them: the module's only listeners forget the maker or clear
/// its grace's timer, which is what an ended maker needs).
pub struct SpawnedMaker {
    pid: u32,
    killer: NodeKiller,
    events: Mutex<Events>,
    outcome: tokio::sync::watch::Sender<Outcome>,
}

impl SpawnedMaker {
    /// The maker `child` just started (needs the tokio runtime: its exit is waited for on a task).
    pub fn start(child: NodeChild) -> Arc<Self> {
        let maker = Arc::new(Self {
            pid: child.id(),
            killer: child.killer(),
            events: Mutex::new(Events::default()),
            outcome: tokio::sync::watch::channel(None).0,
        });
        let of = maker.clone();
        tokio::spawn(async move {
            let exit = child.wait_exit().await;
            let listeners = {
                let mut events = of.events.lock().unwrap();
                let listeners = match &exit {
                    Ok(_) => std::mem::take(&mut events.on_exit),
                    Err(_) => std::mem::take(&mut events.on_error),
                };
                of.outcome.send_replace(Some(exit.map_err(|err| err.to_string())));
                events.on_exit.clear();
                events.on_error.clear();
                listeners
            };
            for listener in listeners {
                listener();
            }
        });
        maker
    }

    /// Its exit (Node's `exit` event's code and signal), or the wait's error.
    pub async fn wait(&self) -> Result<NodeExit, String> {
        let mut outcome = self.outcome.subscribe();
        let got = outcome.wait_for(Option::is_some).await;
        match got {
            Ok(value) => value.clone().expect("an outcome"),
            Err(_) => Err("the maker's wait ended".to_owned()),
        }
    }

    fn exit(&self) -> Option<NodeExit> {
        match &*self.outcome.borrow() {
            Some(Ok(exit)) => Some(exit.clone()),
            _ => None,
        }
    }

    fn failed(&self) -> bool {
        matches!(&*self.outcome.borrow(), Some(Err(_)))
    }
}

impl MakerChild for SpawnedMaker {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn exit_code(&self) -> Option<i64> {
        self.exit().and_then(|exit| exit.code)
    }

    fn signal_code(&self) -> Option<String> {
        self.exit().and_then(|exit| exit.signal)
    }

    /// Nothing is sent once its exit is known (Node's `kill` of a child without its handle answers false).
    fn kill(&self, signal: &str) -> bool {
        if self.outcome.borrow().is_some() {
            return false;
        }
        self.killer.kill_with(signal)
    }

    fn once_exit(&self, listener: MakerListener) {
        let mut events = self.events.lock().unwrap();
        if self.exit().is_some() {
            drop(events);
            listener();
        } else if !self.failed() {
            events.on_exit.push(listener);
        }
    }

    fn once_error(&self, listener: MakerListener) {
        let mut events = self.events.lock().unwrap();
        if self.failed() {
            drop(events);
            listener();
        } else if self.exit().is_none() {
            events.on_error.push(listener);
        }
    }
}
