//! The highlight detector and the replay stats off the launcher's async tasks (DESIGN.md §1).
//!
//! Port of launcher/src/replays/highlights/highlights.worker.ts and highlights.worker.interface.ts.
//! The original is a worker_threads worker made on demand and ended after two idle minutes; here
//! each call runs on one of the runtime's blocking threads, so there is nothing to start, to fail
//! to start, or to end.

use super::analyze_replay::{analyze_replay, AnalyzeOptions};
use super::replay_frames::ReadTimelineError;
use super::types::ReplayHighlights;
use crate::stats::brawl_stats::{read_stats, Stats};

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

async fn off_thread<T: Send + 'static>(job: impl FnOnce() -> Result<T, ReadTimelineError> + Send + 'static) -> Result<T, WorkerError> {
    match tokio::task::spawn_blocking(job).await {
        Ok(result) => result.map_err(WorkerError::Read),
        Err(err) => Err(WorkerError::Broken(err.to_string())),
    }
}

/// `worker.analyzeReplay(fullPath, options)`.
pub async fn analyze_replay_off_thread(full_path: String, options: AnalyzeOptions) -> Result<ReplayHighlights, WorkerError> {
    off_thread(move || analyze_replay(&full_path, &options)).await
}

/// `worker.calculateStats(fullPath)`.
pub async fn calculate_stats(full_path: String) -> Result<Stats, WorkerError> {
    off_thread(move || read_stats(&full_path)).await
}
