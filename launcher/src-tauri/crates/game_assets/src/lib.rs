//! The launcher's look comes from the player's own copy of Brawl and the Project+ SD card
//! (launcher/src/game_assets): menu frames, panels, fonts, stock icons and sounds are extracted at
//! first run into a local cache, and the page loads them from game-asset://cache/.
//!
//! One file per file of the TypeScript, under the same name: [`game_assets_manager`] (when the cache
//! is made again and what the page is told), [`extractor`] (the extraction itself, ppo-brawl-assets),
//! [`game_stage_icons`] (the other plugin games' stage icons), [`protocol`] (the answer for a
//! `game-asset://` address), [`ipc`] and [`setup`] (the endpoints). [`net_fetch`] and [`js`] are what
//! the TypeScript had from Electron and Node. PORT_NOTES.md has the state of the port.

pub mod extractor;
pub mod game_assets_manager;
pub mod game_stage_icons;
pub mod ipc;
pub mod js;
pub mod net_fetch;
pub mod protocol;
pub mod setup;
pub mod types;

pub use setup::{setup, GameAssets, GameAssetsSetup};
