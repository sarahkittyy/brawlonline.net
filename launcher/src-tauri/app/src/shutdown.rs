//! What ending the launcher waits for, in three phases.
//!
//! Each module's work at the quit is a step in one list, added by whoever wires the module in
//! (install_modules.rs `add_quit_steps`); the quit (life.rs) runs the list.
//!
//! - [`Phase::BeforeQuit`], with the windows still open: the game's Dolphin of the Launch Project+
//!   mode closes with the launcher. Skipped when the quit is an update's install.
//! - the windows close;
//! - [`Phase::WillQuit`]: the modules' own (Discord, Brawlback), then the settings save still on
//!   its way (5 s at most).
//! - [`Phase::Quit`]: the replay workers end, an update downloaded with "install on quit" is
//!   installed. They are told the exit code.
//!
//! A quit asked for again while one runs changes nothing, except that it ends the wait for the
//! settings save (`add_ending_at_second_quit`).
//!
//! Steps of one phase run in the order they were added, one after the other.

use futures::future::BoxFuture;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    BeforeQuit,
    WillQuit,
    Quit,
}

/// What a step is told about the quit it is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuitInfo {
    /// The process's exit code (the update engine installs on quit only when it is 0).
    pub exit_code: i32,
    /// The updater's install asked for the quit.
    pub for_update: bool,
}

type Run = Box<dyn Fn(QuitInfo) -> BoxFuture<'static, ()> + Send + Sync>;

struct Step {
    phase: Phase,
    name: &'static str,
    /// A quit asked for again while this step waits ends the wait. The wait for the settings save
    /// is one: a player who quits twice gets a launcher that ends without the save.
    ends_at_second_quit: bool,
    run: Run,
}

#[derive(Default)]
pub struct Shutdown {
    steps: Mutex<Vec<std::sync::Arc<Step>>>,
    /// A quit has started.
    started: AtomicBool,
    /// A quit was asked for again while one runs.
    asked_again: Notify,
}

impl Shutdown {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a step at the end of its phase.
    pub fn add<F, Fut>(&self, phase: Phase, name: &'static str, run: F)
    where
        F: Fn(QuitInfo) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.push(phase, name, false, Box::new(move |info| Box::pin(run(info))));
    }

    /// Adds a step whose wait a second quit ends (see `Step::ends_at_second_quit`).
    pub fn add_ending_at_second_quit<F, Fut>(&self, phase: Phase, name: &'static str, run: F)
    where
        F: Fn(QuitInfo) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        self.push(phase, name, true, Box::new(move |info| Box::pin(run(info))));
    }

    fn push(&self, phase: Phase, name: &'static str, ends_at_second_quit: bool, run: Run) {
        self.steps.lock().unwrap().push(std::sync::Arc::new(Step { phase, name, ends_at_second_quit, run }));
    }

    /// The steps' names in the order a quit runs them.
    pub fn order(&self) -> Vec<(Phase, &'static str)> {
        let mut order: Vec<(Phase, &'static str)> = self.steps.lock().unwrap().iter().map(|step| (step.phase, step.name)).collect();
        // Stable: within a phase, the order they were added in.
        order.sort_by_key(|(phase, _)| *phase);
        order
    }

    /// True for the first call: this caller runs the quit. A later call is a quit asked for again:
    /// it only ends the waits that end at one.
    pub fn begin(&self) -> bool {
        if self.started.swap(true, Ordering::SeqCst) {
            self.asked_again.notify_waiters();
            return false;
        }
        true
    }

    pub fn has_begun(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    /// Until a quit is asked for again while one runs.
    pub async fn asked_again(&self) {
        self.asked_again.notified().await;
    }

    /// Runs one phase's steps.
    pub async fn run(&self, phase: Phase, info: QuitInfo) {
        // An update's install does not wait for the game's Dolphin.
        if phase == Phase::BeforeQuit && info.for_update {
            return;
        }
        let steps: Vec<std::sync::Arc<Step>> = self.steps.lock().unwrap().iter().filter(|step| step.phase == phase).cloned().collect();
        for step in steps {
            log::debug!("quit: {}", step.name);
            if step.ends_at_second_quit {
                let again = self.asked_again.notified();
                tokio::pin!(again);
                tokio::select! {
                    () = (step.run)(info) => {}
                    () = &mut again => {}
                }
            } else {
                (step.run)(info).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    const INFO: QuitInfo = QuitInfo { exit_code: 0, for_update: false };

    fn recorder() -> (Arc<Mutex<Vec<String>>>, impl Fn(&'static str) -> Box<dyn Fn(QuitInfo) -> BoxFuture<'static, ()> + Send + Sync>) {
        let ran = Arc::new(Mutex::new(Vec::new()));
        let for_steps = ran.clone();
        let step = move |name: &'static str| -> Box<dyn Fn(QuitInfo) -> BoxFuture<'static, ()> + Send + Sync> {
            let ran = for_steps.clone();
            Box::new(move |info: QuitInfo| {
                let ran = ran.clone();
                Box::pin(async move {
                    // (A step that waits, so that the next one starting early would show.)
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    ran.lock().unwrap().push(format!("{name} {}", info.exit_code));
                })
            })
        };
        (ran, step)
    }

    #[tokio::test]
    async fn the_phases_run_in_order_and_their_steps_in_the_order_added() {
        let shutdown = Shutdown::new();
        let (ran, step) = recorder();
        // Added as the modules are installed, whatever their phase.
        shutdown.add(Phase::WillQuit, "discord", step("discord"));
        shutdown.add(Phase::Quit, "replays", step("replays"));
        shutdown.add(Phase::BeforeQuit, "dolphin", step("dolphin"));
        shutdown.add(Phase::WillQuit, "brawlback", step("brawlback"));
        shutdown.add_ending_at_second_quit(Phase::WillQuit, "settings", step("settings"));
        assert_eq!(
            shutdown.order(),
            vec![
                (Phase::BeforeQuit, "dolphin"),
                (Phase::WillQuit, "discord"),
                (Phase::WillQuit, "brawlback"),
                (Phase::WillQuit, "settings"),
                (Phase::Quit, "replays"),
            ]
        );
        assert!(shutdown.begin());
        let info = QuitInfo { exit_code: 3, for_update: false };
        for phase in [Phase::BeforeQuit, Phase::WillQuit, Phase::Quit] {
            shutdown.run(phase, info).await;
        }
        assert_eq!(*ran.lock().unwrap(), ["dolphin 3", "discord 3", "brawlback 3", "settings 3", "replays 3"]);
    }

    #[tokio::test]
    async fn an_updates_install_does_not_wait_for_the_games_dolphin() {
        let shutdown = Shutdown::new();
        let (ran, step) = recorder();
        shutdown.add(Phase::BeforeQuit, "dolphin", step("dolphin"));
        shutdown.add(Phase::WillQuit, "settings", step("settings"));
        let info = QuitInfo { exit_code: 0, for_update: true };
        shutdown.run(Phase::BeforeQuit, info).await;
        shutdown.run(Phase::WillQuit, info).await;
        assert_eq!(*ran.lock().unwrap(), ["settings 0"]);
    }

    #[tokio::test]
    async fn only_the_first_quit_runs_and_a_second_one_ends_the_settings_wait() {
        let shutdown = Arc::new(Shutdown::new());
        let ran = Arc::new(Mutex::new(Vec::<&str>::new()));
        let (for_dolphin, for_settings, for_last) = (ran.clone(), ran.clone(), ran.clone());
        // A quit asked for again while the game's Dolphin closes changes nothing.
        shutdown.add(Phase::BeforeQuit, "dolphin", move |_| {
            let ran = for_dolphin.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                ran.lock().unwrap().push("dolphin closed");
            }
        });
        // A save that never ends (the launcher waits 5 s for it; the second quit ends the wait).
        shutdown.add_ending_at_second_quit(Phase::WillQuit, "settings", move |_| {
            let ran = for_settings.clone();
            async move {
                ran.lock().unwrap().push("settings waiting");
                std::future::pending::<()>().await;
            }
        });
        shutdown.add(Phase::WillQuit, "last", move |_| {
            let ran = for_last.clone();
            async move { ran.lock().unwrap().push("last") }
        });
        assert!(!shutdown.has_begun());
        assert!(shutdown.begin());
        assert!(shutdown.has_begun());
        let running = shutdown.clone();
        let quit = tokio::spawn(async move {
            running.run(Phase::BeforeQuit, INFO).await;
            running.run(Phase::WillQuit, INFO).await;
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        // While the Dolphin closes: nothing new starts, and the wait goes on.
        assert!(!shutdown.begin());
        tokio::time::sleep(Duration::from_millis(250)).await;
        assert_eq!(*ran.lock().unwrap(), ["dolphin closed", "settings waiting"]);
        assert!(!quit.is_finished());
        // While the settings are waited for: the quit goes on at once.
        assert!(!shutdown.begin());
        tokio::time::timeout(Duration::from_secs(5), quit).await.expect("the quit went on").unwrap();
        assert_eq!(*ran.lock().unwrap(), ["dolphin closed", "settings waiting", "last"]);
    }
}
