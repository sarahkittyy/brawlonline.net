//! launcher/src/settings/ipc.ts
//!
//! Generic endpoints for the new settings system

use crate::types::SettingUpdate;
use serde::{Deserialize, Serialize};

/// `ipc_updateSettings`: the page's batch update. Answers `{ success: true }`.
pub const UPDATE_SETTINGS: &str = "updateSettings";

/// `ipcRenderer.sendSync("getAppSettingsSync")`: every setting, as the page starts.
pub const GET_APP_SETTINGS_SYNC: &str = "getAppSettingsSync";

/// `ipc_settingChangedEvent`: incremental setting updates (used for syncing changes efficiently).
pub const SETTING_CHANGED_EVENT: &str = "settings_settingChanged";

/// `ipc_openSettingsModalEvent`: its payload is `{}` (`ppo_ipc::Empty`).
pub const OPEN_SETTINGS_MODAL_EVENT: &str = "openSettingsModal";

/// The payload of [`UPDATE_SETTINGS`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UpdateSettings {
    pub updates: Vec<SettingUpdate>,
}

/// The payload of [`SETTING_CHANGED_EVENT`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingChanged {
    pub updates: Vec<SettingUpdate>,
}
