//! For tests that need a TCP connection of this computer to itself (a stand-in server on 127.0.0.1 that the
//! code under test reaches over TCP, or a listener of the product's own).
//!
//! On the PC the launcher is developed on, connections of this computer to itself stop getting through for
//! stretches of seconds to minutes, now and then and also when the PC is idle: every program's (plain
//! Python too), to 127.0.0.1, ::1 and the PC's own network address alike, to a listener open for an hour as
//! to one just opened, every try in the stretch (measured 2026-12-14: each connect given 0.5 s failed for
//! minutes on end; outside such a stretch 0 of 750 failed). What starts one, measured 2026-12-15 with Node:
//! a few thousand connections to 127.0.0.1 in a few seconds, from any process (3,621 in 2 s to a listener
//! that answers, or a loop of connects to a port nothing listens on): after that connections stop getting
//! through for about 20 to 25 s, and churn going on (tests of other crates connecting case after case)
//! keeps it going; 1 to 30 connects at a time did not start one. A connection the system gives up on takes 21 s
//! (WSAETIMEDOUT); a client with a shorter connect timeout fails sooner. A named pipe is not affected: a
//! test that only needs "a server the code talks to" is better behind one (ppo-http's `socketPath`). Where
//! TCP itself is what is tested, or the product itself listens on TCP, a test is made dependable here:
//!
//! * a watcher in the test process tries a connection to a listener of its own every 200 ms (0.5 s each; a
//!   new listener after a try that did not get through;
//!   one that gets through is made in well under a millisecond), and notes when one did not get through;
//! * [`again_when_held_up`] runs a test case, and when it fails runs it again only if the watcher saw a
//!   connection not get through while it ran (or one does not get through right after), once connections
//!   get through again. Every run again is counted and printed with the failure it follows (on stderr,
//!   past the test harness' capture, so a passing run shows it too). A case that fails while connections
//!   get through fails at once, and so does one that still fails after [`AGAIN`] runs again: a real
//!   difference is never hidden, only a run in which the system kept connections away is not counted.

use std::future::Future;
use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long the watcher's try gives a connection to get through.
pub const LIMIT: Duration = Duration::from_millis(500);
/// How often the watcher tries.
const EVERY: Duration = Duration::from_millis(200);
/// How many times a case is run again at most.
pub const AGAIN: usize = 3;
/// How long a run again waits at most for connections to get through (the stretches seen lasted up to
/// about eight minutes).
pub const WAIT: Duration = Duration::from_secs(600);
/// How long connections must have got through before a case is run again. A stretch is not one block:
/// on 2026-12-14 from 23:13 to 23:17 tries failed with gaps of a few seconds between, and a golden
/// script run again after 2 s without a failure was held up again in each of its 3 runs.
const SETTLED: Duration = Duration::from_secs(30);

struct Watch {
    /// The watcher's listener's address (a new listener after a try that did not get through).
    address: Mutex<SocketAddr>,
    /// When a try did not get through (when it was started).
    failed: Mutex<Vec<Instant>>,
    /// When the last try that got through was started.
    through: Mutex<Option<Instant>>,
}

/// A listener on 127.0.0.1 whose connections the watcher takes itself (`drain`), no thread of its own.
fn watcher_listener() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the loopback watcher's listener");
    listener.set_nonblocking(true).expect("the loopback watcher's listener, not blocking");
    let address = listener.local_addr().unwrap();
    (listener, address)
}

/// Takes and closes the connections waiting on `listener`.
fn drain(listener: &TcpListener) {
    while let Ok((connection, _)) = listener.accept() {
        drop(connection);
    }
}

fn watch() -> &'static Watch {
    static WATCH: OnceLock<&'static Watch> = OnceLock::new();
    WATCH.get_or_init(|| {
        let (mut listener, address) = watcher_listener();
        let watch: &'static Watch =
            Box::leak(Box::new(Watch { address: Mutex::new(address), failed: Mutex::default(), through: Mutex::default() }));
        std::thread::spawn(move || loop {
            let started = Instant::now();
            let address = *watch.address.lock().unwrap();
            if gets_through(address, LIMIT) {
                *watch.through.lock().unwrap() = Some(started);
                drain(&listener);
            } else {
                watch.failed.lock().unwrap().push(started);
                // A listener that a stretch held connections to keeps them half open, and on Windows every
                // later connection to it failed too, for as long as the test ran (2026-12-19: 8 tests of
                // ppo-brawlback waited for connections to get through until nextest stopped them at 10
                // minutes, each with a dozen half-open connections to its listener, while a new process'
                // connections got through). The next try goes to a new listener.
                (listener, *watch.address.lock().unwrap()) = watcher_listener();
            }
            std::thread::sleep(EVERY.saturating_sub(started.elapsed()));
        });
        watch
    })
}

/// Whether a TCP connection to `address` gets through within `limit` (it is closed at once).
pub fn gets_through(address: SocketAddr, limit: Duration) -> bool {
    TcpStream::connect_timeout(&address, limit).is_ok()
}

/// Starts the watcher (once per process) and answers now: a case's start for [`held_up_since`].
pub fn start() -> Instant {
    watch();
    Instant::now()
}

/// Whether a connection of this computer to itself did not get through at some time since `since`, by the
/// watcher's tries, or does not get through now.
pub fn held_up_since(since: Instant) -> bool {
    let watch = watch();
    let seen = watch.failed.lock().unwrap().iter().any(|at| *at + LIMIT >= since);
    let address = *watch.address.lock().unwrap();
    seen || !gets_through(address, LIMIT)
}

/// Waits until connections have got through for [`SETTLED`] (at most `max`). Whether they did.
pub fn wait_until_through(max: Duration) -> bool {
    let watch = watch();
    let began = Instant::now();
    loop {
        let last_failure = watch.failed.lock().unwrap().last().copied();
        let through = *watch.through.lock().unwrap();
        // A try got through after the last that did not, and none failed lately.
        let through_since = match (through, last_failure) {
            (Some(through), Some(failed)) => through > failed,
            (Some(_), None) => true,
            (None, _) => false,
        };
        if through_since && last_failure.is_none_or(|failed| failed.elapsed() >= SETTLED) {
            return true;
        }
        if began.elapsed() >= max {
            return false;
        }
        std::thread::sleep(EVERY);
    }
}

/// A line on stderr that the test harness does not capture (the `eprintln!` macro's output it does).
pub fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    let text = payload.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned());
    short(&text.unwrap_or_else(|| "(a panic without text)".to_owned()))
}

/// The first 400 characters of a failure's text, for the line printed.
fn short(text: &str) -> String {
    match text.char_indices().nth(400) {
        Some((at, _)) => format!("{} [...]", &text[..at]),
        None => text.to_owned(),
    }
}

/// Runs `case` (a whole test, made anew each run) and, when it fails, again only as the module says: the
/// watcher saw a connection of this computer to itself not get through while it ran. `test` names it in the
/// lines printed.
pub async fn again_when_held_up<F, Fut>(test: &str, case: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
{
    again_when(test, case, held_up_since, |max| async move { tokio::task::spawn_blocking(move || wait_until_through(max)).await.unwrap_or(false) }).await
}

/// A future whose panic is its answer (`futures`' `catch_unwind`, which this crate does not have): a case
/// need not be `Send` or `'static`, as a task would have to be.
struct CatchUnwind<F: Future>(std::pin::Pin<Box<F>>);

impl<F: Future> Future for CatchUnwind<F> {
    type Output = Result<F::Output, Box<dyn std::any::Any + Send>>;
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
        let inner = self.0.as_mut();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.poll(cx))) {
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Ok(std::task::Poll::Ready(value)) => std::task::Poll::Ready(Ok(value)),
            Err(failure) => std::task::Poll::Ready(Err(failure)),
        }
    }
}

/// [`again_when_held_up`] with the watcher's answers given (its own tests).
async fn again_when<F, Fut, H, W, WF>(test: &str, mut case: F, held_up: H, wait: W)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = ()>,
    H: Fn(Instant) -> bool,
    W: Fn(Duration) -> WF,
    WF: Future<Output = bool>,
{
    let mut again = 0;
    loop {
        let started = start();
        let failure = match (CatchUnwind(Box::pin(case()))).await {
            Ok(()) => {
                if again > 0 {
                    say(&format!("{test}: passed when run again ({again} {} run again because connections to 127.0.0.1 did not get through)", if again == 1 { "time" } else { "times" }));
                }
                return;
            }
            Err(failure) => failure,
        };
        if !held_up(started) {
            std::panic::resume_unwind(failure);
        }
        if again == AGAIN {
            say(&format!("{test}: failed again while connections to 127.0.0.1 did not get through; not run again after {AGAIN} times"));
            std::panic::resume_unwind(failure);
        }
        again += 1;
        say(&format!(
            "{test}: a connection of this computer to itself did not get through during this run, which failed with: {}; running it again once connections get through ({again} of {AGAIN})",
            panic_text(failure.as_ref())
        ));
        if !wait(WAIT).await {
            say(&format!("{test}: connections to 127.0.0.1 did not get through for {} s; not run again", WAIT.as_secs()));
            std::panic::resume_unwind(failure);
        }
    }
}

/// One case of a test that compares many: runs `case` and, when `failed` finds a difference in what it gave
/// (its text: why), runs it again by the same rule as [`again_when_held_up`]. Answers the last run's result,
/// which the test then compares as it would have (a difference left is the test's to report).
pub async fn checked_again_when_held_up<T, F, Fut>(what: &str, mut case: F, failed: impl Fn(&T) -> Option<String>) -> T
where
    F: FnMut() -> Fut,
    Fut: Future<Output = T>,
{
    let mut again = 0;
    loop {
        let started = start();
        let result = case().await;
        let Some(why) = failed(&result) else {
            if again > 0 {
                say(&format!("{what}: the same when run again ({again} {} run again because connections to 127.0.0.1 did not get through)", if again == 1 { "time" } else { "times" }));
            }
            return result;
        };
        if again == AGAIN || !tokio::task::spawn_blocking(move || held_up_since(started)).await.unwrap_or(false) {
            return result;
        }
        again += 1;
        say(&format!(
            "{what}: a connection of this computer to itself did not get through during this run, which differed: {}; running it again once connections get through ({again} of {AGAIN})",
            short(&why)
        ));
        if !tokio::task::spawn_blocking(|| wait_until_through(WAIT)).await.unwrap_or(false) {
            say(&format!("{what}: connections to 127.0.0.1 did not get through for {} s; not run again", WAIT.as_secs()));
            return result;
        }
    }
}

/// [`again_when_held_up`] for a test that is not async.
pub fn again_when_held_up_blocking(test: &str, mut case: impl FnMut()) {
    let mut again = 0;
    loop {
        let started = start();
        let failure = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut case)) {
            Ok(()) => {
                if again > 0 {
                    say(&format!("{test}: passed when run again ({again} {} run again because connections to 127.0.0.1 did not get through)", if again == 1 { "time" } else { "times" }));
                }
                return;
            }
            Err(failure) => failure,
        };
        if !held_up_since(started) {
            std::panic::resume_unwind(failure);
        }
        if again == AGAIN {
            say(&format!("{test}: failed again while connections to 127.0.0.1 did not get through; not run again after {AGAIN} times"));
            std::panic::resume_unwind(failure);
        }
        again += 1;
        say(&format!(
            "{test}: a connection of this computer to itself did not get through during this run, which failed with: {}; running it again once connections get through ({again} of {AGAIN})",
            panic_text(failure.as_ref())
        ));
        if !wait_until_through(WAIT) {
            say(&format!("{test}: connections to 127.0.0.1 did not get through for {} s; not run again", WAIT.as_secs()));
            std::panic::resume_unwind(failure);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    async fn runs(fail_first: usize, held_up: bool) -> (usize, bool) {
        let count = Arc::new(AtomicUsize::new(0));
        let counting = count.clone();
        let outcome = tokio::spawn(async move {
            again_when(
                "(loopback's own test, failing on purpose)",
                move || {
                    let n = counting.fetch_add(1, Ordering::SeqCst);
                    async move { assert!(n >= fail_first, "run {n} fails") }
                },
                move |_| held_up,
                |_| async { true },
            )
            .await
        })
        .await;
        (count.load(Ordering::SeqCst), outcome.is_ok())
    }

    /// A failure is run again only when connections were held up, and at most AGAIN times.
    #[tokio::test]
    async fn a_case_is_run_again_only_when_connections_were_held_up() {
        assert_eq!(runs(0, true).await, (1, true));
        assert_eq!(runs(1, false).await, (1, false));
        assert_eq!(runs(1, true).await, (2, true));
        assert_eq!(runs(AGAIN, true).await, (AGAIN + 1, true));
        assert_eq!(runs(AGAIN + 1, true).await, (AGAIN + 1, false));
    }

    #[test]
    fn the_watchers_listener_can_be_reached() {
        start();
        assert!(wait_until_through(Duration::from_secs(600)));
    }
}
