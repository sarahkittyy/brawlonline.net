//! What the launcher's main process took from Electron's `app` object and from electron-log, and
//! the steps at the top of `main/main.ts` before the modules are installed. Plain Rust, no Tauri:
//! the app calls [`startup::start`] first thing. See PORT_NOTES.md.

pub mod app_info;
pub mod appimage_name;
pub mod bootstrap;
pub mod changelog_version;
pub mod flags;
mod js;
pub mod legacy_user_data;
pub mod linux_input_method;
pub mod locale;
pub mod log;
pub mod node_error;
pub mod paths;
pub mod staging_env;
pub mod startup;
pub mod url_scheme;

#[cfg(test)]
mod test_support;

pub use app_info::{app_info, app_name, AppIdentity};
