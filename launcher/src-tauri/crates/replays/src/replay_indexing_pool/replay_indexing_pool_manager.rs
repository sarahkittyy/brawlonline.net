//! (launcher/src/replays/replay_indexing_pool/replay_indexing_pool_manager.ts)

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use ppo_core::Scope;
use tokio::task::JoinHandle;

use super::replay_indexing_pool::{cpu_count, create_replay_indexing_pool_for, ReplayIndexingPool};
use super::replay_indexing_worker::ParseFileResult;

const LOG: Scope = Scope::new("replay_indexing_pool_manager");

/// 5 minutes of inactivity before shutting down workers
const IDLE_TIMEOUT_MS: u64 = 5 * 60 * 1000;

#[derive(Default)]
struct State {
    pool: Option<Arc<ReplayIndexingPool>>,
    idle_timer: Option<JoinHandle<()>>,
    is_shutting_down: bool,
}

/// Manager for the replay indexing pool that implements lazy initialization
/// and automatic shutdown after idle timeout to save resources.
pub struct ReplayIndexingPoolManager {
    state: Mutex<State>,
    /// `os.cpus().length`.
    cpu_count: usize,
    this: Weak<ReplayIndexingPoolManager>,
}

impl ReplayIndexingPoolManager {
    /// Get or create the worker pool (lazy initialization)
    async fn ensure_pool(&self) -> Result<Arc<ReplayIndexingPool>, String> {
        // Clear any pending idle timer since we're about to use the pool
        self.clear_idle_timer();

        // If pool exists and is healthy, return it
        let is_shutting_down = {
            let state = self.state.lock().unwrap();
            if let (Some(pool), false) = (&state.pool, state.is_shutting_down) {
                return Ok(pool.clone());
            }
            state.is_shutting_down
        };

        // If shutdown is in progress, wait for it to complete
        if is_shutting_down {
            LOG.debug("Waiting for pool shutdown to complete before creating new pool");
            // Wait a bit for shutdown to complete (this should be rare)
            tokio::time::sleep(Duration::from_millis(100)).await;
            let state = self.state.lock().unwrap();
            if let (Some(pool), false) = (&state.pool, state.is_shutting_down) {
                return Ok(pool.clone());
            }
        }

        // Create new pool
        LOG.info("Creating worker pool on-demand");
        let pool = Arc::new(create_replay_indexing_pool_for(self.cpu_count));
        pool.initialize().await?;
        self.state.lock().unwrap().pool = Some(pool.clone());
        Ok(pool)
    }

    /// Schedule automatic shutdown of idle workers
    fn schedule_idle_shutdown(&self) {
        self.clear_idle_timer();

        let this = self.this.clone();
        let timer = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(IDLE_TIMEOUT_MS)).await;
            let Some(this) = this.upgrade() else {
                return;
            };
            let idle = {
                let mut state = this.state.lock().unwrap();
                // (The timer has fired: it is no longer one to clear.)
                state.idle_timer = None;
                state.pool.is_some() && !state.is_shutting_down
            };
            if idle {
                LOG.info(format!("Worker pool idle for {}s, shutting down to save resources", IDLE_TIMEOUT_MS / 1000));
                this.shutdown_pool().await;
            }
        });
        self.state.lock().unwrap().idle_timer = Some(timer);
    }

    /// Clear the idle shutdown timer
    fn clear_idle_timer(&self) {
        if let Some(timer) = self.state.lock().unwrap().idle_timer.take() {
            timer.abort();
        }
    }

    /// Shutdown the worker pool
    async fn shutdown_pool(&self) {
        let pool = {
            let mut state = self.state.lock().unwrap();
            match (&state.pool, state.is_shutting_down) {
                (Some(pool), false) => {
                    let pool = pool.clone();
                    state.is_shutting_down = true;
                    pool
                }
                _ => return,
            }
        };
        self.clear_idle_timer();

        pool.terminate().await;
        let mut state = self.state.lock().unwrap();
        state.pool = None;
        state.is_shutting_down = false;
    }

    /// Parse a single replay file.
    /// Creates worker pool on-demand if needed, schedules shutdown after idle timeout.
    pub async fn parse_replay_file(&self, folder: &str, filename: &str) -> Result<ParseFileResult, String> {
        let parsed = async {
            let pool = self.ensure_pool().await?;
            let result = pool.parse_replay_file(folder, filename).await?;
            self.schedule_idle_shutdown();
            Ok(result)
        }
        .await;
        if let Err(err) = &parsed {
            LOG.error(format!("Error parsing replay file: {err}"));
        }
        parsed
    }

    /// Parse multiple replay files in parallel.
    /// Creates worker pool on-demand if needed, schedules shutdown after idle timeout.
    pub async fn parse_replay_file_batch(&self, folder: &str, filenames: &[String]) -> Result<Vec<ParseFileResult>, String> {
        let parsed = async {
            let pool = self.ensure_pool().await?;
            let results = pool.parse_replay_file_batch(folder, filenames).await?;
            self.schedule_idle_shutdown();
            Ok(results)
        }
        .await;
        if let Err(err) = &parsed {
            LOG.error(format!("Error parsing replay file batch: {err}"));
        }
        parsed
    }

    /// Get the current pool size (0 if no pool exists)
    pub fn get_pool_size(&self) -> usize {
        self.state.lock().unwrap().pool.as_ref().map_or(0, |pool| pool.get_pool_size())
    }

    /// Check if pool is currently active
    pub fn is_pool_active(&self) -> bool {
        let state = self.state.lock().unwrap();
        state.pool.is_some() && !state.is_shutting_down
    }

    /// Force immediate shutdown of the worker pool
    pub async fn terminate(&self) {
        self.clear_idle_timer();
        self.shutdown_pool().await;
    }
}

/// Create a managed replay indexing pool with lazy initialization and idle timeout
pub fn create_managed_replay_indexing_pool() -> Arc<ReplayIndexingPoolManager> {
    managed_replay_indexing_pool_for(cpu_count())
}

/// The manager of a computer with `cpu_count` cores (`os.cpus().length`): for the tests.
#[doc(hidden)]
pub fn managed_replay_indexing_pool_for(cpu_count: usize) -> Arc<ReplayIndexingPoolManager> {
    Arc::new_cyclic(|this| ReplayIndexingPoolManager { state: Mutex::new(State::default()), cpu_count, this: this.clone() })
}
