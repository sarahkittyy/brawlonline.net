//! What the launcher's modules share: `src/common` and `src/utils` of the TypeScript, as far as the
//! main process uses them. One module per file, with the file's name; see PORT_NOTES.md.

// JavaScript's own behaviour (V8's) the ports stand on.
pub mod intl;
pub mod js;
pub mod js_date;
pub mod js_json;
pub mod js_number;
pub mod js_payload;
pub mod js_sort;
pub mod js_value;
pub mod lodash;
pub mod js_regex;

// JavaScript's AbortController.
pub mod abort;

// src/common
pub mod badges;
pub mod brawl_link;
pub mod chat_key;
pub mod chunk;
pub mod clip_hotkey;
pub mod clip_resolution;
pub mod constants;
pub mod delay;
pub mod disk_space;
pub mod game_special;
pub mod game_stages;
pub mod input_delay;
pub mod input_display;
pub mod interface_zoom;
pub mod items;
pub mod launcher_update;
pub mod online_games;
pub mod pplus_releases;
pub mod preconditions;
pub mod product;
pub mod profile;
pub mod quick_chat;
pub mod rulesets;
pub mod stages;
pub mod test_mode;
pub mod types;

// src/utils
pub mod copy_file;
pub mod download;
pub mod fetch_error;
pub mod file_exists;
pub mod is_subdirectory;
pub mod move_tree;
pub mod remove_tree;

// mm's games table (server/config/games.json), which online_games and game_stages read.
mod games_catalog;

// Node's own behaviour the ports above stand on.
pub mod node_error;
pub mod node_exec;
pub mod node_fetch;
pub mod node_fs;
pub mod node_net;
pub mod node_os;
pub mod node_path;
pub mod node_probe;
pub mod node_spawn;
pub mod node_zlib;
pub mod write_file_atomic;

#[cfg(test)]
pub(crate) mod test_support;

// For the ports' tests (theirs too, so not behind cfg(test)): JSON compared key order included.
pub mod testing;
