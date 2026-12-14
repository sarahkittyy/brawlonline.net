//! The Replays page's filters (types.rs) and the conditions they add to a query of games (apply.rs).

pub mod apply;
pub mod types;

pub use apply::{apply_filters, DURATION_OFFSET};
pub use types::ReplayFilter;
