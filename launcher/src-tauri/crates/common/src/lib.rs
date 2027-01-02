//! What the launcher's crates share: product names and hosts, game data and settings' value rules,
//! file copy, move, delete and download, and the JavaScript and Node behaviour the page, the files and
//! the servers expect. README.md has the conventions and the decided behaviours.

// JavaScript's own behaviour (V8's) the launcher's results depend on.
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

// Product, game data and settings' value rules (the page's copies are in launcher/src/common).
pub mod badges;
pub mod brawl_link;
pub mod chat_key;
pub mod chunk;
pub mod clip_hotkey;
pub mod clip_resolution;
pub mod constants;
pub mod controller_gate;
pub mod delay;
pub mod disk_space;
pub mod game_special;
pub mod game_stages;
pub mod input_delay;
pub mod input_display;
pub mod interface_zoom;
pub mod items;
pub mod launcher_update;
pub mod manual_port;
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

// Files and downloads.
pub mod copy_file;
pub mod download;
pub mod fetch_error;
pub mod file_exists;
pub mod fs_stat;
pub mod is_subdirectory;
pub mod move_tree;
pub mod remove_tree;

// mm's games table (server/config/games.json, or the one the server gave: `install`), which online_games and
// game_stages read.
pub mod games_catalog;

// Node's own behaviour the modules above stand on.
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

// For every crate's tests (so not behind cfg(test)): JSON compared key order included.
pub mod testing;
pub mod waiting_room;
