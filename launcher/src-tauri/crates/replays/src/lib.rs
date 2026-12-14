//! Replays (launcher/src/replays): the `.brep` file format, a replay's stats, its highlights and
//! clips. One module per TypeScript file, under the same name.
//!
//! The file format, the stats and the highlights are `types`, `replay_format`,
//! `extract_player_names`, `rebase_replay_paths`, `own_replay_folder`, `stats`, `highlights`; the
//! replay list is `database_replay_provider` with the indexing workers (`replay_indexing_pool`) and
//! the folder services (`folder_tree_service`, `streaming_folder_service`); `setup` registers the
//! endpoints of `ipc`. See PORT_NOTES.md.

pub mod database_replay_provider;
pub mod extract_player_names;
pub mod folder_tree_service;
pub mod highlights;
pub mod ipc;
pub mod own_replay_folder;
pub mod payload;
pub mod rebase_replay_paths;
pub mod replay_format;
pub mod replay_indexing_pool;
pub mod setup;
pub mod stats;
pub mod streaming_folder_service;
pub mod types;

pub use setup::{setup, Replays, ReplaysSetup};

// JavaScript's own behaviour that the results depend on (not a file of the TypeScript); the rest of
// it (dates, Node's path, fs errors, zlib) is ppo-common's.
pub mod js;
