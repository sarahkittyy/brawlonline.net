//! (launcher/src/replays/database_replay_provider/)
//!
//! The replay list from the replay database: folders are indexed into it (each replay file's
//! metadata, read once), and the Replays page's lists, searches and single files are answered
//! from it.

pub mod continuation;
#[allow(clippy::module_inception)]
pub mod database_replay_provider;
pub mod infer_start_time;
pub mod insert;
pub mod record_mapper;

pub use database_replay_provider::{
    game_ending_of, sqlite_real_text, ContinuationArg, DatabaseReplayProvider, FiltersArg, FolderArg, LimitArg, MatchIdArg, OnProgress,
    OrderArg, OrderFieldArg, ProviderError, SearchArgs, TrashItem,
};
