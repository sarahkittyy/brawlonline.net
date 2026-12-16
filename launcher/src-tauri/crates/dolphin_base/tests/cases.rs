//! The crate's tests in one binary: each module's cases in a module named after it, and most
//! golden files (tests/golden, recorded answers).

#[path = "cases/support.rs"]
mod support;

#[path = "cases/brawl_online_build.rs"]
mod brawl_online_build;
#[path = "cases/crash_log.rs"]
mod crash_log;
#[path = "cases/hand_off_target.rs"]
mod hand_off_target;
#[path = "cases/ini_file.rs"]
mod ini_file;
#[path = "cases/input_delay_handoff.rs"]
mod input_delay_handoff;
#[path = "cases/js.rs"]
mod js;
#[path = "cases/last_online_delay.rs"]
mod last_online_delay;
#[path = "cases/node_path.rs"]
mod node_path;
#[path = "cases/playback_textures.rs"]
mod playback_textures;
#[path = "cases/quit_if_idle.rs"]
mod quit_if_idle;
#[path = "cases/repeat_play.rs"]
mod repeat_play;
#[path = "cases/room_handoff.rs"]
mod room_handoff;
#[path = "cases/setup_progress.rs"]
mod setup_progress;
#[path = "cases/spawn_refused.rs"]
mod spawn_refused;
#[path = "cases/config.rs"]
mod config;
#[path = "cases/leaves.rs"]
mod leaves;
#[path = "cases/netplay_args.rs"]
mod netplay_args;
#[path = "cases/game_data.rs"]
mod game_data;
#[path = "cases/missing_dlls.rs"]
mod missing_dlls;
#[path = "cases/playkey.rs"]
mod playkey;
#[path = "cases/app_image_env.rs"]
mod app_image_env;
#[path = "cases/room_watch_files.rs"]
mod room_watch_files;
#[path = "cases/snapshot_makers.rs"]
mod snapshot_makers;
#[path = "cases/mp4_concat.rs"]
mod mp4_concat;
#[path = "cases/render_queue.rs"]
mod render_queue;
#[path = "cases/search_game_art.rs"]
mod search_game_art;
#[path = "cases/node_spawn.rs"]
mod node_spawn;
#[path = "cases/io_errors.rs"]
mod io_errors;
// Its one test is Windows' (a golden of Windows' answers; handles shared as Node opens them).
#[cfg(windows)]
#[path = "cases/save_errors.rs"]
mod save_errors;
#[path = "cases/page_objects.rs"]
mod page_objects;
