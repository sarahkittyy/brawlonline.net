//! maker_process.test.ts, and the port's own check of the same with a real process (the stand-in).

use ppo_dolphin::maker_process::{end_maker, kill_makers_now, makers_running, track_maker, MakerChild, SpawnedMaker, MAKER_END_GRACE_MS};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const STAND_IN: &str = env!("CARGO_BIN_EXE_ppo-dolphin-stand-in");

/// The makers' list is the process's (as the module's `running` Set is): one test at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

type Listener = Box<dyn FnOnce() + Send>;

/// A maker's process that ends on the signals in `ends_on` (none: it ignores SIGTERM, as a stuck one did).
struct FakeMaker {
    ends_on: Vec<&'static str>,
    exit_code: Mutex<Option<i64>>,
    signal_code: Mutex<Option<String>>,
    signals: Mutex<Vec<String>>,
    on_exit: Mutex<Vec<Listener>>,
}

impl FakeMaker {
    fn new(ends_on: &[&'static str]) -> Arc<Self> {
        Arc::new(Self {
            ends_on: ends_on.to_vec(),
            exit_code: Mutex::new(None),
            signal_code: Mutex::new(None),
            signals: Mutex::new(Vec::new()),
            on_exit: Mutex::new(Vec::new()),
        })
    }

    fn signals(&self) -> Vec<String> {
        self.signals.lock().unwrap().clone()
    }

    /// `emit("exit")`: the listeners once.
    fn emit_exit(&self) {
        let listeners = std::mem::take(&mut *self.on_exit.lock().unwrap());
        for listener in listeners {
            listener();
        }
    }
}

impl MakerChild for FakeMaker {
    fn pid(&self) -> Option<u32> {
        Some(4242)
    }
    fn exit_code(&self) -> Option<i64> {
        *self.exit_code.lock().unwrap()
    }
    fn signal_code(&self) -> Option<String> {
        self.signal_code.lock().unwrap().clone()
    }
    fn kill(&self, signal: &str) -> bool {
        self.signals.lock().unwrap().push(signal.to_owned());
        if self.ends_on.contains(&signal) {
            *self.signal_code.lock().unwrap() = Some(signal.to_owned());
            self.emit_exit();
        }
        true
    }
    fn once_exit(&self, listener: Listener) {
        self.on_exit.lock().unwrap().push(listener);
    }
    fn once_error(&self, _listener: Listener) {}
}

/// `vi.fn()` of the log: the lines it got.
fn log_spy() -> (Arc<Mutex<Vec<String>>>, impl Fn(&str) + Send + Sync + 'static) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let into = lines.clone();
    (lines, move |m: &str| into.lock().unwrap().push(m.to_owned()))
}

/// `vi.advanceTimersByTime(ms)`, and the timers' tasks run.
async fn advance(ms: u64) {
    tokio::time::advance(Duration::from_millis(ms)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
}

mod snapshot_maker_processes {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn kills_a_maker_that_ignores_sigterm_once_the_grace_is_over() {
        let _one = ONE_AT_A_TIME.lock().await;
        let child = FakeMaker::new(&["SIGKILL"]);
        let (log, spy) = log_spy();
        end_maker(child.clone(), spy, MAKER_END_GRACE_MS);
        assert_eq!(child.signals(), ["SIGTERM"]);
        advance(MAKER_END_GRACE_MS - 1).await;
        assert_eq!(child.signals(), ["SIGTERM"]);
        advance(1).await;
        assert_eq!(child.signals(), ["SIGTERM", "SIGKILL"]);
        assert_eq!(log.lock().unwrap().len(), 1);
        // (The line itself, as the original words it.)
        assert_eq!(log.lock().unwrap()[0], "A game switch snapshot maker (pid 4242) did not end 5000 ms after it was asked to: killed");
        kill_makers_now();
    }

    #[tokio::test(start_paused = true)]
    async fn leaves_a_maker_that_ended_on_sigterm_alone() {
        let _one = ONE_AT_A_TIME.lock().await;
        let child = FakeMaker::new(&["SIGTERM", "SIGKILL"]);
        let (log, spy) = log_spy();
        end_maker(child.clone(), spy, MAKER_END_GRACE_MS);
        advance(MAKER_END_GRACE_MS * 2).await;
        assert_eq!(child.signals(), ["SIGTERM"]);
        assert!(log.lock().unwrap().is_empty());
        kill_makers_now();
    }

    #[tokio::test(start_paused = true)]
    async fn sends_nothing_to_a_maker_that_already_ended() {
        let _one = ONE_AT_A_TIME.lock().await;
        let child = FakeMaker::new(&[]);
        *child.exit_code.lock().unwrap() = Some(0);
        let (_log, spy) = log_spy();
        end_maker(child.clone(), spy, MAKER_END_GRACE_MS);
        advance(MAKER_END_GRACE_MS * 2).await;
        assert!(child.signals().is_empty());
        kill_makers_now();
    }

    #[tokio::test(start_paused = true)]
    async fn kills_the_makers_still_running_when_the_launcher_quits_not_those_that_ended() {
        let _one = ONE_AT_A_TIME.lock().await;
        let stuck = FakeMaker::new(&["SIGKILL"]);
        let done = FakeMaker::new(&["SIGKILL"]);
        track_maker(stuck.clone());
        track_maker(done.clone());
        assert_eq!(makers_running(), 2);
        *done.exit_code.lock().unwrap() = Some(0);
        done.emit_exit();
        assert_eq!(makers_running(), 1);
        kill_makers_now();
        assert_eq!(stuck.signals(), ["SIGKILL"]);
        assert!(done.signals().is_empty());
        assert_eq!(makers_running(), 0);
        kill_makers_now();
    }
}

/// The port's own: the same with the stand-in as the maker (`--sleep`: it runs a minute unless ended), through
/// node_spawn as the manager starts a maker.
mod a_real_maker {
    use super::*;
    use ppo_common::node_spawn::{self, NodeSpawnOptions, NodeStdio};

    fn start() -> Arc<SpawnedMaker> {
        let options = NodeSpawnOptions { stdio: [NodeStdio::Ignore; 3], windows_hide: true, ..Default::default() };
        let child = node_spawn::spawn(STAND_IN, &["--sleep".into(), "60000".into(), "--".into()], &options).unwrap();
        SpawnedMaker::start(child)
    }

    async fn ended(maker: &SpawnedMaker) -> (Option<i64>, Option<String>) {
        let exit = tokio::time::timeout(Duration::from_secs(60), maker.wait()).await.expect("the maker ended").expect("its exit");
        (exit.code, exit.signal)
    }

    #[tokio::test]
    async fn the_quit_kills_a_tracked_maker_and_forgets_it() {
        let _one = ONE_AT_A_TIME.lock().await;
        let maker = start();
        track_maker(maker.clone());
        assert_eq!(makers_running(), 1);
        assert_eq!((maker.exit_code(), maker.signal_code()), (None, None));
        kill_makers_now();
        assert_eq!(makers_running(), 0);
        assert_eq!(ended(&maker).await, (None, Some("SIGKILL".to_owned())));
    }

    #[tokio::test]
    async fn an_ended_maker_leaves_the_list_and_its_end_sends_nothing() {
        let _one = ONE_AT_A_TIME.lock().await;
        let maker = start();
        track_maker(maker.clone());
        let (log, spy) = log_spy();
        // SIGTERM: TerminateProcess on Windows, a signal the stand-in does not catch elsewhere.
        end_maker(maker.clone(), spy, 200);
        assert_eq!(ended(&maker).await, (None, Some("SIGTERM".to_owned())));
        for _ in 0..50 {
            if makers_running() == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(makers_running(), 0);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(log.lock().unwrap().is_empty());
        // Nothing is sent to it now.
        assert!(!maker.kill("SIGKILL"));
        kill_makers_now();
    }
}
