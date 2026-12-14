//! The main module's services: `launcher/src/main` of the TypeScript, apart from what the app
//! itself (the window, the app's life) and `ppo-platform` (who and where the app is, the log) have.
//! One module per TypeScript file, with the file's name; see PORT_NOTES.md.

pub mod error;
pub mod node_stat;

pub mod check_iso;
pub mod verify_iso;

pub use error::{MainError, MainResult};
