//! The highlight detector and the replay stats off the launcher's async tasks (DESIGN.md §1).
//!
//! Port of launcher/src/replays/highlights/highlights.worker.ts and highlights.worker.interface.ts,
//! with what utils/register_worker.ts does for a worker: a thread of its own ("highlights") that
//! runs the calls it is given one after the other, made on demand by the highlight service and
//! ended after two idle minutes or at the quit, with register_worker's log lines.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use ppo_core::Scope;
use tokio::sync::oneshot;

use super::analyze_replay::{analyze_replay, AnalyzeOptions};
use super::replay_frames::ReadTimelineError;
use super::types::ReplayHighlights;
use crate::stats::brawl_stats::{read_stats, Stats};

/// utils/register_worker.ts logs without a scope.
const LOG: Scope = Scope::new("");

/// The worker's name (`registerWorker("highlights", ...)`).
pub const WORKER_NAME: &str = "highlights";

/// What a call fails with: the worker's error as it reached the main thread (its message), or that
/// the call itself broke (a panic of the port).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerError {
    Read(ReadTimelineError),
    Broken(String),
}

impl WorkerError {
    /// `err.message`.
    pub fn message(&self) -> &str {
        match self {
            WorkerError::Read(e) => e.message(),
            WorkerError::Broken(text) => text,
        }
    }
}

impl std::fmt::Display for WorkerError {
    /// `String(err)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Error: {}", self.message())
    }
}

impl std::error::Error for WorkerError {}

fn panic_text(panic: Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()))
        .unwrap_or_else(|| "the worker failed".to_string())
}

type Job = Box<dyn FnOnce() + Send>;

/// The worker: a thread that runs the calls it is given, one after the other.
pub struct HighlightsWorker {
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    is_terminated: AtomicBool,
}

/// What a call of a worker that has ended fails with.
const ENDED: &str = "the worker has been terminated";

/// `createHighlightsWorker()`: spawns the worker (`registerWorker`). `fail` stands for a worker
/// that cannot start (for the tests: the system refusing a thread cannot be asked for); its text is
/// the error's message.
pub fn create_highlights_worker(fail: Option<&str>) -> Result<HighlightsWorker, String> {
    LOG.debug(format!("Spawning worker [{WORKER_NAME}]..."));
    let (jobs, queue) = mpsc::channel::<Job>();
    let spawned = match fail {
        Some(message) => Err(std::io::Error::other(message.to_string())),
        None => std::thread::Builder::new().name(WORKER_NAME.to_string()).spawn(move || {
            while let Ok(job) = queue.recv() {
                job();
            }
        }),
    };
    match spawned {
        Ok(thread) => {
            LOG.debug(format!("Worker [{WORKER_NAME}] spawned successfully"));
            Ok(HighlightsWorker { jobs: Mutex::new(Some(jobs)), thread: Mutex::new(Some(thread)), is_terminated: AtomicBool::new(false) })
        }
        Err(err) => {
            // log.error(err); throw err
            let text = format!("Error: {err}");
            LOG.error(text.clone());
            Err(text)
        }
    }
}

impl HighlightsWorker {
    async fn post<T: Send + 'static>(&self, work: impl FnOnce() -> Result<T, ReadTimelineError> + Send + 'static) -> Result<T, WorkerError> {
        let (answer, receiver) = oneshot::channel();
        if let Some(jobs) = self.jobs.lock().unwrap().as_ref() {
            let _ = jobs.send(Box::new(move || {
                let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                    Ok(result) => result.map_err(WorkerError::Read),
                    Err(panic) => Err(WorkerError::Broken(panic_text(panic))),
                };
                let _ = answer.send(result);
            }));
        }
        receiver.await.unwrap_or_else(|_| Err(WorkerError::Broken(ENDED.to_string())))
    }

    /// `worker.analyzeReplay(fullPath, options)`.
    pub async fn analyze_replay(&self, full_path: String, options: AnalyzeOptions) -> Result<ReplayHighlights, WorkerError> {
        self.post(move || analyze_replay(&full_path, &options)).await
    }

    /// `worker.calculateStats(fullPath)`.
    pub async fn calculate_stats(&self, full_path: String) -> Result<Stats, WorkerError> {
        self.post(move || read_stats(&full_path)).await
    }

    /// `worker.terminate()` (register_worker's `terminateWorker`): once; the thread ends when the
    /// calls it has are done.
    pub async fn terminate(&self) {
        // Prevent double termination
        if self.is_terminated.swap(true, Ordering::SeqCst) {
            return;
        }
        LOG.debug(format!("Disposing worker [{WORKER_NAME}]..."));
        // await registeredWorker.dispose(): a call of the worker's, answered after those before it.
        let _ = self.post(|| Ok(())).await;
        LOG.debug(format!("Terminating worker thread [{WORKER_NAME}]..."));
        drop(self.jobs.lock().unwrap().take());
        let thread = self.thread.lock().unwrap().take();
        if let Some(thread) = thread {
            let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        }
    }
}

impl Drop for HighlightsWorker {
    fn drop(&mut self) {
        // The thread ends when its queue does.
        drop(self.jobs.lock().unwrap().take());
    }
}

/// What the original's service does without a worker ("finding them on the main thread"): here on
/// one of the runtime's blocking threads.
async fn on_this_side<T: Send + 'static>(job: impl FnOnce() -> Result<T, ReadTimelineError> + Send + 'static) -> Result<T, WorkerError> {
    match tokio::task::spawn_blocking(job).await {
        Ok(result) => result.map_err(WorkerError::Read),
        Err(err) => Err(WorkerError::Broken(err.to_string())),
    }
}

/// `worker ? worker.analyzeReplay(fullPath, options) : analyzeReplay(fullPath, options)`.
pub async fn analyze_replay_in(worker: Option<&HighlightsWorker>, full_path: String, options: AnalyzeOptions) -> Result<ReplayHighlights, WorkerError> {
    match worker {
        Some(worker) => worker.analyze_replay(full_path, options).await,
        None => on_this_side(move || analyze_replay(&full_path, &options)).await,
    }
}

/// `worker ? worker.calculateStats(fullPath) : readStats(fullPath)`.
pub async fn calculate_stats_in(worker: Option<&HighlightsWorker>, full_path: String) -> Result<Stats, WorkerError> {
    match worker {
        Some(worker) => worker.calculate_stats(full_path).await,
        None => on_this_side(move || read_stats(&full_path)).await,
    }
}
