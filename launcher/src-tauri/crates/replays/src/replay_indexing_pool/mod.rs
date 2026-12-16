//! Parallel, off-thread parsing of replay files to prevent UI lockups during replay indexing.
//!
//! - [`replay_indexing_worker`]: a worker parses individual replay files off the main thread and
//!   returns the parsed data: settings, metadata, winner indices.
//! - [`replay_indexing_pool`]: manages a pool of workers and distributes files round-robin across
//!   them. Pool size: `max(1, min(4, cpu_count - 1))`.
//! - [`replay_indexing_pool_manager`]: lazy initialization and automatic idle timeout. Creates the
//!   pool on-demand when first needed and terminates the workers after 5 minutes of inactivity
//!   (worker threads sitting idle consume memory and thread handles, and replay indexing is
//!   sporadic).
//!
//! Each worker is a thread of its own (`replay-indexing-N`), started at the first batch and ended
//! after five idle minutes or at the quit, with a worker's log lines.

pub mod replay_indexing_pool;
pub mod replay_indexing_pool_manager;
pub mod replay_indexing_worker;

pub use replay_indexing_pool::{create_replay_indexing_pool, ReplayIndexingPool};
pub use replay_indexing_pool_manager::{create_managed_replay_indexing_pool, ReplayIndexingPoolManager};
pub use replay_indexing_worker::{ParseFileResult, ParsedFileInfo};
