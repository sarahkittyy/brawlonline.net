//! Brawl and Project+ game data, as the launcher reads and writes it: the game's archives, textures,
//! fonts and sounds (`formats`), TrueType fonts made from the game's bitmap fonts (`font`), PNG and
//! WAV files, FAT32 SD card images (`fat32` reads, `fat32_writer` writes), and the launcher's look
//! extracted from a player's own disc and SD card (`extract`). The port of `launcher/src/brawl_assets`.
//!
//! Everything here is synchronous: the TypeScript awaited one file operation after the other, and a
//! caller on the async runtime runs these on a blocking thread (`tokio::task::spawn_blocking`).
//!
//! Bytes are `Vec<u8>` where the TypeScript had a `Buffer`; errors are [`Error`] with the original's
//! message. See PORT_NOTES.md.

pub mod catalog;
pub mod deflate;
pub mod extract;
pub mod fat32;
pub mod fat32_writer;
pub mod font;
pub mod formats;
pub mod items;
pub mod js;
pub mod node_path;
pub mod png;
pub mod sounds;
pub mod sources;
pub mod stages;
pub mod testing;
pub mod wav;

pub use js::{Error, ErrorKind, Result};
