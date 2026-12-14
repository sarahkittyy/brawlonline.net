//! (launcher/src/replays/replay_indexing_pool/replay_indexing.worker.ts and
//! replay_indexing.worker.interface.ts, with what utils/register_worker.ts does for a worker)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread::JoinHandle;

use ppo_core::Scope;
use serde::Serialize;
use tokio::sync::oneshot;

use crate::replay_format::{read_replay_file_info, ReplayFileInfo};

/// utils/register_worker.ts logs without a scope.
const LOG: Scope = Scope::new("");

/// Parsed file information returned from worker
pub type ParsedFileInfo = ReplayFileInfo;

/// Result of parsing a file - either success or error
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParseFileResult {
    pub success: bool,
    pub filename: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<ParsedFileInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// The worker's `parseReplayFile`.
pub fn parse_replay_file(folder: &str, filename: &str) -> ParseFileResult {
    // Our replay format is not decided yet: list the file with what the filesystem knows.
    // (`readReplayFileInfo` does not fail; what would have thrown is a panic here.)
    match std::panic::catch_unwind(|| read_replay_file_info(folder, filename)) {
        Ok(data) => ParseFileResult { success: true, filename: filename.to_string(), data: Some(data), error: None },
        Err(panic) => {
            let error = panic
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()))
                .unwrap_or_else(|| "the worker failed".to_string());
            ParseFileResult { success: false, filename: filename.to_string(), data: None, error: Some(error) }
        }
    }
}

/// The worker's `parseReplayFileBatch`.
pub fn parse_replay_file_batch(folder: &str, filenames: &[String]) -> Vec<ParseFileResult> {
    let mut results = Vec::with_capacity(filenames.len());

    for filename in filenames {
        let result = parse_replay_file(folder, filename);
        results.push(result);
    }

    results
}

type Job = Box<dyn FnOnce() + Send>;

/// A worker: a thread that parses the files it is given, one call after the other.
pub struct ReplayIndexingWorker {
    worker_name: String,
    jobs: Mutex<Option<mpsc::Sender<Job>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    is_terminated: AtomicBool,
}

/// What a call of a worker that has ended fails with.
const ENDED: &str = "Error: the worker has been terminated";

/// `createReplayIndexingWorker(workerName)`: spawns the worker (`registerWorker`).
pub fn create_replay_indexing_worker(worker_name: &str) -> Result<ReplayIndexingWorker, String> {
    LOG.debug(format!("Spawning worker [{worker_name}]..."));
    let (jobs, queue) = mpsc::channel::<Job>();
    let spawned = std::thread::Builder::new().name(worker_name.to_string()).spawn(move || {
        while let Ok(job) = queue.recv() {
            job();
        }
    });
    match spawned {
        Ok(thread) => Ok(ReplayIndexingWorker {
            worker_name: worker_name.to_string(),
            jobs: Mutex::new(Some(jobs)),
            thread: Mutex::new(Some(thread)),
            is_terminated: AtomicBool::new(false),
        }),
        Err(err) => {
            let text = format!("Error: {err}");
            LOG.error(text.clone());
            Err(text)
        }
    }
}

impl ReplayIndexingWorker {
    /// (After `registerWorker`'s own "spawned successfully": the pool logs between the two.)
    pub(crate) fn spawned(&self) {
        LOG.debug(format!("Worker [{}] spawned successfully", self.worker_name));
    }

    fn post<T: Send + 'static>(&self, work: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
        let (answer, receiver) = oneshot::channel();
        if let Some(jobs) = self.jobs.lock().unwrap().as_ref() {
            let _ = jobs.send(Box::new(move || {
                let _ = answer.send(work());
            }));
        }
        receiver
    }

    pub async fn parse_replay_file(&self, folder: &str, filename: &str) -> Result<ParseFileResult, String> {
        let (folder, filename) = (folder.to_string(), filename.to_string());
        self.post(move || parse_replay_file(&folder, &filename)).await.map_err(|_| ENDED.to_string())
    }

    pub async fn parse_replay_file_batch(&self, folder: &str, filenames: Vec<String>) -> Result<Vec<ParseFileResult>, String> {
        let folder = folder.to_string();
        self.post(move || parse_replay_file_batch(&folder, &filenames)).await.map_err(|_| ENDED.to_string())
    }

    /// `worker.terminate()`, its first half: the worker's `dispose`.
    pub(crate) fn dispose(&self) -> bool {
        // Prevent double termination
        if self.is_terminated.swap(true, Ordering::SeqCst) {
            return false;
        }
        LOG.debug(format!("Disposing worker [{}]...", self.worker_name));
        true
    }

    /// `worker.terminate()`, its second half: the thread ends once the calls it has are done.
    pub(crate) async fn terminate_thread(&self) {
        LOG.debug(format!("Terminating worker thread [{}]...", self.worker_name));
        drop(self.jobs.lock().unwrap().take());
        let thread = self.thread.lock().unwrap().take();
        if let Some(thread) = thread {
            let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        }
    }
}

impl Drop for ReplayIndexingWorker {
    fn drop(&mut self) {
        // The thread ends when its queue does.
        drop(self.jobs.lock().unwrap().take());
    }
}
