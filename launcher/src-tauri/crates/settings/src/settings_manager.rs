//! The SettingsManager.
//!
//! A [`SettingsManager`] is a handle (cheap to clone, one state behind it) for threads and tasks
//! alike. Values go in and come out as `serde_json::Value` in the bridge's form (`ppo_ipc::js`:
//! `undefined` is `{"$ppo":"undefined"}`, a Date `{"$ppo":"date","v":<ms>}`), and as the typed
//! [`AppSettings`] for reading.
//!
//! A change counts when the call returns, before anything is awaited: the
//! launcher's copy has it, the windows were told, the subscribers ran. The future the call returns
//! only waits for the Settings file; dropping it does not stop the save.

use ppo_common::fs_stat::PathStat as _;
use crate::default_settings::default_app_settings;
use crate::settings_file::{SettingsFile, SettingsError, SettingsStore};
use crate::ipc::{SettingChanged, SETTING_CHANGED_EVENT};
use crate::js_value::{JsObject, JsValue, OBJECT_PROTOTYPE_KEYS};
use crate::lodash;
use crate::types::{AppSettings, SettingUpdate, SETTINGS_KEYS};
use futures::channel::oneshot;
use futures::future::{BoxFuture, Shared};
use futures::FutureExt;
use ppo_common::clip_hotkey::current_clip_buttons;
use ppo_common::input_delay::{input_delay_for_game, normalize_input_delay, offline_delay_frames, split_match_offline};
use ppo_common::input_display::{normalize_input_display, InputDisplaySettings};
use ppo_common::manual_port::ManualPortSettings;
use ppo_common::quick_chat::normalize_quick_chat;
use ppo_common::waiting_room::WaitingRoomSettings;
use ppo_core::AppInfo;
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::types::DolphinLaunchType;
use ppo_ipc::Events;
use serde::Serialize;
use serde_json::Value;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::task::{Context, Poll};

/// Event emitted when a setting changes
#[derive(Debug, Clone, PartialEq)]
pub struct SettingChangeEvent {
    pub key: String,
    pub value: Value,
    pub previous_value: Value,
}

type Listener = Arc<dyn Fn(&SettingChangeEvent) + Send + Sync>;
type SaveResult = Result<(), SettingsError>;

/// The end of a change's save (the promise `updateSetting` and `updateSettings` return): `Ok` once
/// the change is in the Settings file, or the save's error. The change itself was made when the
/// call returned.
#[derive(Clone)]
pub struct Saved(Shared<BoxFuture<'static, SaveResult>>);

impl Saved {
    fn ready(result: SaveResult) -> Self {
        Saved(futures::future::ready(result).boxed().shared())
    }
}

impl Future for Saved {
    type Output = SaveResult;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<SaveResult> {
        self.0.poll_unpin(cx)
    }
}

/// What `onSettingChange` returns: [`Unsubscribe::unsubscribe`] takes the listener off. Dropping it
/// leaves the listener on.
pub struct Unsubscribe {
    manager: SettingsManager,
    id: u64,
}

impl Unsubscribe {
    pub fn unsubscribe(self) {
        self.manager.0.state.lock().unwrap().listeners.retain(|(id, _)| *id != self.id);
    }
}

/// One change's save, waiting for its turn.
struct Job {
    updates: Vec<(String, JsValue)>,
    done: oneshot::Sender<SaveResult>,
}

struct State {
    /// This only stores the actually modified settings
    app_settings: JsValue,
    listeners: Vec<(u64, Listener)>,
    next_listener: u64,
    /// The Settings file's saves run one at a time, in the order of the changes (`change`): this
    /// queue, which one thread works off.
    jobs: mpsc::Sender<Job>,
    last_save: Option<Saved>,
}

struct Inner {
    events: Events,
    defaults: AppSettings,
    defaults_value: JsValue,
    /// No settings were stored when the launcher started: a new install (or a reset one).
    fresh_install: bool,
    /// The changes whose save has not ended (the mutex is locked while there is one).
    saving: Arc<AtomicUsize>,
    state: Mutex<State>,
}

#[derive(Clone)]
pub struct SettingsManager(Arc<Inner>);

/// `{ ...value }`: the properties an object spread takes of a value.
fn spread(value: &JsValue) -> JsObject {
    match value {
        JsValue::Object(object) => object.clone(),
        JsValue::Array(items) => items.iter().enumerate().map(|(i, item)| (i.to_string(), item.clone())).collect(),
        JsValue::String(text) => text.chars().enumerate().map(|(i, c)| (i.to_string(), JsValue::String(c.to_string()))).collect(),
        _ => JsObject::new(),
    }
}

/// `Object.keys(value).length`.
fn key_count(value: &JsValue) -> usize {
    match value {
        JsValue::Object(object) => object.len(),
        JsValue::Array(items) => items.len(),
        JsValue::String(text) => ppo_common::js::length(text),
        _ => 0,
    }
}

/// Check if a setting is nested under "settings" or at root level: `key in defaultAppSettings.settings`
/// (which a member of every object, such as "toString", is too).
fn is_nested_setting(key: &str) -> bool {
    SETTINGS_KEYS.contains(&key) || OBJECT_PROTOTYPE_KEYS.contains(&key)
}

/// Where a setting is in the stored object: the settings are nested under "settings", the rest is at its root.
fn object_path(key: &str) -> String {
    if is_nested_setting(key) {
        format!("settings.{key}")
    } else {
        key.to_owned()
    }
}

/// An update of the page's list as `change` reads it: `update.key` (any value: its text, as
/// `key in object` and a template literal take it, and the path lodash's `set` makes of the value
/// itself) and `update.value` in the bridge's form.
#[derive(Debug, Clone)]
pub struct PageUpdate {
    /// `String(update.key)`.
    pub key: String,
    /// The path lodash's `set` makes of `update.key` where the setting is not nested (`objectPath`
    /// hands it the key itself), written as a path text that `lodash::set` reads the same way.
    pub path: String,
    /// The value in the bridge's form, a place where it contains itself (`{"$ppo":"ref","v":n}`)
    /// counted from the value: 0 is the value itself.
    pub value: Value,
}

impl PageUpdate {
    fn placed(self) -> (String, String, JsValue) {
        let path = if is_nested_setting(&self.key) { format!("settings.{}", self.key) } else { self.path };
        // Where it is put, a value that contains itself is inside the objects of its path: its "ref"s
        // count those too (the stored object is 0), as the page and JSON.stringify meet them there.
        let depth = lodash::cast_path(&path, &JsValue::Object(JsObject::new())).len() as i64;
        (self.key, path, JsValue::from_wire(&shift_refs(&self.value, depth)))
    }
}

// A value in the bridge's form with each "ref" index moved by `by` (not below 0).
pub(crate) use ppo_common::js_payload::shift_refs;

fn value_of<'a>(settings: &'a JsValue, key: &str) -> Option<&'a JsValue> {
    if is_nested_setting(key) {
        settings.get("settings")?.get(key)
    } else {
        settings.get(key)
    }
}

impl SettingsManager {
    /// The launcher's manager, on `<userData>/Settings`. An error (a Settings file that is not JSON,
    /// or that cannot be written when the start's fixes save) stops the launcher.
    pub fn new(app: &AppInfo, events: Events) -> Result<Self, SettingsError> {
        Self::with_store(Arc::new(SettingsFile::new(&app.paths.user_data)), default_app_settings(app), events)
    }

    /// The manager on another store and with the defaults given (tests).
    pub fn with_store(store: Arc<dyn SettingsStore>, defaults: AppSettings, events: Events) -> Result<Self, SettingsError> {
        let mut restored = match store.get_sync()? {
            JsValue::Null | JsValue::Undefined => JsValue::Object(JsObject::new()),
            other => other,
        };
        let fresh_install = key_count(&restored) == 0;

        // If the ISO file no longer exists, don't restore it
        if let JsValue::Object(root) = &mut restored {
            if let Some(JsValue::Object(settings)) = root.get_mut("settings") {
                let exists = match settings.get("isoPath") {
                    Some(JsValue::String(path)) if !path.is_empty() => Path::new(path).fs_exists(),
                    Some(other) => !other.truthy(),
                    None => true,
                };
                if !exists {
                    settings.set("isoPath", JsValue::Null);
                }
            }
        }
        let app_settings = split_match_offline_at_start(restored, store.as_ref())?;

        let saving = Arc::new(AtomicUsize::new(0));
        let (jobs, queue) = mpsc::channel::<Job>();
        {
            let saving = saving.clone();
            std::thread::Builder::new()
                .name("settings-save".into())
                .spawn(move || {
                    // (Ends when the last handle of the manager is gone.)
                    for job in queue {
                        let mut result = Ok(());
                        let began = std::time::Instant::now();
                        for (path, value) in job.updates {
                            result = futures::executor::block_on(store.set(path, value));
                            if result.is_err() {
                                break;
                            }
                        }
                        let left = saving.fetch_sub(1, Ordering::SeqCst) - 1;
                        if began.elapsed() >= SLOW_SAVE {
                            LOG.warn(slow_save_line(began.elapsed(), left));
                        }
                        let _ = job.done.send(result);
                    }
                })
                .map_err(|err| SettingsError::new(err.to_string()))?;
        }

        let defaults_value = JsValue::from_wire(&serde_json::to_value(&defaults).expect("the defaults are JSON"));
        Ok(SettingsManager(Arc::new(Inner {
            events,
            defaults,
            defaults_value,
            fresh_install,
            saving,
            state: Mutex::new(State { app_settings, listeners: Vec::new(), next_listener: 0, jobs, last_save: None }),
        })))
    }

    /// No settings were stored when the launcher started: a new install (or a reset one).
    pub fn fresh_install(&self) -> bool {
        self.0.fresh_install
    }

    /// `on("settingChange", listener)`: every change of every setting.
    pub fn on_any_setting_change(&self, listener: impl Fn(&SettingChangeEvent) + Send + Sync + 'static) -> Unsubscribe {
        let mut state = self.0.state.lock().unwrap();
        let id = state.next_listener;
        state.next_listener += 1;
        state.listeners.push((id, Arc::new(listener)));
        Unsubscribe { manager: self.clone(), id }
    }

    /// Subscribe to changes for a specific setting: `callback(value, previous_value)`, called from
    /// inside the change with no lock held (it may read and change settings). What has to happen
    /// inside the change belongs in the callback itself; anything that waits, in a task it starts.
    pub fn on_setting_change(&self, key: &str, callback: impl Fn(&Value, &Value) + Send + Sync + 'static) -> Unsubscribe {
        let key = key.to_owned();
        self.on_any_setting_change(move |event| {
            if event.key == key {
                callback(&event.value, &event.previous_value);
            }
        })
    }

    fn merged(&self) -> JsValue {
        // Join the settings with our default settings.
        // This allows us to change the defaults without persisting them
        // into the storage.
        let state = self.0.state.lock().unwrap();
        lodash::merge(&[&self.0.defaults_value, &state.app_settings])
    }

    /// `get()`, read into [`AppSettings`] (see `types.rs` for a stored value of another type).
    pub fn get(&self) -> AppSettings {
        AppSettings::read(&self.merged().to_plain(), &self.0.defaults)
    }

    /// `get()` as the object it is, in the bridge's form: what the page is given, with every key
    /// that is stored and the keys in the stored order.
    pub fn get_value(&self) -> Value {
        self.merged().to_wire()
    }

    /// `defaultAppSettings`.
    pub fn defaults(&self) -> &AppSettings {
        &self.0.defaults
    }

    /// `get().settings[key]` as it is stored (`None`: not there).
    fn setting(&self, key: &str) -> Option<JsValue> {
        self.merged().get("settings")?.get(key).cloned()
    }

    fn setting_plain(&self, key: &str) -> Value {
        self.setting(key).map_or(Value::Null, |value| value.to_plain())
    }

    pub fn get_root_slp_path(&self) -> String {
        self.get().settings.root_slp_path
    }

    pub fn get_enable_netplay_replays(&self) -> bool {
        self.get().settings.enable_netplay_replays
    }

    pub fn get_enable_monthly_subfolders(&self) -> bool {
        self.get().settings.use_monthly_subfolders
    }

    /// The setting as stored: a profile, frames, or Match Offline (common/input_delay.ts).
    pub fn get_input_delay(&self) -> i32 {
        normalize_input_delay(&self.setting_plain("inputDelay"))
    }

    /// The setting as a game takes it (Dolphin.ini `[Online] InputDelay`, input-delay.json): Match Offline as its frames,
    /// a frame less when the game is EmissaryRecomp interpolating (`interpolates`).
    pub fn get_game_input_delay(&self, interpolates: bool) -> i32 {
        input_delay_for_game(self.get_input_delay(), interpolates)
    }

    /// The frames offline play adds (common/input_delay.ts `offlineDelayFrames`): Dolphin.ini `[Online] OfflineInputDelay`.
    pub fn get_offline_delay_frames(&self, interpolates: bool) -> i32 {
        let merged = self.merged();
        let setting = |key: &str| merged.get("settings").and_then(|s| s.get(key)).cloned().unwrap_or(JsValue::Undefined);
        let offline_on = match setting("offlineInputDelay") {
            value if value.is_nullish() => true,
            value => value.truthy(),
        };
        let last_online = match setting("lastOnlineInputDelay") {
            JsValue::Number(n) => Some(n),
            _ => None,
        };
        offline_delay_frames(self.get_input_delay(), offline_on, last_online, interpolates)
    }

    pub fn get_enable_music(&self) -> bool {
        self.get().settings.enable_music
    }

    pub fn get_background_audio(&self) -> bool {
        self.get().settings.background_audio
    }

    pub fn get_quick_chat(&self) -> Vec<String> {
        normalize_quick_chat(&self.setting_plain("quickChat"))
    }

    pub fn get_disable_chat(&self) -> bool {
        self.get().settings.disable_chat
    }

    pub fn get_input_display(&self) -> InputDisplaySettings {
        normalize_input_display(&self.setting_plain("inputDisplay"))
    }

    /// Manual Clip Hotkey's buttons now (@common/clip_hotkey), 0 when it is off.
    pub fn get_clip_hotkey_buttons(&self) -> u32 {
        if !self.setting("clipOnLrz").is_some_and(|on| on.truthy()) {
            return 0;
        }
        match self.setting_plain("clipHotkeys") {
            Value::Array(history) => current_clip_buttons(&history),
            _ => current_clip_buttons(&[]),
        }
    }

    pub fn get_potato_mode(&self) -> bool {
        self.get().settings.potato_mode
    }

    pub fn get_disable_screen_shake(&self) -> bool {
        self.get().settings.disable_screen_shake
    }

    pub fn get_red_flash_l_cancel(&self) -> bool {
        self.get().settings.red_flash_l_cancel
    }

    pub fn get_hold_to_pause(&self) -> bool {
        self.get().settings.hold_to_pause
    }

    pub fn get_results_screen(&self) -> bool {
        self.get().settings.results_screen
    }

    pub fn get_waiting_room(&self) -> WaitingRoomSettings {
        self.get().settings.waiting_room
    }

    pub fn get_ranked_opponent(&self) -> String {
        self.get().settings.ranked_opponent.clone()
    }

    pub fn get_enable_stream_games(&self) -> bool {
        self.get().settings.enable_stream_games
    }

    pub fn get_netplay_network(&self) -> String {
        self.get().settings.netplay_network
    }

    pub fn get_manual_port_forward(&self) -> ManualPortSettings {
        self.get().settings.manual_port_forward
    }

    pub fn get_close_dolphin_after_spectating(&self) -> bool {
        self.get().settings.close_dolphin_after_spectating
    }

    pub fn get_save_spectated_games(&self) -> bool {
        self.get().settings.save_spectated_games
    }

    /// Where rendered highlight and clip videos go (Settings > Clips): `<Root Replay Folder>/Highlights` by default.
    pub fn get_clips_folder(&self) -> String {
        let settings = self.get().settings;
        settings.clips_folder.unwrap_or_else(|| node_path::join(&[&settings.root_slp_path, "Highlights"]))
    }

    pub fn get_dolphin_path(&self, launch_type: DolphinLaunchType) -> Option<String> {
        let settings = self.get().settings;
        match launch_type {
            DolphinLaunchType::Netplay => settings.netplay_dolphin_path,
            DolphinLaunchType::Playback => settings.playback_dolphin_path.or(settings.netplay_dolphin_path),
        }
    }

    /// Updates a single setting (nothing happens when it already has the value). See `change` for what happens when.
    ///
    /// `value` is anything that serializes: `true`, `"text"`, `None::<String>` (null), a struct,
    /// `ppo_ipc::js::undefined()` to take a root-level setting away.
    pub fn update_setting(&self, key: &str, value: impl Serialize) -> Saved {
        let update = SettingUpdate::new(key, value);
        let now = JsValue::from_wire(&update.value);
        let merged = self.merged();
        // (`===`: a list or an object never equals the one stored, so it always counts as a change.
        // Neither does a member every object has, such as "toString", while nothing is stored for it.)
        let same = match value_of(&merged, key) {
            Some(current) => current.strict_equals(&now),
            None => now.is_undefined() && !OBJECT_PROTOTYPE_KEYS.contains(&key),
        };
        if same {
            // No change, so do nothing
            return Saved::ready(Ok(()));
        }
        self.change(vec![update], None)
    }

    /// Updates several settings at once: one message to the windows for all of them.
    pub fn update_settings(&self, updates: Vec<SettingUpdate>) -> Saved {
        self.change(updates, None)
    }

    /// `update_settings` with the updates as the page sent them (`sent`, one per update): the
    /// windows are told those objects as they are (their keys in their order, a missing `value`
    /// missing): the page's list is passed on as it is.
    pub fn update_settings_as_sent(&self, updates: Vec<SettingUpdate>, sent: Vec<Value>) -> Saved {
        self.change(updates, Some(Value::Array(sent)))
    }

    /// `updateSettings(updates)` with whatever the page sent as `updates` (`sent`, told to the
    /// windows as it is) and its updates as `for (const update of updates)` found them: each key
    /// any value (`PageUpdate`).
    pub fn update_settings_from_page(&self, updates: Vec<PageUpdate>, sent: Value) -> Saved {
        self.change_at(updates.into_iter().map(PageUpdate::placed).collect(), Some(sent))
    }

    /// [`set_unsaved`](Self::set_unsaved) of updates as the page's list gave them.
    pub fn set_unsaved_from_page(&self, updates: &[PageUpdate]) {
        let mut state = self.0.state.lock().unwrap();
        for update in updates {
            let (_, path, value) = update.clone().placed();
            lodash::set(&mut state.app_settings, &path, value);
        }
    }

    /// `set(this.appSettings, this.objectPath(update.key), update.value)` for each, and nothing
    /// else: `change`'s first loop where a later update of the page's list throws before the save,
    /// the message and the events.
    pub fn set_unsaved(&self, updates: &[SettingUpdate]) {
        let mut state = self.0.state.lock().unwrap();
        for update in updates {
            lodash::set(&mut state.app_settings, &object_path(&update.key), JsValue::from_wire(&update.value));
        }
    }

    /// A change counts at once: the launcher's own copy has it, the windows are told and the subscribers run (their
    /// side effects) before this returns. The Settings file is saved behind that, one change after the other in the
    /// order they were made, and the returned promise waits for its save.
    ///
    /// The file used to be saved first. A save is a whole-file write that waits for the disk, which takes seconds on a
    /// busy one (5 to 9 s measured on a hard disk the launcher itself was installing games to), and a window's control
    /// shows the value the launcher tells it: a clicked switch stayed where it was until the disk answered, and each
    /// further click waited for the ones before it.
    fn change(&self, updates: Vec<SettingUpdate>, sent: Option<Value>) -> Saved {
        let values = updates.iter().map(|update| (update.key.clone(), object_path(&update.key), JsValue::from_wire(&update.value))).collect();
        self.change_at(values, sent)
    }

    /// `change`, each update as (its key's text, `this.objectPath(update.key)` as lodash takes it, its value).
    fn change_at(&self, values: Vec<(String, String, JsValue)>, sent: Option<Value>) -> Saved {
        let (before, saved) = {
            let mut state = self.0.state.lock().unwrap();
            let before = lodash::merge(&[&self.0.defaults_value, &state.app_settings]);
            for (_, path, value) in &values {
                lodash::set(&mut state.app_settings, path, value.clone());
            }

            // (A save that fails must not keep the later ones waiting: each job ends with its own result.)
            let (done, result) = oneshot::channel();
            let job = Job { updates: values.iter().map(|(_, path, value)| (path.clone(), value.clone())).collect(), done };
            self.0.saving.fetch_add(1, Ordering::SeqCst);
            if state.jobs.send(job).is_err() {
                self.0.saving.fetch_sub(1, Ordering::SeqCst);
            }
            let saved = Saved(
                result
                    .map(|result| result.unwrap_or_else(|_| Err(SettingsError::new("The settings were not saved: the launcher is closing"))))
                    .boxed()
                    .shared(),
            );
            state.last_save = Some(saved.clone());
            (before, saved)
        };

        // Single incremental broadcast for all changes
        let told: Vec<SettingUpdate> = values.iter().map(|(key, _, value)| SettingUpdate { key: key.clone(), value: value.to_wire() }).collect();
        match sent {
            Some(sent) => self.0.events.emit(SETTING_CHANGED_EVENT, serde_json::json!({ "updates": sent })),
            None => self.0.events.emit(SETTING_CHANGED_EVENT, SettingChanged { updates: told.clone() }),
        }

        // Emit change events for all updates (side effects handled by subscribers)
        for update in told {
            let event = SettingChangeEvent {
                previous_value: value_of(&before, &update.key).map_or_else(ppo_ipc::js::undefined, JsValue::to_wire),
                key: update.key,
                value: update.value,
            };
            // (The listeners there are when this update's turn comes, called with no lock held.)
            let listeners: Vec<Listener> = self.0.state.lock().unwrap().listeners.iter().map(|(_, listener)| listener.clone()).collect();
            for listener in listeners {
                listener(&event);
            }
        }

        saved
    }

    /// A change's save is still on its way to the Settings file.
    pub fn is_saving(&self) -> bool {
        self.0.saving.load(Ordering::SeqCst) > 0
    }

    /// Settles once every change made so far is in the Settings file (or its save failed).
    pub fn when_saved(&self) -> impl Future<Output = ()> + Send + 'static {
        let last = self.0.state.lock().unwrap().last_save.clone();
        async move {
            if let Some(last) = last {
                let _ = last.await;
            }
        }
    }
}

/// A save of the Settings file this long is logged: the page's `updateSettings` waits for its own save and every one
/// queued before it (a Play of several games waits for one at its game switch: card of 2026-12-19, launcher 0.2.62,
/// where that switch still had no answer after 20 s).
const SLOW_SAVE: std::time::Duration = std::time::Duration::from_secs(5);

const LOG: ppo_core::Scope = ppo_core::Scope::new("");

/// The line of a slow save: how long it took (a whole-file write and its fsync) and how many saves still wait.
fn slow_save_line(took: std::time::Duration, left: usize) -> String {
    format!(
        "A save of the Settings file took {} s (written and flushed to the disk), {left} more waiting",
        ppo_common::js::to_fixed(took.as_millis() as f64 / 1000.0, 1)
    )
}

/// Match Offline is its own setting since 2026-12-10 (common/input_delay.ts `INPUT_DELAY_MATCH_OFFLINE`); before,
/// its button and "How do you want to play?" stored 2 frames, which Settings showed as Match Offline. A stored 2
/// becomes Match Offline once (`matchOfflineSplit`), so it keeps showing as that and plays a frame less where
/// EmissaryRecomp interpolates; a 2 picked on the slider after that stays 2.
fn split_match_offline_at_start(app_settings: JsValue, store: &dyn SettingsStore) -> Result<JsValue, SettingsError> {
    let settings = app_settings.get("settings").filter(|settings| !settings.is_nullish()).cloned();
    if settings.as_ref().and_then(|s| s.get("matchOfflineSplit")).is_some_and(JsValue::truthy) {
        return Ok(app_settings);
    }
    let mut updates = vec![("matchOfflineSplit", JsValue::Bool(true))];
    let stored_delay = settings.as_ref().and_then(|s| s.get("inputDelay")).filter(|delay| !delay.is_undefined());
    let stored_plain = stored_delay.map(JsValue::to_plain);
    let input_delay = split_match_offline(stored_plain.as_ref());
    if input_delay != stored_plain {
        updates.push(("inputDelay", input_delay.as_ref().map_or(JsValue::Undefined, JsValue::from_wire)));
    }
    let mut settings = settings.as_ref().map(spread).unwrap_or_default();
    for (key, value) in &updates {
        settings.set(key, value.clone());
    }
    let mut root = spread(&app_settings);
    root.set("settings", JsValue::Object(settings));
    for (key, value) in &updates {
        store.set_sync(&format!("settings.{key}"), value)?;
    }
    Ok(JsValue::Object(root))
}

/// `ppo_platform::changelog_version`'s `noteLaunchVersion` takes the manager as this.
impl ppo_platform::changelog_version::LaunchVersionSettings for SettingsManager {
    type Error = SettingsError;

    fn last_run_version(&self) -> Option<String> {
        self.get().last_run_version
    }

    fn fresh_install(&self) -> bool {
        self.0.fresh_install
    }

    fn set_changelog_pending(&self, value: bool) -> impl Future<Output = Result<(), SettingsError>> {
        self.update_setting("changelogPending", value)
    }

    fn set_last_run_version(&self, version: &str) -> impl Future<Output = Result<(), SettingsError>> {
        self.update_setting("lastRunVersion", version)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::default_settings::default_app_settings_at;
    use ppo_ipc::RecordedEvents;
    use serde_json::json;
    use std::sync::Condvar;
    use std::time::{Duration, Instant};

    pub struct Save {
        pub path: String,
        pub value: JsValue,
        finish: Option<oneshot::Sender<SaveResult>>,
    }

    /// The Settings file: each save waits until the test lets it through (a busy disk).
    #[derive(Default)]
    pub struct Disk {
        stored: Mutex<Option<JsValue>>,
        saves: Mutex<Vec<Save>>,
        arrived: Condvar,
    }

    impl Disk {
        pub fn holding(stored: Value) -> Arc<Disk> {
            Arc::new(Disk { stored: Mutex::new(Some(JsValue::from_wire(&stored))), ..Default::default() })
        }

        /// The saves that reached the disk so far, as `[path, value]`.
        pub fn saves(&self) -> Vec<(String, Value)> {
            self.saves.lock().unwrap().iter().map(|save| (save.path.clone(), save.value.to_wire())).collect()
        }

        /// Waits until `count` saves have reached the disk, then a moment more for one too many.
        pub fn settle(&self, count: usize) -> usize {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut saves = self.saves.lock().unwrap();
            while saves.len() < count {
                let left = deadline.checked_duration_since(Instant::now()).expect("the save did not reach the disk");
                saves = self.arrived.wait_timeout(saves, left).unwrap().0;
            }
            drop(saves);
            std::thread::sleep(Duration::from_millis(60));
            self.saves.lock().unwrap().len()
        }

        pub fn finish(&self, index: usize, result: SaveResult) {
            let finish = self.saves.lock().unwrap()[index].finish.take().expect("a save is finished once");
            finish.send(result).unwrap();
        }
    }

    impl SettingsStore for Disk {
        fn get_sync(&self) -> Result<JsValue, SettingsError> {
            Ok(self.stored.lock().unwrap().clone().unwrap_or(JsValue::Object(JsObject::new())))
        }

        fn set_sync(&self, _: &str, _: &JsValue) -> Result<(), SettingsError> {
            Ok(())
        }

        fn set(&self, path: String, value: JsValue) -> BoxFuture<'static, SaveResult> {
            let (finish, finished) = oneshot::channel();
            self.saves.lock().unwrap().push(Save { path, value, finish: Some(finish) });
            self.arrived.notify_all();
            finished.map(|result| result.expect("the test finishes every save")).boxed()
        }
    }

    pub fn defaults() -> AppSettings {
        default_app_settings_at("/settings-manager-test/documents/Brawl Online".into())
    }

    /// A manager on a held-back disk, and what the windows were told (`told`).
    fn manager() -> (SettingsManager, Arc<Disk>, Arc<RecordedEvents>) {
        let disk = Disk::holding(json!({ "settings": { "matchOfflineSplit": true } }));
        let told = RecordedEvents::new();
        let manager = SettingsManager::with_store(disk.clone(), defaults(), Events::new(told.clone())).unwrap();
        (manager, disk, told)
    }

    /// The updates of each message to the windows.
    fn updates_told(told: &RecordedEvents) -> Vec<Value> {
        told.take()
            .into_iter()
            .map(|(channel, payload)| {
                assert_eq!(channel, "settings_settingChanged");
                payload["updates"].clone()
            })
            .collect()
    }

    fn wait(saved: Saved) -> SaveResult {
        futures::executor::block_on(saved)
    }

    #[test]
    fn counts_a_change_before_its_save_the_launchers_copy_the_windows_and_the_subscribers_have_it_at_once() {
        let (manager, disk, told) = manager();
        let seen = Arc::new(Mutex::new(Vec::new()));
        {
            let (seen, manager) = (seen.clone(), manager.clone());
            manager.clone().on_setting_change("potatoMode", move |value, previous| {
                seen.lock().unwrap().push(json!([value, previous, manager.get_potato_mode()]));
            });
        }

        let change = manager.update_settings(vec![SettingUpdate::new("potatoMode", true)]);

        // Nothing has answered from the disk yet.
        assert!(manager.get_potato_mode());
        ppo_common::assert_json_eq!(updates_told(&told), vec![json!([{ "key": "potatoMode", "value": true }])]);
        ppo_common::assert_json_eq!(*seen.lock().unwrap(), vec![json!([true, false, true])]);
        assert_eq!(disk.settle(1), 1);
        ppo_common::assert_json_eq!(disk.saves(), vec![("settings.potatoMode".to_string(), json!(true))]);
        assert!(change.clone().now_or_never().is_none());
        assert!(manager.is_saving());

        disk.finish(0, Ok(()));
        wait(change).unwrap();
        assert!(!manager.is_saving());
    }

    #[test]
    fn a_slow_save_says_how_long_and_how_many_wait() {
        assert_eq!(
            slow_save_line(std::time::Duration::from_millis(23_400), 3),
            "A save of the Settings file took 23.4 s (written and flushed to the disk), 3 more waiting"
        );
    }

    #[test]
    fn saves_the_changes_one_at_a_time_in_the_order_they_were_made_each_shown_as_it_is_made() {
        let (manager, disk, told) = manager();
        let first = manager.update_setting("potatoMode", true);
        let second = manager.update_setting("enableMusic", false);
        let third = manager.update_setting("potatoMode", false);
        ppo_common::assert_json_eq!(
            updates_told(&told).iter().map(|updates| updates[0].clone()).collect::<Vec<_>>(),
            vec![
                json!({ "key": "potatoMode", "value": true }),
                json!({ "key": "enableMusic", "value": false }),
                json!({ "key": "potatoMode", "value": false }),
            ]
        );
        assert!(!manager.get_potato_mode());
        assert!(!manager.get_enable_music());

        assert_eq!(disk.settle(1), 1);
        disk.finish(0, Ok(()));
        wait(first).unwrap();
        assert_eq!(disk.settle(2), 2);
        disk.finish(1, Ok(()));
        wait(second).unwrap();
        disk.settle(3);
        disk.finish(2, Ok(()));
        wait(third).unwrap();
        ppo_common::assert_json_eq!(
            disk.saves(),
            vec![
                ("settings.potatoMode".to_string(), json!(true)),
                ("settings.enableMusic".to_string(), json!(false)),
                ("settings.potatoMode".to_string(), json!(false)),
            ]
        );
    }

    #[test]
    fn does_nothing_for_a_value_the_setting_already_has() {
        let (manager, disk, told) = manager();
        wait(manager.update_setting("potatoMode", false)).unwrap();
        ppo_common::assert_json_eq!(updates_told(&told), Vec::<Value>::new());
        assert_eq!(disk.settle(0), 0);
        assert!(!manager.is_saving());
    }

    #[test]
    fn keeps_saving_after_a_save_that_failed() {
        let (manager, disk, _) = manager();
        let failed = manager.update_setting("potatoMode", true);
        let next = manager.update_setting("enableMusic", false);
        disk.settle(1);
        disk.finish(0, Err(SettingsError::new("EPERM: operation not permitted, rename")));
        assert!(wait(failed).unwrap_err().message.contains("EPERM"));
        assert_eq!(disk.settle(2), 2);
        disk.finish(1, Ok(()));
        wait(next).unwrap();
        assert!(!manager.is_saving());
    }

    #[test]
    fn tells_when_every_change_made_so_far_is_saved() {
        let (manager, disk, _) = manager();
        drop(manager.update_setting("potatoMode", true));
        drop(manager.update_setting("enableMusic", false));
        let mut saved = manager.when_saved().boxed();
        disk.settle(1);
        disk.finish(0, Ok(()));
        disk.settle(2);
        assert!((&mut saved).now_or_never().is_none());
        disk.finish(1, Ok(()));
        futures::executor::block_on(saved);
        assert!(!manager.is_saving());
    }


    #[test]
    fn a_handle_is_the_same_manager_from_any_thread() {
        let (manager, disk, told) = manager();
        let other = manager.clone();
        let saved = std::thread::spawn(move || other.update_setting("themeColor", "#ff0000")).join().unwrap();
        assert_eq!(manager.get().settings.theme_color.as_deref(), Some("#ff0000"));
        assert_eq!(updates_told(&told).len(), 1);
        disk.settle(1);
        disk.finish(0, Ok(()));
        wait(saved).unwrap();
        // With nothing more to save, whenSaved settles at once.
        assert!(manager.when_saved().now_or_never().is_some());
    }

    #[test]
    fn a_subscriber_can_change_settings_and_leave_from_inside_a_change() {
        let (manager, disk, told) = manager();
        let seen = Arc::new(Mutex::new(Vec::new()));
        {
            let (inner, seen) = (manager.clone(), seen.clone());
            manager.on_setting_change("isoPath", move |value, _| {
                seen.lock().unwrap().push(format!("isoPath {value}"));
                drop(inner.update_setting("launchGameOnPlay", false));
            });
        }
        let unsubscribe = {
            let seen = seen.clone();
            manager.on_any_setting_change(move |event| seen.lock().unwrap().push(format!("any {} {} was {}", event.key, event.value, event.previous_value)))
        };
        drop(manager.update_settings(vec![SettingUpdate::new("isoPath", "D:\\b.iso"), SettingUpdate::new("pendingUpdateVersion", "1.0.0")]));
        unsubscribe.unsubscribe();
        drop(manager.update_setting("pendingUpdateVersion", ppo_ipc::js::undefined()));
        // The same value again changes nothing: no message, no save.
        drop(manager.update_setting("pendingUpdateVersion", ppo_ipc::js::undefined()));

        assert_eq!(
            *seen.lock().unwrap(),
            [
                "isoPath \"D:\\\\b.iso\"",
                // The change made from inside the first one's subscriber is whole before the first goes on.
                "any launchGameOnPlay false was true",
                "any isoPath \"D:\\\\b.iso\" was null",
                "any pendingUpdateVersion \"1.0.0\" was {\"$ppo\":\"undefined\"}",
            ]
        );
        ppo_common::assert_json_eq!(
            updates_told(&told),
            vec![
                json!([{ "key": "isoPath", "value": "D:\\b.iso" }, { "key": "pendingUpdateVersion", "value": "1.0.0" }]),
                json!([{ "key": "launchGameOnPlay", "value": false }]),
                json!([{ "key": "pendingUpdateVersion", "value": { "$ppo": "undefined" } }]),
            ]
        );
        assert_eq!(manager.get().pending_update_version, None);
        // The saves are queued in the order the changes were made: the outer one first.
        for index in 0..4 {
            disk.settle(index + 1);
            disk.finish(index, Ok(()));
        }
        assert_eq!(
            disk.saves().into_iter().map(|(path, _)| path).collect::<Vec<_>>(),
            ["settings.isoPath", "pendingUpdateVersion", "settings.launchGameOnPlay", "pendingUpdateVersion"]
        );
    }

    #[test]
    fn the_getters_read_what_is_stored() {
        let disk = Disk::holding(json!({
            "settings": {
                "matchOfflineSplit": true,
                "inputDelay": -4,
                "lastOnlineInputDelay": 3,
                "quickChat": ["hi"],
                "inputDisplay": { "enabled": true, "width": 5000 },
                "clipOnLrz": 1,
                "clipHotkeys": [{ "buttons": 16, "since": 0 }],
                "clipsFolder": null,
                "rootSlpPath": "D:\\Replays",
                "netplayDolphinPath": "D:\\Dolphin.exe",
                "unknownToThisVersion": { "kept": true },
            },
            "lastRunVersion": "0.2.48",
        }));
        let manager = SettingsManager::with_store(disk, defaults(), Events::new(RecordedEvents::new())).unwrap();
        assert!(!manager.fresh_install());
        assert_eq!(manager.get_input_delay(), -4);
        assert_eq!(manager.get_game_input_delay(false), 2);
        assert_eq!(manager.get_game_input_delay(true), 1);
        assert_eq!(manager.get_offline_delay_frames(false), 1);
        let quick_chat = manager.get_quick_chat();
        assert_eq!(quick_chat.len(), 16);
        assert_eq!((quick_chat[0].as_str(), quick_chat[1].as_str()), ("hi", "brb"));
        assert_eq!(manager.get_input_display(), InputDisplaySettings { enabled: true, x: 20, y: 467, width: 600, replays: None });
        assert_eq!(manager.get_clip_hotkey_buttons(), 16);
        if cfg!(windows) {
            assert_eq!(manager.get_clips_folder(), "D:\\Replays\\Highlights");
        }
        assert_eq!(manager.get_dolphin_path(DolphinLaunchType::Netplay).as_deref(), Some("D:\\Dolphin.exe"));
        assert_eq!(manager.get_dolphin_path(DolphinLaunchType::Playback).as_deref(), Some("D:\\Dolphin.exe"));
        assert_eq!(manager.get_root_slp_path(), "D:\\Replays");
        assert_eq!(manager.get().last_run_version.as_deref(), Some("0.2.48"));
        // What this version does not know is still in the object the page is given, after the known keys.
        let value = manager.get_value();
        let keys: Vec<&String> = value["settings"].as_object().unwrap().keys().collect();
        assert_eq!(keys.len(), SETTINGS_KEYS.len() + 1);
        assert_eq!(keys.last().unwrap().as_str(), "unknownToThisVersion");
        assert_eq!(value.as_object().unwrap().keys().collect::<Vec<_>>(), ["accounts", "settings", "lastRunVersion"]);
    }

    #[test]
    fn notes_the_launch_version_through_the_platforms_trait() {
        use ppo_platform::changelog_version::note_launch_version;
        let (manager, disk, told) = manager();
        let finisher = {
            let disk = disk.clone();
            std::thread::spawn(move || {
                for index in 0..2 {
                    disk.settle(index + 1);
                    disk.finish(index, Ok(()));
                }
            })
        };
        futures::executor::block_on(note_launch_version(&manager, "0.2.49")).unwrap();
        finisher.join().unwrap();
        ppo_common::assert_json_eq!(
            updates_told(&told),
            vec![json!([{ "key": "changelogPending", "value": true }]), json!([{ "key": "lastRunVersion", "value": "0.2.49" }])]
        );
        assert_eq!(manager.get().changelog_pending, Some(true));
    }
}
