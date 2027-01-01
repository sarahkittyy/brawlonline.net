//! Installing what the game runs on: the bundled Dolphin, Project+'s files from its release and
//! its older releases for replays, the Brawl save, SD card images with the plugin, the game files'
//! and main folder's moves, and zips read from a web server by ranges ([`remote_zip`]).
//!
//! README.md has the conventions callers follow, the decided behaviours and what the tests check.

pub mod brawl_save;
pub mod bundled_dolphin;
pub mod clock;
pub mod collection;
pub mod disk_space;
pub mod download;
pub mod error;
pub mod execute_command;
pub mod extract_dmg;
pub mod fetch;
pub mod fetch_latest_version;
pub mod game_replays;
pub mod main_folder;
pub mod move_game_files;
mod fsx;
mod junction;
pub mod local_installation;
pub mod linux;
pub mod macos;
pub mod paths;
pub mod pplus_boot_files;
pub mod pplus_builds;
pub mod pplus_card_update;
pub mod pplus_release;
pub mod pplus_versions;
pub mod remote_zip;
pub mod sd_card;
pub mod sd_card_in_place;
pub mod stream_zip;
pub mod windows;

pub use error::{ErrorKind, InstallError, InstallResult};

/// A future in a box, as the traits and callbacks of this crate return them.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// `(done, total)`. An `Err` is the callback failing: it stops the work and is what the call
/// returns.
pub type ByteProgress<'a> = dyn FnMut(u64, u64) -> InstallResult<()> + Send + 'a;
