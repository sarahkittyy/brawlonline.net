//! Replays (launcher/src/replays): the `.brep` file format, a replay's stats, its highlights and
//! clips. One module per TypeScript file, under the same name.
//!
//! Part 1 (here): `types`, `replay_format`, `extract_player_names`, `rebase_replay_paths`,
//! `own_replay_folder`, `stats`, `highlights`. Part 2 adds the replay list (`database_replay_provider`),
//! the indexing workers, the folder services, `setup` and the endpoints: see PORT_NOTES.md.

pub mod extract_player_names;
pub mod highlights;
// pub mod own_replay_folder;
// pub mod rebase_replay_paths;
pub mod replay_format;
// pub mod stats;
pub mod types;

// JavaScript's and Node's own behaviour that the results depend on (not files of the TypeScript).
pub mod js;
pub mod js_date;
pub mod node_fs;
pub mod node_path;
pub mod zlib;
