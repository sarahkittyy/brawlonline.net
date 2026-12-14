//! Watching live games (launcher/src/spectate): the list of live games, a live game's stream
//! written as growing replay files for the playback Dolphin, and the spectator chat. One module
//! per TypeScript file, with the file's name; see PORT_NOTES.md.

pub mod chain;
pub mod ipc;
pub mod js;
pub mod live_game_file;
pub mod setup;
pub mod spectate_client;
pub mod spectator_chat;
pub mod types;
pub mod uid;
