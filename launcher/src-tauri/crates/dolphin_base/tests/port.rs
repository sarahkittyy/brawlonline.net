//! The crate's tests in one binary: each TypeScript `*.test.ts` case under its own name (snake_case)
//! in a module named after the file, and the golden files (tests/golden, made by the TypeScript).

#[path = "port/support.rs"]
mod support;

#[path = "port/brawl_online_build.rs"]
mod brawl_online_build;
#[path = "port/crash_log.rs"]
mod crash_log;
#[path = "port/hand_off_target.rs"]
mod hand_off_target;
#[path = "port/ini_file.rs"]
mod ini_file;
#[path = "port/input_delay_handoff.rs"]
mod input_delay_handoff;
#[path = "port/js.rs"]
mod js;
#[path = "port/last_online_delay.rs"]
mod last_online_delay;
#[path = "port/node_path.rs"]
mod node_path;
#[path = "port/playback_textures.rs"]
mod playback_textures;
#[path = "port/quit_if_idle.rs"]
mod quit_if_idle;
#[path = "port/repeat_play.rs"]
mod repeat_play;
#[path = "port/room_handoff.rs"]
mod room_handoff;
#[path = "port/setup_progress.rs"]
mod setup_progress;
#[path = "port/spawn_refused.rs"]
mod spawn_refused;
#[path = "port/config.rs"]
mod config;
#[path = "port/leaves.rs"]
mod leaves;
#[path = "port/netplay_args.rs"]
mod netplay_args;
#[path = "port/game_data.rs"]
mod game_data;
#[path = "port/missing_dlls.rs"]
mod missing_dlls;
#[path = "port/playkey.rs"]
mod playkey;
#[path = "port/app_image_env.rs"]
mod app_image_env;
#[path = "port/room_watch_files.rs"]
mod room_watch_files;
#[path = "port/snapshot_makers.rs"]
mod snapshot_makers;
#[path = "port/mp4_concat.rs"]
mod mp4_concat;
#[path = "port/render_queue.rs"]
mod render_queue;
#[path = "port/search_game_art.rs"]
mod search_game_art;
#[path = "port/node_spawn.rs"]
mod node_spawn;
#[path = "port/io_errors.rs"]
mod io_errors;
// Its one test is Windows' (a golden of Windows' answers; handles shared as Node opens them).
#[cfg(windows)]
#[path = "port/save_errors.rs"]
mod save_errors;
#[path = "port/page_objects.rs"]
mod page_objects;
