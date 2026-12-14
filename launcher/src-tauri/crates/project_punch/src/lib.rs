//! Project Punch (https://github.com/WispSSBM/ProjectPunch), the Training mode plugin for Project+:
//! its release from GitHub, its own SD card made from Project+'s, and the endpoints. The port of
//! `launcher/src/dolphin/project_punch`; one module per TypeScript file, with its name; see PORT_NOTES.md.

pub mod error;
pub mod ipc;
pub mod project_punch;
pub mod setup;
pub mod types;

pub use error::{PpError, PpResult};
