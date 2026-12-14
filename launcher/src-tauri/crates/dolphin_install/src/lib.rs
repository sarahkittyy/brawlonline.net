//! Installing what the game runs on (`launcher/src/dolphin/install` and
//! `dolphin/brawlback/remote_zip.ts`). One module per TypeScript file, with the file's name; see
//! PORT_NOTES.md for what is ported, what each module takes as a parameter and where it differs.

pub mod brawl_save;
pub mod clock;
pub mod disk_space;
pub mod download;
pub mod error;
pub mod execute_command;
pub mod fetch_latest_version;
mod fsx;
pub mod paths;

pub use error::{ErrorKind, InstallError, InstallResult};

/// A future in a box, as the traits and callbacks of this crate return them.
pub type BoxFuture<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;
