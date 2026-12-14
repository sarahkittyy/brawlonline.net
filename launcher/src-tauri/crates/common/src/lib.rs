//! What the launcher's modules share: `src/common` and `src/utils` of the TypeScript, as far as the
//! main process uses them. One module per file, with the file's name; see PORT_NOTES.md.

pub mod js;

// src/common
pub mod badges;
pub mod chat_key;
pub mod chunk;
pub mod clip_hotkey;
pub mod clip_resolution;
pub mod constants;
pub mod delay;
pub mod disk_space;
pub mod input_delay;
pub mod input_display;
pub mod interface_zoom;
pub mod launcher_update;
pub mod pplus_releases;
pub mod preconditions;
pub mod product;
pub mod quick_chat;
pub mod test_mode;
pub mod types;

// src/utils
pub mod copy_file;
pub mod file_exists;
pub mod is_subdirectory;
pub mod move_tree;
pub mod remove_tree;

// Node's own behaviour the ports above stand on.
pub mod node_error;
pub mod node_fs;
pub mod node_path;

#[cfg(test)]
pub(crate) mod test_support;
