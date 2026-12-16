//! Who and where the launcher is (its name, version, system folders and locale: [`app_info`],
//! [`paths`], [`locale`]), its log ([`log`]: main.log), and the start-up steps before the modules
//! are installed ([`startup`]). Plain Rust, no Tauri: the app calls [`startup::start`] first thing.
//! README.md has the start's order and what the app does around it.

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
