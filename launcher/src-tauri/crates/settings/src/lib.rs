//! The launcher's settings: their shape and defaults ([`types`], [`default_settings`]), the Settings
//! file ([`electron_settings`]), the [`SettingsManager`] every module reads and changes them through,
//! what a changed setting does besides being stored ([`setup`]) and the page's two endpoints
//! ([`ipc`]).
//!
//! # Using the manager
//!
//! One `SettingsManager` is made at start and handed to every module. It is a handle: `clone()` is
//! cheap, every clone is the same manager, and it works from threads and from async code alike.
//!
//! ```ignore
//! use ppo_settings::{SettingsManager, SettingUpdate};
//!
//! // At start: reads <userData>/Settings. An Err (a Settings file that is not JSON, or that cannot
//! // be written when the Match Offline split saves) stops the launcher.
//! let settings = SettingsManager::new(&app_info, events.clone())?;
//!
//! // Reading: the typed settings, or one of the getters.
//! let all = settings.get();                       // AppSettings { accounts, settings, .. }
//! let iso = all.settings.iso_path;                // Option<String>
//! let delay = settings.get_game_input_delay(false);
//!
//! // Changing: the change is made when the call returns (the manager's copy has it, the windows
//! // were told, the subscribers ran). The future only waits for the Settings file; dropping it does
//! // not stop the save.
//! settings.update_setting("potatoMode", true).await?;
//! let _ = settings.update_setting("lastRunVersion", "0.3.0");            // not waited for
//! settings.update_settings(vec![SettingUpdate::new("theme", "dark"), SettingUpdate::new("isoPath", None::<String>)]).await?;
//! settings.update_setting("clipsFolder", ppo_ipc::js::undefined()).await?; // a root-level key taken away
//!
//! // Subscribing: called inside the change, with no lock held, with the new and the previous value
//! // in the bridge's form. It may read and change settings.
//! let _ = settings.on_setting_change("rootSlpPath", move |value, previous| { /* ... */ });
//!
//! // Quitting: wait a while for the saves on their way.
//! if settings.is_saving() { let _ = tokio::time::timeout(wait, settings.when_saved()).await; }
//! ```
//!
//! - `get()` is [`AppSettings`]: fields in snake_case, serde names the page's (`potatoMode`), numbers
//!   `f64`. Each field is read as its type: a stored value of another type reads as the default (a
//!   switch by its truthiness, a list keeps its texts). `get_value()`, the file, the messages to the
//!   windows and the getters that normalise (`get_input_delay`, `get_quick_chat`,
//!   `get_input_display`, `get_clip_hotkey_buttons`, `get_offline_delay_frames`) keep what is stored
//!   as it is. Likewise in [`setup`], a changed value reaches the Dolphin manager as the option's type
//!   (a switch by truthiness, a text as `String(value)`).
//! - `get_value()` is the same object as a `serde_json::Value` in the bridge's form (`ppo_ipc::js`),
//!   with every key that is stored, known or not, in the stored order. It is what the page gets.
//! - `update_setting(key, value)` takes anything that serializes. A key that is a setting goes under
//!   `settings`, any other at the root (`isNestedSetting`).
//! - `on_setting_change` returns an [`Unsubscribe`]; dropping it leaves the listener on.
//!   `on_any_setting_change` hears every change.
//! - [`SettingsError`] `{ name, message, code }` is the JavaScript error a save or the start ends
//!   with (`Error` with Node's text, `SyntaxError` with `JSON.parse`'s); it converts to `IpcError`.
//! - Two changes made at the same moment from two threads are both made and saved in one order, but
//!   their messages and events may interleave. The saves run on a thread of the manager's own, one at
//!   a time in the order of the changes.
//!
//! # Stored values the manager takes as they are
//!
//! - A Settings file that holds no object (`5`, `"text"`, `[1, 2]`) is never changed: lodash's `set`
//!   does nothing to a number or a text, and a list's named properties are lost when it is written.
//!   Each change counts as saved (no error) and is gone at the next start.
//! - A stored `settings` that is a text is spread into `{"0":"a","1":"b",...}` by the Match Offline
//!   split at start, and written so.
//! - `isNestedSetting` is `key in defaultAppSettings.settings`, which is true for every member of
//!   `Object.prototype` (`toString`, `constructor`, ...): such a key goes under `settings`. lodash
//!   refuses `constructor` and `__proto__`, so the manager's copy and the file do not get them, while
//!   the windows are told the change. A key path through such a member (`toString.x`) changes nothing.
//! - An ISO that is gone is taken out of the manager's copy at start, and stays in the file until
//!   another disc is picked.
//! - A stored list shorter than its default (`quickChat` with 2 texts) keeps the default's tail:
//!   lodash's `merge` joins lists by index.
//! - `updateSetting` compares with `===`, so a list or an object is always a change, also when equal.
//! - Values are JSON with `undefined`, dates and NaN/Infinity/-0. A list's named properties and
//!   holes, and functions, are not kept; what the bridge carries as bytes is written `{}`. A surrogate
//!   pair cut in half becomes U+FFFD. lodash's `set` makes a list up to index 2^20 - 1 and refuses a
//!   larger one.
//! - An `undefined` inside a setting's value arrives absent (`ppo_ipc` takes `undefined` fields out of
//!   a payload), and a value with a `$ppo` key of its own is misread. A message to the windows has
//!   each update as `{ key, value }`, but for `updateSettings`'s, which tells the page's updates as
//!   they came.
//!
//! The golden tests (tests/golden: the defaults, 80 manager scenarios and 42 `updateSettings`
//! payloads, recorded on Windows) run on Windows only: they hold Windows paths and error texts.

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
