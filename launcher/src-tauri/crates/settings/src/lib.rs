//! The launcher's settings (launcher/src/settings): see PORT_NOTES.md.

pub mod default_settings;
pub mod electron_settings;
pub mod ipc;
pub mod settings_manager;
pub mod setup;
pub mod types;

// JSON.parse / JSON.stringify, JavaScript values, lodash's set and merge: ppo-common's (they were
// this crate's), given on under this crate's names for its users.
pub use ppo_common::{js_json, js_value, lodash};

pub use electron_settings::SettingsError;
pub use settings_manager::{Saved, SettingChangeEvent, SettingsManager, Unsubscribe};
pub use setup::{setup, DolphinInstallationForSettings, DolphinManagerForSettings, InputDelayForGame, SettingsSetup, WithOwnReplayFolder};
pub use types::{AppSettings, SettingUpdate, SettingsSchema};

#[cfg(test)]
pub(crate) mod test_support;
