//! (launcher/src/replays/replay_indexing_pool/replay_indexing_pool.ts)

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use ppo_core::Scope;
use tokio::sync::watch;

use super::replay_indexing_worker::{create_replay_indexing_worker, ParseFileResult, ReplayIndexingWorker};

const LOG: Scope = Scope::new("replay_indexing_pool");

/// Pool of replay indexing workers for parallel file parsing
pub struct ReplayIndexingPool {
    pool_size: usize,
    workers: Mutex<Vec<Arc<ReplayIndexingWorker>>>,
    /// The batches in flight, by worker (`workerPromises`): a worker's later batch takes the place
    /// of its earlier one, and the first of them to end takes the worker's entry away.
    worker_promises: Mutex<HashMap<usize, watch::Receiver<bool>>>,
    next_worker_index: AtomicUsize,
    is_terminated: AtomicBool,
}

impl ReplayIndexingPool {
    pub fn new(pool_size: usize) -> Self {
        Self {
            pool_size,
            workers: Mutex::new(Vec::new()),
            worker_promises: Mutex::new(HashMap::new()),
            next_worker_index: AtomicUsize::new(0),
            is_terminated: AtomicBool::new(false),
        }
    }

    /// Initialize the worker pool
    pub async fn initialize(&self) -> Result<(), String> {
        LOG.info(format!("Initializing replay indexing pool with {} workers", self.pool_size));

        let created: Vec<Result<ReplayIndexingWorker, String>> =
            (0..self.pool_size).map(|i| create_replay_indexing_worker(&format!("replay-indexing-{i}"))).collect();
        for worker in created.iter().flatten() {
            worker.spawned();
        }
        let mut workers = Vec::new();
        for (i, worker) in created.into_iter().enumerate() {
            match worker {
                Ok(worker) => {
                    LOG.debug(format!("Worker {}/{} created successfully", i + 1, self.pool_size));
                    workers.push(Arc::new(worker));
                }
                Err(err) => LOG.error(format!("Failed to create worker {}/{}: {err}", i + 1, self.pool_size)),
            }
        }
        let count = workers.len();
        *self.workers.lock().unwrap() = workers;

        if count == 0 {
            return Err("Error: Failed to create any workers for the pool".to_string());
        }

        if count < self.pool_size {
            LOG.warn(format!("Only {count}/{} workers created successfully", self.pool_size));
        } else {
            LOG.info(format!("Worker pool initialized with {count} workers"));
        }
        Ok(())
    }

    fn checked_workers(&self) -> Result<Vec<Arc<ReplayIndexingWorker>>, String> {
        if self.is_terminated.load(Ordering::SeqCst) {
            return Err("Error: Worker pool has been terminated".to_string());
        }

        let workers = self.workers.lock().unwrap().clone();
        if workers.is_empty() {
            return Err("Error: No workers available in pool".to_string());
        }
        Ok(workers)
    }

    /// Parse a single replay file using the next available worker
    pub async fn parse_replay_file(&self, folder: &str, filename: &str) -> Result<ParseFileResult, String> {
        let workers = self.checked_workers()?;

        // Get the next worker in round-robin fashion
        let index = self.next_worker_index.load(Ordering::SeqCst) % workers.len();
        self.next_worker_index.store((index + 1) % workers.len(), Ordering::SeqCst);
        workers[index].parse_replay_file(folder, filename).await
    }

    /// Parse multiple replay files in parallel across all workers in the pool.
    /// Files are distributed evenly across workers for optimal parallelization.
    pub async fn parse_replay_file_batch(&self, folder: &str, filenames: &[String]) -> Result<Vec<ParseFileResult>, String> {
        let workers = self.checked_workers()?;

        if filenames.is_empty() {
            return Ok(Vec::new());
        }

        // If we have only one worker or very few files, just use a single worker
        if workers.len() == 1 || filenames.len() <= 3 {
            return workers[0].parse_replay_file_batch(folder, filenames.to_vec()).await;
        }

        // Distribute files across workers in round-robin fashion
        let mut worker_batches: Vec<Vec<String>> = vec![Vec::new(); workers.len()];
        for (index, filename) in filenames.iter().enumerate() {
            worker_batches[index % workers.len()].push(filename.clone());
        }

        // Filter out empty batches
        let non_empty_batches: Vec<(usize, Vec<String>)> =
            worker_batches.into_iter().enumerate().filter(|(_, batch)| !batch.is_empty()).collect();

        LOG.debug(format!(
            "Distributing {} files across {} workers ({} files each)",
            filenames.len(),
            non_empty_batches.len(),
            non_empty_batches.iter().map(|(_, batch)| batch.len().to_string()).collect::<Vec<_>>().join(", "),
        ));

        // Parse batches in parallel
        let parses = non_empty_batches.into_iter().map(|(worker_index, batch)| {
            let worker = workers[worker_index].clone();
            let (done, in_flight) = watch::channel(false);
            self.worker_promises.lock().unwrap().insert(worker_index, in_flight);
            async move {
                let results = worker.parse_replay_file_batch(folder, batch).await;
                self.worker_promises.lock().unwrap().remove(&worker_index);
                let _ = done.send(true);
                results
            }
        });
        let results = futures::future::join_all(parses).await;

        // Flatten results maintaining original order
        // We need to reconstruct the order since files were distributed round-robin
        let mut result_map: HashMap<String, ParseFileResult> = HashMap::new();
        for batch in results {
            for result in batch? {
                result_map.insert(result.filename.clone(), result);
            }
        }

        Ok(filenames.iter().filter_map(|filename| result_map.get(filename).cloned()).collect())
    }

    /// Get the number of workers in the pool
    pub fn get_pool_size(&self) -> usize {
        self.workers.lock().unwrap().len()
    }

    /// Terminate all workers in the pool
    pub async fn terminate(&self) {
        if self.is_terminated.swap(true, Ordering::SeqCst) {
            return;
        }

        LOG.info("Terminating worker pool...");

        // Wait for any in-flight operations to complete
        let in_flight: Vec<watch::Receiver<bool>> = self.worker_promises.lock().unwrap().values().cloned().collect();
        if !in_flight.is_empty() {
            LOG.debug(format!("Waiting for {} in-flight operations to complete...", in_flight.len()));
            for mut operation in in_flight {
                let _ = operation.wait_for(|done| *done).await;
            }
        }

        // Terminate all workers
        let workers = self.workers.lock().unwrap().clone();
        let disposed: Vec<bool> = workers.iter().map(|worker| worker.dispose()).collect();
        for (worker, disposed) in workers.iter().zip(&disposed) {
            if *disposed {
                worker.terminate_thread().await;
            }
        }
        for index in 0..workers.len() {
            LOG.debug(format!("Worker {} terminated", index + 1));
        }

        self.workers.lock().unwrap().clear();
        LOG.info("Worker pool terminated");
    }
}

/// `os.cpus().length`.
pub fn cpu_count() -> usize {
    std::thread::available_parallelism().map(usize::from).unwrap_or(1)
}

/// Create a replay indexing pool with optimal size based on CPU cores.
/// Uses (cores - 1) to leave one core for main thread and database operations,
/// with a minimum of 1 and maximum of 4 workers.
pub fn create_replay_indexing_pool() -> ReplayIndexingPool {
    create_replay_indexing_pool_for(cpu_count())
}

pub(crate) fn create_replay_indexing_pool_for(cpu_count: usize) -> ReplayIndexingPool {
    // Use cores - 1, but at least 1 and at most 4 workers
    let pool_size = cpu_count.saturating_sub(1).clamp(1, 4);
    LOG.info(format!("Creating replay indexing pool (CPU cores: {cpu_count}, pool size: {pool_size})"));
    ReplayIndexingPool::new(pool_size)
}
