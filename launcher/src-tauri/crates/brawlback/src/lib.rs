//! The launcher's support for Brawlback (launcher/src/dolphin/brawlback): another rollback build of the
//! game with its own emulator, matchmaking server and SD card. One module per TypeScript file, with the
//! file's name; see PORT_NOTES.md.

/// inflate64.ts: in its own crate (ppo-dolphin-install's remote_zip needs it, and this crate depends on that one).
pub use ppo_brawlback_inflate64 as inflate64;

pub mod auth;
pub mod brawlback;
pub mod card_build;
pub mod controls;
pub mod ini_text;
pub mod install;
pub mod ipc;
pub mod jsv;
pub mod r#match;
pub mod peer_ping;
pub mod pplus_card_blocks;
pub mod protocol;
pub mod qt_geometry;
pub mod sdl_mapping;
pub mod server_api;
pub mod setup;
pub mod testing;
pub mod text;
pub mod transition_page;
pub mod transition_window;
pub mod types;
pub mod ws_client;

pub use server_api::BoxFuture;
