//! Brawl and Project+ game data, as the launcher reads and writes it: the game's archives, textures,
//! fonts and sounds (`formats`), TrueType fonts made from the game's bitmap fonts (`font`), PNG and
//! WAV files, FAT32 SD card images (`fat32` reads, `fat32_writer` writes), and the launcher's look
//! extracted from a player's own disc and SD card (`extract`).
//!
//! Everything here is synchronous: a caller on the async runtime runs these on a blocking thread
//! (`tokio::task::spawn_blocking`).
//!
//! Bytes are `Vec<u8>`; errors are [`Error`], whose message the page shows. README.md has the formats'
//! rules, the tests' golden files and the decided behaviours.

pub mod catalog;
pub mod deflate;
pub mod extract;
pub mod fat32;
pub mod fat32_writer;
pub mod font;
pub mod formats;
pub mod items;
pub mod js;
pub mod mod_characters;
pub mod node_path;
pub mod png;
pub mod sounds;
pub mod sources;
pub mod stages;
pub mod testing;
pub mod wav;

pub use js::{Error, ErrorKind, Result};
