//! What a changed setting does besides being stored (the Dolphins' Dolphin.ini, a running game's
//! files, the updater), the two fixes made when the launcher starts, and the page's endpoints.
//!
//! The Dolphin manager, the replays module's `withOwnReplayFolder` and the updater are taken as
//! [`DolphinManagerForSettings`] and two closures ([`SettingsSetup`]): the crates that hold them
//! come after this one.
//!
//! A subscriber here is a task nobody awaits: it runs up to its first wait inside
//! the change (so its Dolphin.ini write takes its turn before anything that comes after the change),
//! the rest follows by itself, and a failure is an unhandled rejection in the log. [`Tasks::start`]
//! starts one. What follows its first wait runs on the runtime's threads, so two subscribers of one
//! batch may write Dolphin.ini in either order (each write is whole; the file ends the same).
//! A future of [`DolphinManagerForSettings`] takes its turn on Dolphin.ini when it is first polled
//! (as `IniFile::modify` does): the subscriber polls it once inside the change.
//!
//! An unhandled rejection is logged as one line, `Unhandled rejection Error: <message>`, with no
//! stack; a failed save in the last online delay's watch is logged as `Error: <message>` also when
//! it was a `SyntaxError`. When the `isoPath` subscriber's save of `launchGameOnPlay` fails, the
//! Dolphins are not given the disc's folder either; when one of the two Dolphins' writes fails, the
//! other still runs and what follows (`sendInputDisplayToGame`) does not.

use crate::ipc::{GET_APP_SETTINGS_SYNC, UPDATE_SETTINGS};
use crate::js_value::JsValue;
use crate::settings_manager::{PageUpdate, SettingsManager};
use crate::SettingsError;
use futures::future::BoxFuture;
use futures::stream::FuturesUnordered;
use futures::{FutureExt, StreamExt};
use ppo_common::input_display::InputDisplaySettings;
use ppo_common::launcher_update::{get_launcher_update_mode, LauncherUpdateMode};
use ppo_common::waiting_room::WaitingRoomSettings;
use ppo_core::{Platform, Scope};
use ppo_dolphin_base::config::config::PartialSyncedDolphinSettings;
use ppo_dolphin_base::input_delay_handoff::InputDelayChange;
use ppo_dolphin_base::last_online_delay::{watch_last_online_delay, LastOnlineDelayHost};
use ppo_dolphin_base::node_path;
use ppo_dolphin_base::types::{DolphinClosedEvent, DolphinEvent, DolphinLaunchType};
use ppo_dolphin_base::{DolphinError, DolphinResult};
use ppo_ipc::{IpcError, Registry, Success};
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

/// The unscoped log.
const LOG: Scope = Scope::new("");

/// What this module uses of a Dolphin installation (`dolphinManager.getInstallation(launchType)`).
pub trait DolphinInstallationForSettings: Send + Sync {
    /// `installation.userFolder`.
    fn user_folder(&self) -> String;
    /// `installation.addGamePath(gameDir)`.
    fn add_game_path<'a>(&'a self, game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>>;
    /// `installation.setDefaultIso(isoPath)`.
    fn set_default_iso<'a>(&'a self, iso_path: &'a str) -> BoxFuture<'a, DolphinResult<()>>;
    /// `installation.updateSettings(options)`.
    fn update_settings(&self, options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>>;
}

/// `dolphinManager.inputDelayForRunningGame()`'s answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputDelayForGame {
    pub input_delay: i32,
    pub offline_input_delay: i32,
}

/// What this module (and `watch_last_online_delay`, which it starts) uses of the `DolphinManager`.
pub trait DolphinManagerForSettings: Send + Sync + 'static {
    /// `dolphinManager.getInstallation(launchType)`.
    fn get_installation(&self, launch_type: DolphinLaunchType) -> Arc<dyn DolphinInstallationForSettings>;
    /// `dolphinManager.inputDelayForRunningGame()`.
    fn input_delay_for_running_game(&self) -> BoxFuture<'_, DolphinResult<InputDelayForGame>>;
    /// `dolphinManager.sendInputDelayToGame(change)`.
    fn send_input_delay_to_game(&self, change: InputDelayChange) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendInputDisplayToGame(inputDisplay)`.
    fn send_input_display_to_game(&self, input_display: InputDisplaySettings) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendClipHotkeyToGame(buttons)`.
    fn send_clip_hotkey_to_game(&self, buttons: u32) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.writeQuickChat()`.
    fn write_quick_chat(&self) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendChatSettingsToGame(disableChat)`.
    fn send_chat_settings_to_game(&self, disable_chat: bool) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendRankDisplayToGame(shown)`.
    fn send_rank_display_to_game(&self, shown: bool) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendRankedOpponentToGame(view)`.
    fn send_ranked_opponent_to_game(&self, view: &str) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.sendWaitingRoomToGame(room)`.
    fn send_waiting_room_to_game(&self, room: WaitingRoomSettings) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.installDolphin(dolphinType)`.
    fn install_dolphin(&self, dolphin_type: DolphinLaunchType) -> BoxFuture<'_, DolphinResult<()>>;
    /// `dolphinManager.events.subscribe(listener)`. Nothing takes the listener off.
    fn subscribe_events(&self, listener: Box<dyn Fn(&DolphinEvent) + Send + Sync>);
    /// `dolphinManager.isNetplayRunning()`.
    fn is_netplay_running(&self) -> bool;
    /// `dolphinManager.isEmissaryRunning()`.
    fn is_emissary_running(&self) -> bool;
    /// `dolphinManager.netplayOnlineDir()`.
    fn netplay_online_dir(&self) -> String;
}

/// `withOwnReplayFolder(netplayUserFolder, rootSlpPath, extraSlpPaths)` (ppo-replays'
/// `own_replay_folder::with_own_replay_folder`):
/// the extra folders with Dolphin's own one added, or `None` when nothing changes. It reads folders,
/// so it is called on a thread that may wait.
pub type WithOwnReplayFolder = Arc<dyn Fn(&str, &str, &[String]) -> Option<Vec<String>> + Send + Sync>;

/// `setupSettingsIpc`'s arguments, and what its imports gave it.
pub struct SettingsSetup {
    pub settings_manager: SettingsManager,
    pub dolphin_manager: Arc<dyn DolphinManagerForSettings>,
    pub with_own_replay_folder: WithOwnReplayFolder,
    /// Whether the updater installs a downloaded update when the launcher quits.
    pub set_auto_install_on_app_quit: Arc<dyn Fn(bool) + Send + Sync>,
    /// `process.platform`.
    pub platform: Platform,
}

/// What a subscriber's task ends with when it fails: the error as the log prints it.
struct Rejection(String);

impl From<SettingsError> for Rejection {
    fn from(err: SettingsError) -> Self {
        Rejection(err.to_string())
    }
}

impl From<DolphinError> for Rejection {
    fn from(err: DolphinError) -> Self {
        // `${err}`: the class's name (DiskSpaceError) or "Error".
        Rejection(err.js_string())
    }
}

type Outcome = Result<(), Rejection>;

/// The tasks this module starts without awaiting them.
#[derive(Clone)]
struct Tasks(tokio::runtime::Handle);

impl Tasks {
    /// Calls an async function as JavaScript does: it runs here and now up to its first wait, and
    /// the rest goes on by itself on the launcher's runtime. `failed` gets what it threw.
    fn start(&self, body: impl Future<Output = Outcome> + Send + 'static, failed: fn(String)) {
        let mut task: BoxFuture<'static, ()> = async move {
            if let Err(Rejection(error)) = body.await {
                failed(error);
            }
        }
        .boxed();
        let _runtime = self.0.enter();
        let waker = futures::task::noop_waker();
        if task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
            self.0.spawn(task);
        }
    }
}

/// Nobody awaits or catches a subscriber: its failure is logged as an unhandled rejection.
fn unhandled_rejection(error: String) {
    LOG.error(format!("Unhandled rejection {error}"));
}

/// `.catch(log.error)`.
fn log_error(error: String) {
    LOG.error(error);
}

/// An `await` goes on a turn later even when what it waited for was there already: what follows
/// it never runs inside the change that called the subscriber.
struct NextTurn(bool);

impl Future for NextTurn {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.0 {
            return Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        Poll::Pending
    }
}

/// `await Promise.all(parts)`: all of them started in their order; the first failure is the answer
/// at once, and the others go on by themselves.
async fn all(parts: Vec<BoxFuture<'static, DolphinResult<()>>>) -> DolphinResult<()> {
    let mut running: FuturesUnordered<_> = parts.into_iter().collect();
    while let Some(result) = running.next().await {
        if let Err(err) = result {
            if !running.is_empty() {
                tokio::spawn(async move { while running.next().await.is_some() {} });
            }
            return Err(err);
        }
    }
    Ok(())
}

/// `String(value)` of a value that is no text, for an option Dolphin.ini takes as text.
fn js_string(value: &JsValue) -> String {
    string_of(value)
}

/// A changed setting's value as a text option (`{ replayPath }`): `None` when it is `undefined`
/// (`setOnlineSettings` leaves the option alone).
fn text_option(value: &Value) -> Option<String> {
    match JsValue::from_wire(value) {
        JsValue::Undefined => None,
        other => Some(js_string(&other)),
    }
}

/// A changed setting's value as an on/off option (`convertBooleanToIniVal`: on when truthy).
fn flag_option(value: &Value) -> Option<bool> {
    match JsValue::from_wire(value) {
        JsValue::Undefined => None,
        other => Some(other.truthy()),
    }
}

fn truthy(value: &Value) -> bool {
    JsValue::from_wire(value).truthy()
}

/// `path.dirname(isoPath)`'s argument: Node throws for anything but a text.
fn path_argument(value: &Value) -> Result<String, Rejection> {
    let received = match JsValue::from_wire(value) {
        JsValue::String(path) => return Ok(path),
        JsValue::Bool(flag) => format!("type boolean ({flag})"),
        JsValue::Number(number) => format!("type number ({})", ppo_common::js::number_to_string(number)),
        JsValue::Array(_) => "an instance of Array".into(),
        JsValue::Date(_) => "an instance of Date".into(),
        _ => "an instance of Object".into(),
    };
    Err(Rejection(format!("TypeError [ERR_INVALID_ARG_TYPE]: The \"path\" argument must be of type string. Received {received}")))
}

/// The input display as `updateSettings` takes it. (Through its JSON: dolphin_base has its own
/// copy of the type until it takes ppo_common's.)
fn input_display_option(input_display: InputDisplaySettings) -> PartialSyncedDolphinSettings {
    serde_json::from_value(serde_json::json!({ "inputDisplay": input_display })).expect("the input display is an option of updateSettings")
}

const BOTH: [DolphinLaunchType; 2] = [DolphinLaunchType::Netplay, DolphinLaunchType::Playback];

/// `installation.updateSettings(options)` of each of `launch_types`, as the parts of an [`all`].
fn update_each(
    dolphin: &Arc<dyn DolphinManagerForSettings>,
    launch_types: &[DolphinLaunchType],
    options: &PartialSyncedDolphinSettings,
) -> Vec<BoxFuture<'static, DolphinResult<()>>> {
    launch_types
        .iter()
        .map(|launch_type| {
            let installation = dolphin.get_installation(*launch_type);
            let options = options.clone();
            async move { installation.update_settings(options).await }.boxed()
        })
        .collect()
}

/// `setupSettingsIpc({ settingsManager, dolphinManager })`. Called inside the launcher's tokio runtime.
pub fn setup(registry: &mut Registry, deps: SettingsSetup) {
    let SettingsSetup { settings_manager, dolphin_manager, with_own_replay_folder, set_auto_install_on_app_quit, platform } = deps;
    let tasks = Tasks(tokio::runtime::Handle::current());

    // NEW: Subscribe to setting changes for side effects
    // This inverts the dependency - SettingsManager doesn't need to know about DolphinManager
    setup_settings_subscriptions(&settings_manager, &dolphin_manager, &tasks, set_auto_install_on_app_quit, platform);
    // The last online game's delay, for the offline input delay on Automatic.
    // (Nothing stops the watch: it runs as long as the launcher.)
    std::mem::forget(watch_last_online_delay(Arc::new(LastOnlineDelay {
        dolphin_manager: dolphin_manager.clone(),
        settings_manager: settings_manager.clone(),
    })));
    // "Play Button Action" (Launch Project+ / Launch Dolphin) is gone: Play always boots the game
    // (Settings > Game > "Play Project+ with" picks the engine), and Configure Dolphin opens Dolphin
    // without one. Whoever had Launch Dolphin gets Play's game again.
    if !settings_manager.get().settings.launch_game_on_play {
        let saved = settings_manager.update_setting("launchGameOnPlay", true);
        tasks.start(async move { Ok(saved.await?) }, unhandled_rejection);
    }
    list_own_replay_folder(&settings_manager, &dolphin_manager, &tasks, with_own_replay_folder);

    // Synchronous getter
    let settings = settings_manager.clone();
    registry.handle_sync(GET_APP_SETTINGS_SYNC, move || Ok(settings.get_value()));

    // Generic batch update
    handle_update_settings(registry, settings_manager);
}

/// `ipc_updateSettings.main!.handle(async ({ updates }) => { await settingsManager.updateSettings(updates); ... })`
/// with the payload taken as JavaScript would take it (tests/update_payload_golden.rs):
///
/// - no payload: the destructuring's TypeError;
/// - `updates` that is not iterable (missing, null, a number, an object, a Date): `for (const update of updates)`'s
///   TypeError, before anything changes. Its text is "e is not iterable", the variable's name in the minified
///   handler of earlier launcher versions, which the page may show;
/// - a list with `null` or `undefined` in it: the updates before it are made in the launcher's copy only (no save, no
///   message, no event), then "Cannot read properties of null (reading 'key')";
/// - anything else `for...of` goes through (a text by its characters, a Map by its entries, a Set, a typed array)
///   gives its items as updates; an item's `key` and `value` are its own properties (a primitive's, a list's are
///   undefined), the key any value (`PageUpdate`), and the windows are told `updates` as it was sent;
/// - after the handler, the payload is written as JSON for its hash (js_payload::hashed): a BigInt in it rejects then, the
///   change made and saved.
///
/// Also: a key that is a RegExp, a wrapper object or a Date is its `String()` (a RegExp "/a.b/gi" is the path `"/a"`
/// then `"b/gi"`), as is a Dolphin.ini text option's value; a String object as the list is gone through by its
/// characters; a value that contains itself is kept in the manager's copy while the save's JSON.stringify throws the
/// circle's TypeError, so the file is not written and the call rejects with it. A value with a "ref" to the update,
/// the list or the payload around it is taken as a "ref" to the value itself.
///
/// The handler takes the bridge's value (`handle_wire`): a null payload is null, an `undefined` in the list undefined.
pub fn handle_update_settings(registry: &mut Registry, settings: SettingsManager) {
    registry.handle_wire(UPDATE_SETTINGS, move |payload: Value| {
        let settings = settings.clone();
        async move {
            let (updates, sent) = updates_of(&payload, &settings)?;
            settings.update_settings_from_page(updates, sent).await?;
            // The IPC hash: JSON.stringify of the payload throws for a BigInt and for a cycle.
            ppo_common::js_payload::hashed(&JsValue::from_wire(&payload), Success::OK)
        }
    });
}

fn tag(value: &Value) -> Option<&str> {
    value.as_object()?.get("$ppo")?.as_str()
}

/// `v[key]` of a value that is not undefined or null: a plain object's own property; a primitive's,
/// a list's and another object's (the keys read here are no methods) are undefined.
fn prop(v: &JsValue, key: &str) -> JsValue {
    match v {
        JsValue::Object(object) => object.get(key).cloned().unwrap_or(JsValue::Undefined),
        _ => JsValue::Undefined,
    }
}

/// The items `for (const update of updates)` goes through, or None when `updates` is not iterable.
fn iterated(updates: &JsValue) -> Option<Vec<JsValue>> {
    match updates {
        JsValue::Array(items) => Some(items.clone()),
        // (By code points: a pair is one item.)
        JsValue::String(text) => Some(text.chars().map(|c| JsValue::String(c.to_string())).collect()),
        JsValue::Other(tagged) => {
            let v = tagged.get("v");
            match tag(tagged)? {
                // (A String object as its text.)
                "stringObject" => iterated(&JsValue::from_wire(v?)),
                "map" => Some(v?.as_array()?.iter().map(|pair| JsValue::Array(pair.as_array().map(|kv| kv.iter().map(JsValue::from_wire).collect()).unwrap_or_default())).collect()),
                "set" => Some(v?.as_array()?.iter().map(JsValue::from_wire).collect()),
                "bytes" => typed_array_items(tagged.get("t").and_then(Value::as_str).unwrap_or("Uint8Array"), &ppo_ipc::js::base64_decode(v?.as_str()?)?),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A typed array's elements (an ArrayBuffer and a DataView are not iterable).
fn typed_array_items(t: &str, bytes: &[u8]) -> Option<Vec<JsValue>> {
    let numbers = |size: usize, read: &dyn Fn(&[u8]) -> f64| Some(bytes.chunks_exact(size).map(|b| JsValue::Number(read(b))).collect());
    let bigints = |read: &dyn Fn(&[u8]) -> String| {
        Some(bytes.chunks_exact(8).map(|b| JsValue::Other(serde_json::json!({ "$ppo": "bigint", "v": read(b) }))).collect())
    };
    match t {
        "Uint8Array" | "Uint8ClampedArray" => numbers(1, &|b| f64::from(b[0])),
        "Int8Array" => numbers(1, &|b| f64::from(b[0] as i8)),
        "Uint16Array" => numbers(2, &|b| f64::from(u16::from_le_bytes([b[0], b[1]]))),
        "Int16Array" => numbers(2, &|b| f64::from(i16::from_le_bytes([b[0], b[1]]))),
        "Uint32Array" => numbers(4, &|b| f64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Int32Array" => numbers(4, &|b| f64::from(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float32Array" => numbers(4, &|b| f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))),
        "Float64Array" => numbers(8, &|b| f64::from_le_bytes(b.try_into().expect("8 bytes"))),
        "BigInt64Array" => bigints(&|b| i64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()),
        "BigUint64Array" => bigints(&|b| u64::from_le_bytes(b.try_into().expect("8 bytes")).to_string()),
        _ => None,
    }
}

/// `String(v)`, for a key and for an option Dolphin.ini takes as text: ppo-common's `js_payload::string_of` (a RegExp
/// "/source/flags", a wrapper object its primitive's text, a Date its text), with a typed array's text (its elements
/// joined, which ppo-common's does not have) also inside lists.
fn string_of(v: &JsValue) -> String {
    match v {
        JsValue::Array(items) => items.iter().map(|item| if item.is_nullish() { String::new() } else { string_of(item) }).collect::<Vec<_>>().join(","),
        JsValue::Other(tagged) if tag(tagged) == Some("bytes") => match iterated(v) {
            Some(items) => items.iter().map(string_of).collect::<Vec<_>>().join(","),
            None => format!("[object {}]", tagged.get("t").and_then(Value::as_str).unwrap_or("ArrayBuffer")),
        },
        other => ppo_common::js_payload::string_of(other),
    }
}

/// lodash's `toKey`: `String`, with -0 as "-0".
fn to_key(v: &JsValue) -> String {
    match v {
        JsValue::Number(n) if *n == 0.0 && n.is_sign_negative() => "-0".into(),
        other => string_of(other),
    }
}

/// A path text that `lodash::set` reads as the one property `key`.
fn one_key(key: &str) -> String {
    format!("[\"{}\"]", key.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The path lodash's `set` makes of a key that is no text (`castPath`): a list's items each as a key, a number,
/// boolean, null or undefined as one key, anything else as its text taken as a path.
fn path_of(key: &JsValue) -> String {
    match key {
        JsValue::String(text) => text.clone(),
        JsValue::Array(items) => items.iter().map(|item| one_key(&to_key(item))).collect(),
        JsValue::Undefined | JsValue::Null | JsValue::Bool(_) | JsValue::Number(_) => one_key(&to_key(key)),
        other => string_of(other),
    }
}

/// The updates of `{ updates }`, or the TypeError reading them throws; with `updates` as it was sent.
fn updates_of(payload: &Value, settings: &SettingsManager) -> Result<(Vec<PageUpdate>, Value), IpcError> {
    let type_error = |message: &str| IpcError::named("TypeError", message);
    let payload_value = JsValue::from_wire(payload);
    match payload_value {
        JsValue::Undefined => return Err(type_error("Cannot destructure property 'updates' of 'undefined' as it is undefined.")),
        JsValue::Null => return Err(type_error("Cannot destructure property 'updates' of 'object null' as it is null.")),
        _ => {}
    }
    let updates = prop(&payload_value, "updates");
    let Some(items) = iterated(&updates) else {
        return Err(type_error("e is not iterable"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        if item.is_nullish() {
            settings.set_unsaved_from_page(&out);
            let nothing = if item.is_undefined() { "undefined" } else { "null" };
            return Err(type_error(&format!("Cannot read properties of {nothing} (reading 'key')")));
        }
        let key = prop(item, "key");
        // (The value's "ref"s counted from the value: in a list or a Set of updates it is inside the payload, the list
        // and the update. A "ref" to one of those three is not modelled: it is taken as the value itself.)
        let inside = if matches!(updates, JsValue::Array(_)) || tag_of(&updates) == Some("set") { 3 } else { 0 };
        let value = crate::settings_manager::shift_refs(&prop(item, "value").to_wire(), -inside);
        out.push(PageUpdate { key: string_of(&key), path: path_of(&key), value });
    }
    Ok((out, updates.to_wire()))
}

fn tag_of(v: &JsValue) -> Option<&str> {
    match v {
        JsValue::Other(tagged) => tag(tagged),
        _ => None,
    }
}

/// `watchLastOnlineDelay(dolphinManager, settingsManager)`'s two arguments.
struct LastOnlineDelay {
    dolphin_manager: Arc<dyn DolphinManagerForSettings>,
    settings_manager: SettingsManager,
}

impl LastOnlineDelayHost for LastOnlineDelay {
    fn is_netplay_running(&self) -> bool {
        self.dolphin_manager.is_netplay_running()
    }

    fn is_emissary_running(&self) -> bool {
        self.dolphin_manager.is_emissary_running()
    }

    fn netplay_online_dir(&self) -> String {
        self.dolphin_manager.netplay_online_dir()
    }

    fn last_online_input_delay(&self) -> Option<f64> {
        self.settings_manager.get().settings.last_online_input_delay
    }

    fn update_last_online_input_delay(&self, delay: i32) -> BoxFuture<'_, DolphinResult<()>> {
        let saved = self.settings_manager.update_setting("lastOnlineInputDelay", delay);
        async move { saved.await.map_err(|err| DolphinError::new(err.message)) }.boxed()
    }
}

/// Setup subscriptions to setting changes
/// Each module handles its own side effects by subscribing to relevant settings
fn setup_settings_subscriptions(
    settings_manager: &SettingsManager,
    dolphin_manager: &Arc<dyn DolphinManagerForSettings>,
    tasks: &Tasks,
    set_auto_install_on_app_quit: Arc<dyn Fn(bool) + Send + Sync>,
    platform: Platform,
) {
    // `settingsManager.onSettingChange(key, async (value) => { ... })`
    let subscribe = |key: &str, subscriber: Box<dyn Fn(Value) -> BoxFuture<'static, Outcome> + Send + Sync>| {
        let tasks = tasks.clone();
        let _ = settings_manager.on_setting_change(key, move |value, _| tasks.start(subscriber(value.clone()), unhandled_rejection));
    };
    // One option of the netplay Dolphin: `installation.updateSettings({ <option>: value })`.
    let netplay_option = |key: &str, options: fn(&Value) -> PartialSyncedDolphinSettings| {
        let dolphin = dolphin_manager.clone();
        subscribe(
            key,
            Box::new(move |value| {
                let dolphin = dolphin.clone();
                async move {
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    installation.update_settings(options(&value)).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    };
    // The same option of both Dolphins.
    let both_option = |key: &str, options: fn(&Value) -> PartialSyncedDolphinSettings| {
        let dolphin = dolphin_manager.clone();
        subscribe(
            key,
            Box::new(move |value| {
                let dolphin = dolphin.clone();
                async move {
                    all(update_each(&dolphin, &BOTH, &options(&value))).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    };

    // Subscribe to ISO path changes
    {
        let (settings, dolphin) = (settings_manager.clone(), dolphin_manager.clone());
        subscribe(
            "isoPath",
            Box::new(move |iso_path| {
                let (settings, dolphin) = (settings.clone(), dolphin.clone());
                async move {
                    if truthy(&iso_path) {
                        // A disc to boot: Play launches P+ again.
                        let saved = settings.update_setting("launchGameOnPlay", true);
                        NextTurn(false).await;
                        saved.await?;

                        let iso_path = path_argument(&iso_path)?;
                        let game_dir = node_path::dirname(&iso_path);
                        let netplay_install = dolphin.get_installation(DolphinLaunchType::Netplay);
                        let playback_install = dolphin.get_installation(DolphinLaunchType::Playback);
                        // Both netplay writes read, change and save the same Dolphin.ini: run them one after the
                        // other, or the later save puts back the value the earlier one replaced.
                        let netplay_dir = game_dir.clone();
                        all(vec![
                            async move {
                                netplay_install.add_game_path(&netplay_dir).await?;
                                netplay_install.set_default_iso(&iso_path).await
                            }
                            .boxed(),
                            async move { playback_install.add_game_path(&game_dir).await }.boxed(),
                        ])
                        .await?;
                    }
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    netplay_option("rootSlpPath", |replay_path| PartialSyncedDolphinSettings { replay_path: text_option(replay_path), ..Default::default() });

    netplay_option("enableNetplayReplays", |enable_netplay_replays| PartialSyncedDolphinSettings {
        enable_netplay_replays: flag_option(enable_netplay_replays),
        ..Default::default()
    });

    netplay_option("useMonthlySubfolders", |enable_monthly_subfolders| PartialSyncedDolphinSettings {
        enable_monthly_subfolders: flag_option(enable_monthly_subfolders),
        ..Default::default()
    });

    // As the game open takes it: Match Offline as its frames, a frame less in an EmissaryRecomp that interpolates.
    {
        let dolphin = dolphin_manager.clone();
        subscribe(
            "inputDelay",
            Box::new(move |_| {
                let dolphin = dolphin.clone();
                async move {
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    let InputDelayForGame { input_delay, offline_input_delay } = dolphin.input_delay_for_running_game().await?;
                    installation
                        .update_settings(PartialSyncedDolphinSettings {
                            input_delay: Some(input_delay.into()),
                            offline_input_delay: Some(offline_input_delay.into()),
                            ..Default::default()
                        })
                        .await?;
                    // A running game changes it at once, mid-game too.
                    dolphin
                        .send_input_delay_to_game(InputDelayChange {
                            input_delay: Some(f64::from(input_delay)),
                            offline_delay: Some(f64::from(offline_input_delay)),
                        })
                        .await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // The offline input delay follows the switch, and on Automatic the delay of the last online game
    // (common/input_delay.ts): only the offline frames change, never the online delay of a game running.
    for key in ["offlineInputDelay", "lastOnlineInputDelay"] {
        let dolphin = dolphin_manager.clone();
        subscribe(
            key,
            Box::new(move |_| {
                let dolphin = dolphin.clone();
                async move {
                    let InputDelayForGame { offline_input_delay, .. } = dolphin.input_delay_for_running_game().await?;
                    dolphin
                        .get_installation(DolphinLaunchType::Netplay)
                        .update_settings(PartialSyncedDolphinSettings { offline_input_delay: Some(offline_input_delay.into()), ..Default::default() })
                        .await?;
                    dolphin
                        .send_input_delay_to_game(InputDelayChange { input_delay: None, offline_delay: Some(f64::from(offline_input_delay)) })
                        .await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // Background Audio: both Dolphins (EmissaryRecomp's Config.toml gets it at each start).
    both_option("backgroundAudio", |background_audio| PartialSyncedDolphinSettings {
        background_audio: flag_option(background_audio),
        ..Default::default()
    });

    // Replays and spectated games play with the same music setting as the game.
    both_option("enableMusic", |enable_music| PartialSyncedDolphinSettings { enable_music: flag_option(enable_music), ..Default::default() });

    // Both Dolphins: the games this PC plays or spectates. Replays and clips always draw the whole
    // stage (GameBridge ignores it in a replay, a render has it off on its command line).
    both_option("potatoMode", |potato_mode| PartialSyncedDolphinSettings { potato_mode: flag_option(potato_mode), ..Default::default() });

    // Both Dolphins: replays and spectated games are watched the same way (and clips render so).
    both_option("disableScreenShake", |disable_screen_shake| PartialSyncedDolphinSettings {
        disable_screen_shake: flag_option(disable_screen_shake),
        ..Default::default()
    });

    // Only the games this PC plays (GameBridge leaves it off in a playback).
    netplay_option("redFlashLCancel", |red_flash_l_cancel| PartialSyncedDolphinSettings {
        red_flash_l_cancel: flag_option(red_flash_l_cancel),
        ..Default::default()
    });

    // Only the games this PC plays (GameBridge leaves it off in a playback).
    netplay_option("holdToPause", |hold_to_pause| PartialSyncedDolphinSettings {
        hold_to_pause: flag_option(hold_to_pause),
        ..Default::default()
    });

    // Only the games this PC plays (GameBridge leaves it off in a playback).
    netplay_option("resultsScreen", |results_screen| PartialSyncedDolphinSettings {
        results_screen: flag_option(results_screen),
        ..Default::default()
    });

    // The input display: the game and the playback Dolphin draw it (replays, spectated games and
    // rendered videos: every player's, when Show in replays is on), and a running one moves it at once.
    {
        let (settings, dolphin) = (settings_manager.clone(), dolphin_manager.clone());
        subscribe(
            "inputDisplay",
            Box::new(move |_| {
                let (settings, dolphin) = (settings.clone(), dolphin.clone());
                async move {
                    let input_display = settings.get_input_display();
                    // The playback Dolphin's is Show in replays.
                    let mut updates = update_each(&dolphin, &[DolphinLaunchType::Netplay], &input_display_option(input_display.for_play()));
                    updates.extend(update_each(&dolphin, &[DolphinLaunchType::Playback], &input_display_option(input_display.for_replays())));
                    all(updates).await?;
                    dolphin.send_input_display_to_game(input_display).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // Manual Clip Hotkey: the game's "Clip Saved" (a running one takes it within a second, from its next game).
    for key in ["clipOnLrz", "clipHotkeys"] {
        let (settings, dolphin) = (settings_manager.clone(), dolphin_manager.clone());
        subscribe(
            key,
            Box::new(move |_| {
                let (settings, dolphin) = (settings.clone(), dolphin.clone());
                async move {
                    let clip_hotkey = settings.get_clip_hotkey_buttons();
                    dolphin
                        .get_installation(DolphinLaunchType::Netplay)
                        .update_settings(PartialSyncedDolphinSettings { clip_hotkey: Some(clip_hotkey.into()), ..Default::default() })
                        .await?;
                    dolphin.send_clip_hotkey_to_game(clip_hotkey).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // Quick chat: a running game re-reads the file within a second.
    {
        let dolphin = dolphin_manager.clone();
        subscribe(
            "quickChat",
            Box::new(move |_| {
                let dolphin = dolphin.clone();
                async move { Ok(dolphin.write_quick_chat().await?) }.boxed()
            }),
        );
    }

    // Disable Chat: a running game takes it within a second (spectator chat: ppo-spectate's setup).
    {
        let dolphin = dolphin_manager.clone();
        subscribe(
            "disableChat",
            Box::new(move |disable_chat| {
                let dolphin = dolphin.clone();
                async move {
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    installation
                        .update_settings(PartialSyncedDolphinSettings { disable_chat: flag_option(&disable_chat), ..Default::default() })
                        .await?;
                    dolphin.send_chat_settings_to_game(truthy(&disable_chat)).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // Show Ranking: the Ranked CSS's rating too; a running game takes it within a second.
    {
        let dolphin = dolphin_manager.clone();
        subscribe(
            "enableRankDisplay",
            Box::new(move |show_rank| {
                let dolphin = dolphin.clone();
                async move {
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    installation.update_settings(PartialSyncedDolphinSettings { show_rank: flag_option(&show_rank), ..Default::default() }).await?;
                    dolphin.send_rank_display_to_game(truthy(&show_rank)).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    // Ranked Opponent: the next Ranked match's (a running game takes it within a second).
    {
        let dolphin = dolphin_manager.clone();
        subscribe(
            "waitingRoom",
            Box::new(move |room| {
                let dolphin = dolphin.clone();
                async move {
                    let room = ppo_common::waiting_room::normalize_waiting_room(&room);
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    installation.update_settings(PartialSyncedDolphinSettings { waiting_room: Some(room), ..Default::default() }).await?;
                    dolphin.send_waiting_room_to_game(room).await?;
                    Ok(())
                }
                .boxed()
            }),
        );

        let dolphin = dolphin_manager.clone();
        subscribe(
            "rankedOpponent",
            Box::new(move |view| {
                let dolphin = dolphin.clone();
                async move {
                    let view = view.as_str().unwrap_or("full").to_string();
                    let installation = dolphin.get_installation(DolphinLaunchType::Netplay);
                    installation.update_settings(PartialSyncedDolphinSettings { ranked_opponent: Some(view.clone()), ..Default::default() }).await?;
                    dolphin.send_ranked_opponent_to_game(&view).await?;
                    Ok(())
                }
                .boxed()
            }),
        );
    }

    netplay_option("enableStreamGames", |enable_stream_games| PartialSyncedDolphinSettings {
        enable_stream_games: flag_option(enable_stream_games),
        ..Default::default()
    });

    netplay_option("netplayNetwork", |netplay_network| PartialSyncedDolphinSettings {
        // (`setOnlineSettings` tells a network from Automatic by its truthiness.)
        netplay_network: text_option(netplay_network).map(|network| if truthy(netplay_network) { network } else { String::new() }),
        ..Default::default()
    });

    // Manual Port Forward: from the next game opened.
    netplay_option("manualPortForward", |port| PartialSyncedDolphinSettings {
        manual_port_forward: Some(ppo_common::manual_port::normalize_manual_port(port)),
        ..Default::default()
    });

    // A different Dolphin build: re-check it like Slippi re-checks after an install
    for (key, dolphin_type) in [("netplayDolphinPath", DolphinLaunchType::Netplay), ("playbackDolphinPath", DolphinLaunchType::Playback)] {
        let dolphin = dolphin_manager.clone();
        subscribe(
            key,
            Box::new(move |_| {
                let dolphin = dolphin.clone();
                async move { Ok(dolphin.install_dolphin(dolphin_type).await?) }.boxed()
            }),
        );
    }

    let _ = settings_manager.on_setting_change("autoUpdateLauncher", move |auto_update_launcher, _| {
        // Nothing is downloaded in "download" mode (macOS: the player installs the download), so nothing to install on quit.
        set_auto_install_on_app_quit(
            truthy(auto_update_launcher) && get_launcher_update_mode(platform.node_name()) == LauncherUpdateMode::Install,
        );
    });
}

// Games Dolphin saved in its own folder because the replay folder refused them are listed with the
// rest: checked at start and whenever the netplay Dolphin closes.
fn list_own_replay_folder(
    settings_manager: &SettingsManager,
    dolphin_manager: &Arc<dyn DolphinManagerForSettings>,
    tasks: &Tasks,
    with_own_replay_folder: WithOwnReplayFolder,
) {
    let check = {
        let (settings, dolphin, tasks) = (settings_manager.clone(), dolphin_manager.clone(), tasks.clone());
        move || {
            let (settings, dolphin, with_own_replay_folder) = (settings.clone(), dolphin.clone(), with_own_replay_folder.clone());
            tasks.start(
                async move {
                    let now = settings.get().settings;
                    let (root_slp_path, extra_slp_paths) = (now.root_slp_path, now.extra_slp_paths);
                    let user_folder = dolphin.get_installation(DolphinLaunchType::Netplay).user_folder();
                    let extra = tokio::task::spawn_blocking(move || with_own_replay_folder(&user_folder, &root_slp_path, &extra_slp_paths))
                        .await
                        .map_err(|err| Rejection(format!("Error: {err}")))?;
                    if let Some(extra) = extra {
                        LOG.warn(format!(
                            "Replays were saved in Dolphin's own folder (the replay folder refused them): listing {}",
                            extra.last().map_or("undefined", String::as_str)
                        ));
                        settings.update_setting("extraSlpPaths", extra).await?;
                    }
                    Ok(())
                },
                log_error,
            );
        }
    };
    check();
    dolphin_manager.subscribe_events(Box::new(move |event| {
        if matches!(event, DolphinEvent::Closed(DolphinClosedEvent::Netplay(_))) {
            check();
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_file::SettingsStore;
    use crate::settings_manager::tests::defaults;
    use crate::test_support::log_lock;
    use crate::SettingUpdate;
    use ppo_core::log::Level;
    use ppo_dolphin_base::types::{DolphinNetplayClosedEvent, DolphinPlaybackClosedEvent};
    use ppo_ipc::{Events, RecordedEvents};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;

    /// A Settings file that takes every save at once, or refuses them all (`refuse`).
    struct Memory {
        stored: Value,
        refuse: AtomicBool,
    }

    impl SettingsStore for Memory {
        fn get_sync(&self) -> Result<JsValue, SettingsError> {
            Ok(JsValue::from_wire(&self.stored))
        }

        fn set_sync(&self, _: &str, _: &JsValue) -> Result<(), SettingsError> {
            Ok(())
        }

        fn set(&self, _: String, _: JsValue) -> BoxFuture<'static, Result<(), SettingsError>> {
            let result = if self.refuse.load(Ordering::SeqCst) { Err(SettingsError::new("EPERM: operation not permitted, open 'Settings'")) } else { Ok(()) };
            futures::future::ready(result).boxed()
        }
    }

    type EventListener = Box<dyn Fn(&DolphinEvent) + Send + Sync>;

    /// What the stand-in Dolphin manager was asked, in order.
    #[derive(Default)]
    struct Asked {
        calls: Mutex<Vec<String>>,
        /// The calls that fail (by their text).
        failing: Mutex<Vec<String>>,
        /// The `name` of the error class they fail with (`None`: a plain `Error`).
        failing_name: Mutex<Option<&'static str>>,
        listeners: Mutex<Vec<EventListener>>,
    }

    impl Asked {
        /// A call of the Dolphin manager: noted when it is made, answered a turn later (it reads or writes a file).
        fn call(&self, call: String) -> BoxFuture<'_, DolphinResult<()>> {
            async move {
                self.calls.lock().unwrap().push(call.clone());
                NextTurn(false).await;
                if self.failing.lock().unwrap().contains(&call) {
                    let message = format!("{call} failed");
                    Err(match *self.failing_name.lock().unwrap() {
                        Some(name) => DolphinError::named(name, message),
                        None => DolphinError::new(message),
                    })
                } else {
                    Ok(())
                }
            }
            .boxed()
        }

        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.calls.lock().unwrap())
        }

        fn emit(&self, event: DolphinEvent) {
            for listener in self.listeners.lock().unwrap().iter() {
                listener(&event);
            }
        }
    }

    struct Installation {
        name: &'static str,
        asked: Arc<Asked>,
    }

    impl DolphinInstallationForSettings for Installation {
        fn user_folder(&self) -> String {
            format!("/{}/User", self.name)
        }

        fn add_game_path<'a>(&'a self, game_dir: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
            self.asked.call(format!("{}.addGamePath({game_dir})", self.name))
        }

        fn set_default_iso<'a>(&'a self, iso_path: &'a str) -> BoxFuture<'a, DolphinResult<()>> {
            self.asked.call(format!("{}.setDefaultIso({iso_path})", self.name))
        }

        fn update_settings(&self, options: PartialSyncedDolphinSettings) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("{}.updateSettings({})", self.name, serde_json::to_string(&options).unwrap()))
        }
    }

    struct Manager {
        asked: Arc<Asked>,
        settings: SettingsManager,
    }

    impl DolphinManagerForSettings for Manager {
        fn get_installation(&self, launch_type: DolphinLaunchType) -> Arc<dyn DolphinInstallationForSettings> {
            let name = match launch_type {
                DolphinLaunchType::Netplay => "netplay",
                DolphinLaunchType::Playback => "playback",
            };
            Arc::new(Installation { name, asked: self.asked.clone() })
        }

        fn input_delay_for_running_game(&self) -> BoxFuture<'_, DolphinResult<InputDelayForGame>> {
            async move {
                self.asked.call("inputDelayForRunningGame()".into()).await?;
                Ok(InputDelayForGame {
                    input_delay: self.settings.get_game_input_delay(false),
                    offline_input_delay: self.settings.get_offline_delay_frames(false),
                })
            }
            .boxed()
        }

        fn send_input_delay_to_game(&self, change: InputDelayChange) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendInputDelayToGame({:?}, {:?})", change.input_delay, change.offline_delay))
        }

        fn send_input_display_to_game(&self, input_display: InputDisplaySettings) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendInputDisplayToGame({})", serde_json::to_string(&input_display).unwrap()))
        }

        fn send_clip_hotkey_to_game(&self, buttons: u32) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendClipHotkeyToGame({buttons})"))
        }

        fn write_quick_chat(&self) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call("writeQuickChat()".into())
        }

        fn send_chat_settings_to_game(&self, disable_chat: bool) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendChatSettingsToGame({disable_chat})"))
        }

        fn send_rank_display_to_game(&self, shown: bool) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendRankDisplayToGame({shown})"))
        }

        fn send_ranked_opponent_to_game(&self, view: &str) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendRankedOpponentToGame({view:?})"))
        }

        fn send_waiting_room_to_game(&self, room: WaitingRoomSettings) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("sendWaitingRoomToGame({})", serde_json::to_string(&room).unwrap()))
        }

        fn install_dolphin(&self, dolphin_type: DolphinLaunchType) -> BoxFuture<'_, DolphinResult<()>> {
            self.asked.call(format!("installDolphin({})", serde_json::to_string(&dolphin_type).unwrap()))
        }

        fn subscribe_events(&self, listener: Box<dyn Fn(&DolphinEvent) + Send + Sync>) {
            self.asked.listeners.lock().unwrap().push(listener);
        }

        fn is_netplay_running(&self) -> bool {
            false
        }

        fn is_emissary_running(&self) -> bool {
            false
        }

        fn netplay_online_dir(&self) -> String {
            "/netplay/User/Online".into()
        }
    }

    struct Launcher {
        settings: SettingsManager,
        store: Arc<Memory>,
        asked: Arc<Asked>,
        told: Arc<RecordedEvents>,
        registry: Registry,
        /// What `withOwnReplayFolder` was called with, and what it answers.
        own_folder_calls: Arc<Mutex<Vec<Value>>>,
        own_folder: Arc<Mutex<Option<Vec<String>>>>,
        auto_install: Arc<Mutex<Vec<bool>>>,
    }

    /// The launcher started on a Settings file holding `stored`, on `platform`.
    fn launcher_on(stored: Value, platform: Platform, own_folder: Option<Vec<String>>) -> Launcher {
        let store = Arc::new(Memory { stored, refuse: AtomicBool::new(false) });
        let told = RecordedEvents::new();
        let settings = SettingsManager::with_store(store.clone(), defaults(), Events::new(told.clone())).unwrap();
        let asked = Arc::new(Asked::default());
        let own_folder_calls = Arc::new(Mutex::new(Vec::new()));
        let own_folder = Arc::new(Mutex::new(own_folder));
        let auto_install = Arc::new(Mutex::new(Vec::new()));
        let mut registry = Registry::new();
        setup(
            &mut registry,
            SettingsSetup {
                settings_manager: settings.clone(),
                dolphin_manager: Arc::new(Manager { asked: asked.clone(), settings: settings.clone() }),
                with_own_replay_folder: {
                    let (calls, answer) = (own_folder_calls.clone(), own_folder.clone());
                    Arc::new(move |user_folder, root_slp_path, extra_slp_paths| {
                        calls.lock().unwrap().push(json!([user_folder, root_slp_path, extra_slp_paths]));
                        answer.lock().unwrap().clone()
                    })
                },
                set_auto_install_on_app_quit: {
                    let auto_install = auto_install.clone();
                    Arc::new(move |value| auto_install.lock().unwrap().push(value))
                },
                platform,
            },
        );
        Launcher { settings, store, asked, told, registry, own_folder_calls, own_folder, auto_install }
    }

    /// The launcher of a player who has played before: nothing to fix at start.
    fn launcher() -> Launcher {
        launcher_on(json!({ "settings": { "matchOfflineSplit": true, "launchGameOnPlay": true } }), Platform::Windows, None)
    }

    /// Lets what was started go on until nothing more happens.
    async fn settle(launcher: &Launcher) {
        let mut quiet = 0;
        let mut seen = usize::MAX;
        for _ in 0..2000 {
            launcher.settings.when_saved().await;
            tokio::time::sleep(Duration::from_millis(2)).await;
            let now = launcher.asked.calls.lock().unwrap().len() + launcher.own_folder_calls.lock().unwrap().len();
            quiet = if now == seen && !launcher.settings.is_saving() { quiet + 1 } else { 0 };
            seen = now;
            if quiet >= 10 {
                return;
            }
        }
        panic!("the launcher did not come to rest");
    }

    /// The updates of each message to the windows.
    fn updates_told(told: &RecordedEvents) -> Vec<Value> {
        told.take().into_iter().map(|(_, payload)| payload["updates"].clone()).collect()
    }

    fn logged(captured: &ppo_core::log::Captured, level: Level) -> Vec<String> {
        captured.take().into_iter().filter(|line| line.level == level && line.scope.is_empty()).map(|line| line.text).collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn tells_the_dolphins_each_changed_setting() {
        let launcher = launcher();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), Vec::<String>::new());

        let cases: Vec<(&str, Value, Vec<&str>)> = vec![
            ("rootSlpPath", json!("D:\\Replays"), vec![r#"netplay.updateSettings({"replayPath":"D:\\Replays"})"#]),
            ("enableNetplayReplays", json!(false), vec![r#"netplay.updateSettings({"enableNetplayReplays":false})"#]),
            ("useMonthlySubfolders", json!(false), vec![r#"netplay.updateSettings({"enableMonthlySubfolders":false})"#]),
            (
                "enableMusic",
                json!(false),
                vec![r#"netplay.updateSettings({"enableMusic":false})"#, r#"playback.updateSettings({"enableMusic":false})"#],
            ),
            (
                "potatoMode",
                json!(true),
                vec![r#"netplay.updateSettings({"potatoMode":true})"#, r#"playback.updateSettings({"potatoMode":true})"#],
            ),
            (
                "disableScreenShake",
                json!(true),
                vec![r#"netplay.updateSettings({"disableScreenShake":true})"#, r#"playback.updateSettings({"disableScreenShake":true})"#],
            ),
            ("redFlashLCancel", json!(true), vec![r#"netplay.updateSettings({"redFlashLCancel":true})"#]),
            ("holdToPause", json!(true), vec![r#"netplay.updateSettings({"holdToPause":true})"#]),
            ("resultsScreen", json!(true), vec![r#"netplay.updateSettings({"resultsScreen":true})"#]),
            (
                "inputDisplay",
                json!({ "enabled": true, "x": 30, "y": 40, "width": 200 }),
                vec![
                    r#"netplay.updateSettings({"inputDisplay":{"enabled":true,"x":30,"y":40,"width":200}})"#,
                    r#"playback.updateSettings({"inputDisplay":{"enabled":true,"x":30,"y":40,"width":200}})"#,
                    r#"sendInputDisplayToGame({"enabled":true,"x":30,"y":40,"width":200})"#,
                ],
            ),
            ("quickChat", json!(["a", "b", "c", "d"]), vec!["writeQuickChat()"]),
            ("disableChat", json!(true), vec![r#"netplay.updateSettings({"disableChat":true})"#, "sendChatSettingsToGame(true)"]),
            ("enableRankDisplay", json!(false), vec![r#"netplay.updateSettings({"showRank":false})"#, "sendRankDisplayToGame(false)"]),
            ("rankedOpponent", json!("blind"), vec![r#"netplay.updateSettings({"rankedOpponent":"blind"})"#, r#"sendRankedOpponentToGame("blind")"#]),
            (
                "waitingRoom",
                json!({ "cpu": true, "level": 9, "character": 7 }),
                vec![
                    r#"netplay.updateSettings({"waitingRoom":{"cpu":true,"level":9,"character":7}})"#,
                    r#"sendWaitingRoomToGame({"cpu":true,"level":9,"character":7})"#,
                ],
            ),
            ("enableStreamGames", json!(false), vec![r#"netplay.updateSettings({"enableStreamGames":false})"#]),
            ("netplayNetwork", json!("10.0.0.0/8"), vec![r#"netplay.updateSettings({"netplayNetwork":"10.0.0.0/8"})"#]),
            ("netplayNetwork", json!(""), vec![r#"netplay.updateSettings({"netplayNetwork":""})"#]),
            (
                "manualPortForward",
                json!({ "enabled": true, "port": 2626 }),
                vec![r#"netplay.updateSettings({"manualPortForward":{"enabled":true,"port":2626}})"#],
            ),
            ("netplayDolphinPath", json!("D:\\Dolphin\\Dolphin.exe"), vec![r#"installDolphin("netplay")"#]),
            ("playbackDolphinPath", json!("D:\\Dolphin\\Dolphin.exe"), vec![r#"installDolphin("playback")"#]),
            // No subscriber.
            ("extraSlpPaths", json!(["D:\\More"]), vec![]),
            ("launchGameOnPlay", json!(false), vec![]),
        ];
        for (key, value, expected) in cases {
            let saved = launcher.settings.update_setting(key, value.clone());
            // What a subscriber does first is done inside the change.
            let at_once = launcher.asked.calls.lock().unwrap().first().cloned();
            assert_eq!(at_once.as_deref(), expected.first().copied(), "{key}");
            saved.await.unwrap();
            settle(&launcher).await;
            assert_eq!(launcher.asked.take(), expected, "{key}: {value}");
        }

        // The input delay, as the Dolphin manager says the game takes it (here: the settings' own frames).
        // The offline delay's two settings change the offline frames only.
        for (key, value) in [("inputDelay", json!(4)), ("offlineInputDelay", json!(false)), ("lastOnlineInputDelay", json!(3)), ("inputDelay", json!(6))] {
            let saved = launcher.settings.update_setting(key, value.clone());
            assert_eq!(launcher.asked.calls.lock().unwrap().first().map(String::as_str), Some("inputDelayForRunningGame()"), "{key}");
            saved.await.unwrap();
            settle(&launcher).await;
            let (online, offline) = (launcher.settings.get_game_input_delay(false), launcher.settings.get_offline_delay_frames(false));
            let expected = if key == "inputDelay" {
                vec![
                    "inputDelayForRunningGame()".to_owned(),
                    format!(r#"netplay.updateSettings({{"inputDelay":{online},"offlineInputDelay":{offline}}})"#),
                    format!("sendInputDelayToGame(Some({online}.0), Some({offline}.0))"),
                ]
            } else {
                vec![
                    "inputDelayForRunningGame()".to_owned(),
                    format!(r#"netplay.updateSettings({{"offlineInputDelay":{offline}}})"#),
                    format!("sendInputDelayToGame(None, Some({offline}.0))"),
                ]
            };
            assert_eq!(launcher.asked.take(), expected, "{key}: {value}");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn sends_the_clip_hotkey_buttons_when_the_switch_or_the_hotkey_changes() {
        let launcher = launcher();
        settle(&launcher).await;

        // The switch is on, with the default buttons.
        let buttons = launcher.settings.get_clip_hotkey_buttons();
        assert_ne!(buttons, 0);

        launcher.settings.update_setting("clipOnLrz", false).await.unwrap();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), vec![r#"netplay.updateSettings({"clipHotkey":0})"#, "sendClipHotkeyToGame(0)"]);

        // Other buttons while it is off: still none.
        let other = json!([{ "buttons": 0x0010, "since": 0 }]);
        launcher.settings.update_setting("clipHotkeys", other).await.unwrap();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), vec![r#"netplay.updateSettings({"clipHotkey":0})"#, "sendClipHotkeyToGame(0)"]);

        launcher.settings.update_setting("clipOnLrz", true).await.unwrap();
        settle(&launcher).await;
        let now = launcher.settings.get_clip_hotkey_buttons();
        assert!(now != 0 && now != buttons);
        assert_eq!(launcher.asked.take(), vec![format!(r#"netplay.updateSettings({{"clipHotkey":{now}}})"#), format!("sendClipHotkeyToGame({now})")]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_disc_makes_play_launch_the_game_and_both_dolphins_list_its_folder() {
        let launcher = launcher();
        settle(&launcher).await;
        launcher.settings.update_setting("launchGameOnPlay", false).await.unwrap();
        launcher.told.take();

        let iso = if cfg!(windows) { "D:\\Games\\Brawl\\brawl.iso" } else { "/games/brawl/brawl.iso" };
        let dir = if cfg!(windows) { "D:\\Games\\Brawl" } else { "/games/brawl" };
        let saved = launcher.settings.update_settings(vec![SettingUpdate::new("isoPath", iso)]);
        // Inside the change: Play launches the game again, and the windows know.
        assert!(launcher.settings.get().settings.launch_game_on_play);
        ppo_common::assert_json_eq!(
            updates_told(&launcher.told),
            vec![json!([{ "key": "isoPath", "value": iso }]), json!([{ "key": "launchGameOnPlay", "value": true }])]
        );
        saved.await.unwrap();
        settle(&launcher).await;
        // The netplay Dolphin's two writes one after the other, the playback Dolphin's beside them.
        assert_eq!(
            launcher.asked.take(),
            vec![format!("netplay.addGamePath({dir})"), format!("playback.addGamePath({dir})"), format!("netplay.setDefaultIso({iso})")]
        );

        // No disc: nothing to tell.
        launcher.settings.update_setting("launchGameOnPlay", false).await.unwrap();
        launcher.settings.update_setting("isoPath", Value::Null).await.unwrap();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), Vec::<String>::new());
        assert!(!launcher.settings.get().settings.launch_game_on_play);
    }

    // (The log is this test's for as long as it runs.)
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_subscriber_that_fails_is_an_unhandled_rejection_in_the_log() {
        let _log = log_lock();
        let launcher = launcher();
        settle(&launcher).await;
        let captured = ppo_core::log::capture();

        // The netplay Dolphin's write fails: the playback Dolphin's still runs, the game is not told.
        let failing = r#"netplay.updateSettings({"inputDisplay":{"enabled":true,"x":30,"y":40,"width":200}})"#;
        launcher.asked.failing.lock().unwrap().push(failing.into());
        launcher.settings.update_setting("inputDisplay", json!({ "enabled": true, "x": 30, "y": 40, "width": 200 })).await.unwrap();
        settle(&launcher).await;
        assert_eq!(
            launcher.asked.take(),
            vec![failing, r#"playback.updateSettings({"inputDisplay":{"enabled":true,"x":30,"y":40,"width":200}})"#]
        );
        assert_eq!(logged(&captured, Level::Error), vec![format!("Unhandled rejection Error: {failing} failed")]);

        // An error class with a name (DiskSpaceError): `${err}` names it.
        let failing = r#"netplay.updateSettings({"inputDisplay":{"enabled":false,"x":1,"y":2,"width":60}})"#;
        launcher.asked.failing.lock().unwrap().push(failing.into());
        *launcher.asked.failing_name.lock().unwrap() = Some("DiskSpaceError");
        launcher.settings.update_setting("inputDisplay", json!({ "enabled": false, "x": 1, "y": 2, "width": 60 })).await.unwrap();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take()[0], failing);
        assert_eq!(logged(&captured, Level::Error), vec![format!("Unhandled rejection DiskSpaceError: {failing} failed")]);
        *launcher.asked.failing_name.lock().unwrap() = None;

        // The disc's folder is not added when "launchGameOnPlay" could not be saved.
        launcher.settings.update_setting("launchGameOnPlay", false).await.unwrap();
        launcher.store.refuse.store(true, Ordering::SeqCst);
        let saved = launcher.settings.update_setting("isoPath", "/games/brawl.iso").await;
        assert_eq!(saved.unwrap_err().to_string(), "Error: EPERM: operation not permitted, open 'Settings'");
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), Vec::<String>::new());
        assert_eq!(logged(&captured, Level::Error), vec!["Unhandled rejection Error: EPERM: operation not permitted, open 'Settings'"]);
        launcher.store.refuse.store(false, Ordering::SeqCst);

        // A disc that is no text: Node's path.dirname refuses it.
        launcher.settings.update_setting("isoPath", 5).await.unwrap();
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), Vec::<String>::new());
        assert_eq!(
            logged(&captured, Level::Error),
            vec![r#"Unhandled rejection TypeError [ERR_INVALID_ARG_TYPE]: The "path" argument must be of type string. Received type number (5)"#]
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn play_launches_the_game_again_for_whoever_had_launch_dolphin() {
        let launcher = launcher_on(json!({ "settings": { "matchOfflineSplit": true, "launchGameOnPlay": false } }), Platform::Windows, None);
        // Before `setup` returned.
        assert!(launcher.settings.get().settings.launch_game_on_play);
        ppo_common::assert_json_eq!(updates_told(&launcher.told), vec![json!([{ "key": "launchGameOnPlay", "value": true }])]);
        settle(&launcher).await;
        assert_eq!(launcher.asked.take(), Vec::<String>::new());

        let launcher = launcher_on(json!({ "settings": { "matchOfflineSplit": true, "launchGameOnPlay": true } }), Platform::Windows, None);
        settle(&launcher).await;
        ppo_common::assert_json_eq!(updates_told(&launcher.told), Vec::<Value>::new());
        // (The default.)
        let launcher = launcher_on(json!({ "settings": { "matchOfflineSplit": true } }), Platform::Windows, None);
        settle(&launcher).await;
        ppo_common::assert_json_eq!(updates_told(&launcher.told), Vec::<Value>::new());
    }

    // (The log is this test's for as long as it runs.)
    #[allow(clippy::await_holding_lock)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn lists_dolphins_own_replay_folder_at_start_and_when_the_netplay_dolphin_closes() {
        let _log = log_lock();
        let captured = ppo_core::log::capture();
        let stored = json!({ "settings": { "matchOfflineSplit": true, "launchGameOnPlay": true, "rootSlpPath": "D:\\Replays", "extraSlpPaths": ["D:\\More"] } });
        let own = vec!["D:\\More".to_owned(), "/netplay/User/Replays".to_owned()];
        let launcher = launcher_on(stored, Platform::Windows, Some(own.clone()));
        settle(&launcher).await;

        // At start.
        ppo_common::assert_json_eq!(*launcher.own_folder_calls.lock().unwrap(), vec![json!(["/netplay/User", "D:\\Replays", ["D:\\More"]])]);
        assert_eq!(launcher.settings.get().settings.extra_slp_paths, own);
        ppo_common::assert_json_eq!(updates_told(&launcher.told), vec![json!([{ "key": "extraSlpPaths", "value": own }])]);
        assert_eq!(
            logged(&captured, Level::Warn),
            vec!["Replays were saved in Dolphin's own folder (the replay folder refused them): listing /netplay/User/Replays"]
        );

        // The playback Dolphin closes: not checked. Another event of the netplay Dolphin: neither.
        *launcher.own_folder.lock().unwrap() = None;
        launcher.asked.emit(DolphinEvent::Closed(DolphinClosedEvent::Playback(DolphinPlaybackClosedEvent {
            instance_id: "a".into(),
            exit_code: Some(0),
            replaced: None,
            dolphin_type_first: false,
        })));
        settle(&launcher).await;
        assert_eq!(launcher.own_folder_calls.lock().unwrap().len(), 1);

        // The netplay Dolphin closes: checked with the folders listed now; nothing to add.
        launcher.asked.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent { exit_code: Some(0), slow_disc: false })));
        settle(&launcher).await;
        ppo_common::assert_json_eq!(launcher.own_folder_calls.lock().unwrap()[1], json!(["/netplay/User", "D:\\Replays", own]));
        ppo_common::assert_json_eq!(updates_told(&launcher.told), Vec::<Value>::new());
        assert_eq!(logged(&captured, Level::Warn), Vec::<String>::new());

        // The list could not be saved: an error in the log, not an unhandled rejection.
        *launcher.own_folder.lock().unwrap() = Some(vec!["/netplay/User/Replays".into()]);
        launcher.store.refuse.store(true, Ordering::SeqCst);
        launcher.asked.emit(DolphinEvent::Closed(DolphinClosedEvent::Netplay(DolphinNetplayClosedEvent { exit_code: None, slow_disc: false })));
        settle(&launcher).await;
        assert_eq!(logged(&captured, Level::Error), vec!["Error: EPERM: operation not permitted, open 'Settings'"]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn installs_an_update_on_quit_only_where_updates_are_installed() {
        for platform in [Platform::Windows, Platform::Linux, Platform::Mac] {
            let installs = get_launcher_update_mode(platform.node_name()) == LauncherUpdateMode::Install;
            let launcher = launcher_on(json!({ "settings": { "matchOfflineSplit": true, "launchGameOnPlay": true } }), platform, None);
            // Nothing is set until the setting changes.
            assert_eq!(*launcher.auto_install.lock().unwrap(), Vec::<bool>::new());
            launcher.settings.update_setting("autoUpdateLauncher", false).await.unwrap();
            launcher.settings.update_setting("autoUpdateLauncher", true).await.unwrap();
            assert_eq!(*launcher.auto_install.lock().unwrap(), vec![false, installs], "{platform:?}");
        }
        assert_eq!(get_launcher_update_mode("win32"), LauncherUpdateMode::Install);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_page_reads_every_setting_and_changes_them_in_batches() {
        let launcher = launcher();
        settle(&launcher).await;

        // getAppSettingsSync: the whole object, as `get()` is.
        let all = launcher.registry.invoke_sync(GET_APP_SETTINGS_SYNC).unwrap().unwrap();
        ppo_common::assert_json_eq!(all, launcher.settings.get_value());
        ppo_common::assert_json_eq!(all["settings"]["potatoMode"], json!(false));
        assert_eq!(all.as_object().unwrap().keys().take(2).collect::<Vec<_>>(), vec!["accounts", "settings"]);

        // updateSettings: one message to the windows for the batch, `{ success: true }` once it is saved.
        launcher.told.take();
        let payload = json!({ "updates": [{ "key": "potatoMode", "value": true }, { "key": "theme", "value": "dark" }, { "key": "clipsFolder" }] });
        let answer = launcher.registry.invoke(UPDATE_SETTINGS, payload).unwrap().await.unwrap();
        assert_eq!(serde_json::to_string(&answer).unwrap(), r#"{"success":true}"#);
        assert!(launcher.settings.get_potato_mode());
        ppo_common::assert_json_eq!(
            updates_told(&launcher.told),
            vec![json!([
                { "key": "potatoMode", "value": true },
                { "key": "theme", "value": "dark" },
                // (The page's update as it sent it: no `value`.)
                { "key": "clipsFolder" }
            ])]
        );
        let all = launcher.registry.invoke_sync(GET_APP_SETTINGS_SYNC).unwrap().unwrap();
        ppo_common::assert_json_eq!(all["settings"]["potatoMode"], json!(true));
        ppo_common::assert_json_eq!(all["theme"], json!("dark"));

        // A save that fails is the endpoint's error; the change stays made.
        launcher.store.refuse.store(true, Ordering::SeqCst);
        let payload = json!({ "updates": [{ "key": "potatoMode", "value": false }] });
        let err = launcher.registry.invoke(UPDATE_SETTINGS, payload).unwrap().await.unwrap_err();
        assert_eq!((err.name.as_str(), err.message.as_str()), ("Error", "EPERM: operation not permitted, open 'Settings'"));
        assert!(!launcher.settings.get_potato_mode());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_last_online_games_delay_is_kept_as_a_setting() {
        let launcher = launcher();
        settle(&launcher).await;
        let host = LastOnlineDelay {
            dolphin_manager: Arc::new(Manager { asked: launcher.asked.clone(), settings: launcher.settings.clone() }),
            settings_manager: launcher.settings.clone(),
        };
        assert_eq!(host.last_online_input_delay(), None);
        assert_eq!(host.netplay_online_dir(), "/netplay/User/Online");
        assert!(!host.is_netplay_running() && !host.is_emissary_running());

        host.update_last_online_input_delay(3).await.unwrap();
        assert_eq!(host.last_online_input_delay(), Some(3.0));
        ppo_common::assert_json_eq!(launcher.settings.get_value()["settings"]["lastOnlineInputDelay"], json!(3));

        launcher.store.refuse.store(true, Ordering::SeqCst);
        let err = host.update_last_online_input_delay(5).await.unwrap_err();
        assert_eq!(err.to_string(), "EPERM: operation not permitted, open 'Settings'");
    }

    #[test]
    fn a_setting_of_another_type_reaches_dolphin_as_javascript_would_write_it() {
        assert_eq!(text_option(&json!("D:\\Replays")), Some("D:\\Replays".into()));
        assert_eq!(text_option(&ppo_ipc::js::undefined()), None);
        assert_eq!(text_option(&Value::Null), Some("null".into()));
        assert_eq!(text_option(&json!(1.5)), Some("1.5".into()));
        assert_eq!(text_option(&json!([1, null, "a"])), Some("1,,a".into()));
        assert_eq!(text_option(&json!({})), Some("[object Object]".into()));
        assert_eq!(flag_option(&ppo_ipc::js::undefined()), None);
        assert_eq!(flag_option(&Value::Null), Some(false));
        assert_eq!(flag_option(&json!("yes")), Some(true));
        assert_eq!(flag_option(&json!(0)), Some(false));
    }
}
