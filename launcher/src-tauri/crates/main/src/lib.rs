//! The main module's services: `launcher/src/main` of the TypeScript, apart from what the app
//! itself (the window, the app's life) and `ppo-platform` (who and where the app is, the log) have.
//! One module per TypeScript file, with the file's name; see PORT_NOTES.md.

pub mod error;
pub mod js_regex;
pub mod node_exec;
pub mod node_net;
pub mod node_os;
pub mod node_stat;

pub mod net;

pub mod app_updater;
pub mod check_iso;
pub mod drawing_info;
pub mod gpu_driver_events;
pub mod hang_watch;
pub mod logs_archive;
pub mod netplay_networks;
pub mod network_diagnostics;
pub mod network_report;
pub mod setup;
pub mod traceroute;
pub mod update_engine;
pub mod update_signature;
pub mod verify_iso;

pub use error::{MainError, MainResult};
pub use setup::{setup, MainSetup};
