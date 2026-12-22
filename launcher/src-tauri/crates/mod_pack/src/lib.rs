//! Mods from anywhere, read and checked (card 2202, docs/design/skins-library.md §10).
//!
//! - [`archive`]: zip, RAR and 7z read in memory with limits.
//! - [`sources`]: links turned into files (GameBanana, Brawl Mart, MediaFire, Dropbox, ...).
//! - [`verify`]: the report every kind of mod's check answers.
//!
//! What a costume is checked for is in ppo-skins (`pack.rs`), which knows
//! the game's cards; this crate knows only formats and hosts.

pub mod archive;
pub mod sources;
pub mod verify;
