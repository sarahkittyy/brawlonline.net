//! Other games the launcher downloads and keeps up to date by itself (launcher/src/dolphin/games,
//! docs/design/play-anything.md): the catalog read from the site, a game's card made from the
//! store's packs or its makers' downloads, the games on this computer and their older releases,
//! and the endpoints.
//!
//! One module per TypeScript file, with its name; see PORT_NOTES.md.

pub mod abort;
pub mod card_files;
pub mod card_files_testing;
pub mod catalog;
pub mod error;
pub mod games;
pub mod ipc;
mod file;
pub mod pack;
pub mod payload;
pub mod setup;
pub mod types;

pub use error::{GamesError, GamesResult};
