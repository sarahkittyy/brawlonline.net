//! Installing what the game runs on (`launcher/src/dolphin/install` and
//! `dolphin/brawlback/remote_zip.ts`). One module per TypeScript file, with the file's name; see
//! PORT_NOTES.md for what is ported, what each module takes as a parameter and where it differs.

pub mod brawl_save;
pub mod clock;
pub mod disk_space;
pub mod download;
pub mod error;
pub mod execute_command;
pub mod fetch;
pub mod fetch_latest_version;
mod fsx;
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

pub use error::{ErrorKind, InstallError, InstallResult};

/// A future in a box, as the traits and callbacks of this crate return them.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// `ByteProgress` of utils/copy_file.ts: `(done, total)`. An `Err` is the TypeScript callback
/// throwing: it stops the work and is what the call returns.
pub type ByteProgress<'a> = dyn FnMut(u64, u64) -> InstallResult<()> + Send + 'a;
