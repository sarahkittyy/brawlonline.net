//! The ground the launcher's Dolphin module stands on (launcher/src/dolphin): its shared types
//! (`types`), Dolphin's INI files (`config`), and the leaf files: what is handed to the game and
//! read from it, the command lines Dolphin is started with, and small helpers of the manager.
//! Nothing here knows the manager, an install, a mod or a game: those crates build on this one.
//!
//! README.md has how other crates give this one what it needs, the decided behaviours and what the
//! tests check.

pub mod abort;
pub mod error;
pub mod from_others;
pub mod js;
pub mod node_errors;
pub mod node_fs;
pub mod node_path;
/// Node's spawn as libuv starts a program; it lives in `ppo-common`, where every crate reaches it.
pub use ppo_common::node_spawn;

pub mod app_image_env;
pub mod brawl_disc;
pub mod brawl_online_build;
pub mod config;
pub mod crash_log;
pub mod dolphin_tool;
pub mod game_data;
pub mod hand_off_target;
pub mod input_delay_handoff;
pub mod last_online_delay;
pub mod missing_dlls;
pub mod mp4_concat;
pub mod netplay_args;
pub mod playback_textures;
pub mod playkey;
pub mod quit_if_idle;
pub mod render_queue;
pub mod repeat_play;
pub mod room_handoff;
pub mod room_watch_files;
pub mod rosetta;
pub mod search_game_art;
pub mod setup_progress;
pub mod snapshot_makers;
pub mod spawn_refused;
pub mod types;

pub use error::{DolphinError, DolphinResult};
