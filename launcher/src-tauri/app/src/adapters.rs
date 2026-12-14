//! The managers as the other crates take them (work package 22b): main/install_modules.ts hands
//! the TypeScript objects themselves to each module's setup, and each crate asks for the calls it
//! makes as a trait of its own. Each newtype here does what the original's call does; the
//! TypeScript line each method stands for is written above it. (They belong in the crates that
//! define the traits, as ppo-brawlback's `BrawlbackSettings` for `SettingsManager` is: PORT_NOTES.md
//! "Needs from others".)

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_accounts::accounts_manager::AccountsManager;
use ppo_accounts::types::{AccountsErrorBody, AccountsResult, Js};
use ppo_dolphin_mods::setup::{AccountsFailure, ModsAccounts};
use ppo_ipc::IpcError;
use ppo_main::app_updater::UpdaterSettings;
use ppo_main::error::{MainError, MainResult};
use ppo_main::setup::{AccountsForMain, BugReportRequest, LogsZip, SettingsForMain};
use ppo_settings::{SettingsError, SettingsManager};
use ppo_spectate::setup::SpectateSettings;
use serde_json::Value;

/// A failed settings save as the error the original's `await settingsManager.updateSetting(...)`
/// rejects with.
fn main_error(err: SettingsError) -> MainError {
    MainError { message: err.message.clone(), code: (!err.code.is_empty()).then(|| err.code.clone()) }
}

/// The settings manager as main/app_updater.ts uses it.
pub struct UpdaterSettingsOf(pub SettingsManager);

impl UpdaterSettings for UpdaterSettingsOf {
    /// `settingsManager.get().settings.autoUpdateLauncher`
    fn auto_update_launcher(&self) -> bool {
        self.0.get().settings.auto_update_launcher
    }

    /// `settingsManager.get().pendingUpdateVersion`
    fn pending_update_version(&self) -> Option<String> {
        self.0.get().pending_update_version
    }

    /// `await settingsManager.updateSetting("pendingUpdateVersion", undefined)`
    fn clear_pending_update_version(&self) -> BoxFuture<'static, MainResult<()>> {
        let saved = self.0.update_setting("pendingUpdateVersion", ppo_ipc::js::undefined());
        async move { saved.await.map_err(main_error) }.boxed()
    }
}

/// The settings as main/setup.ts reads them for system.txt, and the update's version it keeps.
pub struct SettingsForMainOf(pub SettingsManager);

impl SettingsForMainOf {
    /// `settingsManager.get().settings[key]` as stored (`get_value()` keeps what the typed read
    /// would turn into a default).
    fn stored(&self, key: &str) -> Value {
        self.0.get_value()["settings"].get(key).cloned().unwrap_or(Value::Null)
    }
}

impl SettingsForMain for SettingsForMainOf {
    /// `settings.hardwareAcceleration ? "on" : ...`
    fn hardware_acceleration(&self) -> bool {
        truthy(&self.stored("hardwareAcceleration"))
    }

    /// `settings.interfaceZoom ?? 100`: `None` when it is null or not there.
    fn interface_zoom(&self) -> Option<f64> {
        match self.stored("interfaceZoom") {
            Value::Null => None,
            Value::Number(n) => n.as_f64(),
            // (Not a number: the typed read's value; the original would write the text as it is.)
            _ => Some(self.0.get().settings.interface_zoom),
        }
    }

    /// `settings.isoPath ? "yes" : "no"`
    fn iso_path_set(&self) -> bool {
        truthy(&self.stored("isoPath"))
    }

    /// `${settings.launchGameOnPlay}` in the line's text.
    fn launch_game_on_play(&self) -> String {
        js_string(&self.stored("launchGameOnPlay"))
    }

    /// `await settingsManager.updateSetting("pendingUpdateVersion", version)`
    fn set_pending_update_version(&self, version: String) -> BoxFuture<'static, MainResult<()>> {
        let saved = self.0.update_setting("pendingUpdateVersion", version);
        async move { saved.await.map_err(main_error) }.boxed()
    }
}

/// The settings manager as spectate/setup.ts uses it.
pub struct SpectateSettingsOf(pub SettingsManager);

impl SpectateSettings for SpectateSettingsOf {
    /// `settingsManager.getDisableChat()`
    fn get_disable_chat(&self) -> bool {
        self.0.get_disable_chat()
    }

    /// `settingsManager.getCloseDolphinAfterSpectating()`
    fn get_close_dolphin_after_spectating(&self) -> bool {
        self.0.get_close_dolphin_after_spectating()
    }

    /// `settingsManager.onSettingChange("disableChat", () => chat.refresh())`
    fn on_disable_chat_change(&self, listener: Box<dyn Fn() + Send + Sync>) {
        // (Nothing takes it off: the subscription is dropped, which leaves the listener on.)
        let _ = self.0.on_setting_change("disableChat", move |_, _| listener());
    }
}

/// `result.error` of the accounts manager as dolphin/mods/setup.ts reads it: `code`, `status`
/// (`=== 404`; 0 stands for none) and `message`.
fn failure(error: AccountsErrorBody) -> AccountsFailure {
    AccountsFailure { code: error.code, status: error.status.flatten().map_or(0.0, f64::from), message: error.message }
}

/// `result.value` of a call that answers a value.
fn value_of(result: AccountsResult<Js>) -> Result<Value, AccountsFailure> {
    result.map(|value| value.0.unwrap_or(Value::Null)).map_err(failure)
}

/// The accounts manager as dolphin/mods/setup.ts uses it.
pub struct ModsAccountsOf(pub AccountsManager);

impl ModsAccounts for ModsAccountsOf {
    /// `accountsManager.modRoom(uid, code)`
    fn mod_room(&self, uid: &str, code: &str) -> BoxFuture<'static, AccountsResult2<Value>> {
        let (m, uid, code) = (self.0.clone(), uid.to_owned(), code.to_owned());
        async move { value_of(m.mod_room(&uid, &code).await) }.boxed()
    }

    /// `accountsManager.uploadSdListing(uid, root, listing)`
    fn upload_sd_listing(&self, uid: &str, root: &str, listing: Vec<u8>) -> BoxFuture<'static, AccountsResult2<()>> {
        let (m, uid, root) = (self.0.clone(), uid.to_owned(), root.to_owned());
        async move { m.upload_sd_listing(&uid, &root, listing).await.map(|_| ()).map_err(failure) }.boxed()
    }

    /// `accountsManager.sdListing(uid, root)`
    fn sd_listing(&self, uid: &str, root: &str) -> BoxFuture<'static, AccountsResult2<Vec<u8>>> {
        let (m, uid, root) = (self.0.clone(), uid.to_owned(), root.to_owned());
        async move { m.sd_listing(&uid, &root).await.map_err(failure) }.boxed()
    }

    /// `accountsManager.uploadRoomSave(uid, key, pack)`
    fn upload_room_save(&self, uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, AccountsResult2<()>> {
        let (m, uid, key) = (self.0.clone(), uid.to_owned(), key.to_owned());
        async move { m.upload_room_save(&uid, &key, pack).await.map(|_| ()).map_err(failure) }.boxed()
    }

    /// `accountsManager.roomSave(uid, key)`
    fn room_save(&self, uid: &str, key: &str) -> BoxFuture<'static, AccountsResult2<Vec<u8>>> {
        let (m, uid, key) = (self.0.clone(), uid.to_owned(), key.to_owned());
        async move { m.room_save(&uid, &key).await.map_err(failure) }.boxed()
    }

    /// `accountsManager.rooms(uid)`
    fn rooms(&self, uid: &str) -> BoxFuture<'static, AccountsResult2<Value>> {
        let (m, uid) = (self.0.clone(), uid.to_owned());
        async move { value_of(m.rooms(&uid).await) }.boxed()
    }
}

/// ppo-dolphin-mods' result type (its `AccountsResult`).
type AccountsResult2<T> = ppo_dolphin_mods::setup::AccountsResult<T>;

/// The accounts manager as main/setup.ts uses it.
pub struct AccountsForMainOf(pub AccountsManager);

impl AccountsForMain for AccountsForMainOf {
    /// `await accountsManager.sendBugReport(uid, { description, launcherVersion, platform }, logs)`,
    /// answered to the page as it is. `uid` absent: the page sent none (`undefined`).
    fn send_bug_report(&self, uid: Option<String>, req: BugReportRequest, logs: LogsZip) -> BoxFuture<'static, Value> {
        let m = self.0.clone();
        async move {
            let uid = uid.map_or(Js::UNDEFINED, Js::of);
            let req = Js::of(serde_json::to_value(&req).expect("a bug report request is JSON"));
            // The zip's failure is the thrown error's message.
            let logs = move || async move { logs().await.map_err(|err| err.message) };
            ppo_accounts::types::result_value(&m.send_bug_report(&uid, &req, logs).await)
        }
        .boxed()
    }
}

/// JavaScript's truth of a stored value.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `String(value)` of a stored value (a boolean, a number, a text).
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => ppo_common::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(|v| if v.is_null() { String::new() } else { js_string(v) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// A rejection of another crate's call as the Dolphin manager's error. (The manager's error has no
/// free name: a name other than "Error" is lost; PORT_NOTES.md, "Found at the switch-over".)
pub fn install_error(err: IpcError) -> ppo_dolphin_install::error::InstallError {
    ppo_dolphin_install::error::InstallError::new(err.message)
}

/// The replay module's saved clip from the Dolphin manager's PLAYBACK_STATUS event.
pub fn saved_clips(clips: &[ppo_dolphin_base::types::SavedClip]) -> Vec<ppo_replays::highlights::manual_clips::SavedClip> {
    clips
        .iter()
        .map(|clip| ppo_replays::highlights::manual_clips::SavedClip {
            path: clip.path.clone(),
            start_frame: clip.start_frame.0,
            end_frame: clip.end_frame.0,
        })
        .collect()
}

/// A replay's marks as the replays module makes them, in the Dolphin manager's type (through
/// their JSON: the fields are the same).
pub fn playback_marks(marks: Vec<ppo_replays::highlights::replay_marks::PlaybackMark>) -> Vec<ppo_dolphin_base::types::PlaybackMark> {
    marks
        .into_iter()
        .filter_map(|mark| serde_json::to_value(&mark).ok().and_then(|value| serde_json::from_value(value).ok()))
        .collect()
}

/// `settingsManager.get().settings.manualClips`, each entry as the replays module reads a clip.
pub fn manual_clips(settings: &SettingsManager) -> Vec<ppo_replays::highlights::types::ManualClip> {
    settings.get().settings.manual_clips.into_iter().filter_map(|clip| serde_json::from_value(clip).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_ipc::{Events, RecordedEvents};
    use std::path::PathBuf;

    /// A settings manager on a scratch profile (removed when dropped).
    struct Scratch(PathBuf, SettingsManager);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ppo-switch22b-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let info = ppo_core::AppInfo::for_tests(dir.clone());
        std::fs::create_dir_all(&info.paths.user_data).unwrap();
        let settings = SettingsManager::new(&info, Events::new(RecordedEvents::new())).unwrap();
        Scratch(dir, settings)
    }

    #[tokio::test]
    async fn the_main_settings_read_what_is_stored() {
        let s = scratch("main");
        let main = SettingsForMainOf(s.1.clone());
        // The defaults: interfaceZoom is a number of the defaults, isoPath null.
        assert!(main.hardware_acceleration());
        assert!(!main.iso_path_set());
        assert_eq!(main.launch_game_on_play(), "true");
        s.1.update_setting("isoPath", "C:\\Brawl.iso").await.unwrap();
        s.1.update_setting("hardwareAcceleration", false).await.unwrap();
        s.1.update_setting("interfaceZoom", 110).await.unwrap();
        assert!(main.iso_path_set());
        assert!(!main.hardware_acceleration());
        assert_eq!(main.interface_zoom(), Some(110.0));
        s.1.update_setting("isoPath", "").await.unwrap();
        assert!(!main.iso_path_set());
        main.set_pending_update_version("1.2.3".into()).await.unwrap();
        let updater = UpdaterSettingsOf(s.1.clone());
        assert_eq!(updater.pending_update_version().as_deref(), Some("1.2.3"));
        updater.clear_pending_update_version().await.unwrap();
        assert_eq!(updater.pending_update_version(), None);
        assert!(s.1.get_value().get("pendingUpdateVersion").is_none_or(|v| v.is_null() || v.get("$ppo").is_some()));
    }

    #[tokio::test]
    async fn spectate_hears_of_disable_chat_only() {
        let s = scratch("spectate");
        let heard = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = heard.clone();
        SpectateSettingsOf(s.1.clone()).on_disable_chat_change(Box::new(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        s.1.update_setting("potatoMode", true).await.unwrap();
        assert_eq!(heard.load(std::sync::atomic::Ordering::SeqCst), 0);
        s.1.update_setting("disableChat", true).await.unwrap();
        assert_eq!(heard.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(SpectateSettingsOf(s.1.clone()).get_disable_chat());
    }

    #[test]
    fn an_accounts_error_keeps_its_code_status_and_message() {
        let error = |status| AccountsErrorBody { code: "unknown_room".into(), message: "No room".into(), status, retry_after: None };
        assert_eq!(failure(error(Some(Some(404)))), AccountsFailure { code: "unknown_room".into(), status: 404.0, message: "No room".into() });
        assert_eq!(failure(error(Some(None))).status, 0.0);
        assert_eq!(failure(error(None)).status, 0.0);
        assert_eq!(value_of(Ok(Js::UNDEFINED)), Ok(Value::Null));
        assert_eq!(value_of(Ok(Js::of(serde_json::json!({ "modRooms": [] })))), Ok(serde_json::json!({ "modRooms": [] })));
    }

    #[test]
    fn stored_values_are_read_as_javascript_reads_them() {
        assert!(!truthy(&Value::Null));
        assert!(!truthy(&serde_json::json!(0)));
        assert!(!truthy(&serde_json::json!("")));
        assert!(truthy(&serde_json::json!("x")));
        assert!(truthy(&serde_json::json!([])));
        assert_eq!(js_string(&serde_json::json!(false)), "false");
        assert_eq!(js_string(&serde_json::json!(1.5)), "1.5");
        assert_eq!(js_string(&serde_json::json!(2)), "2");
    }

    #[test]
    fn clips_and_marks_cross_between_the_two_modules() {
        let clip = ppo_dolphin_base::types::SavedClip {
            path: "a.brawlrep".into(),
            start_frame: ppo_common::js_number::JsNumber(10.0),
            end_frame: ppo_common::js_number::JsNumber(20.5),
        };
        let clips = saved_clips(&[clip]);
        assert_eq!((clips[0].path.as_str(), clips[0].start_frame, clips[0].end_frame), ("a.brawlrep", 10.0, 20.5));
        let mark = ppo_replays::highlights::replay_marks::PlaybackMark { path: "a.brawlrep".into(), start_frame: 10.0, end_frame: 20.0, position: 1 };
        let marks = playback_marks(vec![mark]);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].path.as_deref(), Some("a.brawlrep"));
        let json = serde_json::to_value(&marks[0]).unwrap();
        assert_eq!(json["startFrame"], serde_json::json!(10));
        assert_eq!(json["position"], serde_json::json!(1));
    }
}
