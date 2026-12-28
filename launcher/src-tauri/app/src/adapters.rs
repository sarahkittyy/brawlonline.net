//! The managers as the other crates take them: each crate asks for the calls it makes on the
//! settings or accounts manager as a trait of its own, and each newtype here answers that trait
//! from the manager. Each method's doc names the setting or the manager call it reads, in the
//! page's names. (They could live in the crates that define the traits, as ppo-brawlback's
//! `BrawlbackSettings` for `SettingsManager` does.)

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

/// A failed settings save as the error the caller is given.
fn main_error(err: SettingsError) -> MainError {
    MainError { message: err.message.clone(), code: (!err.code.is_empty()).then(|| err.code.clone()) }
}

/// The settings manager as ppo-main's app updater uses it.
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

/// The settings as ppo-main's setup reads them for system.txt, and the update's version it keeps.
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
            // (Not a number: the typed read's value.)
            _ => Some(self.0.get().settings.interface_zoom),
        }
    }

    fn netplay_network(&self) -> String {
        self.0.get_netplay_network()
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

/// The settings manager as ppo-spectate's setup uses it.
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

/// The accounts manager's error as ppo-dolphin-mods' setup reads it: `code`, `status` (it looks for
/// 404; 0 stands for none) and `message`.
fn failure(error: AccountsErrorBody) -> AccountsFailure {
    AccountsFailure { code: error.code, status: error.status.flatten().map_or(0.0, f64::from), message: error.message }
}

/// `result.value` of a call that answers a value.
fn value_of(result: AccountsResult<Js>) -> Result<Value, AccountsFailure> {
    result.map(|value| value.0.unwrap_or(Value::Null)).map_err(failure)
}

/// The accounts manager as ppo-dolphin-mods' setup uses it.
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

/// The accounts manager as ppo-main's setup uses it.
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
/// free name: a name other than "Error" is lost.)
pub fn install_error(err: IpcError) -> ppo_dolphin_install::error::InstallError {
    ppo_dolphin_install::error::InstallError::new(err.message)
}

/// The launch gate's rejection (the app updater's up-to-date check fails with a
/// `LauncherUpdateRequiredError`) as the Dolphin manager's error, keeping the error's name: the
/// page's rejection reads `LauncherUpdateRequiredError: Version ... of the launcher is out. ...`.
pub fn launch_gate_error(err: ppo_main::app_updater::LauncherUpdateRequiredError) -> ppo_dolphin_install::error::InstallError {
    ppo_dolphin_install::error::InstallError::named(ppo_main::app_updater::LauncherUpdateRequiredError::NAME, err.message())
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

/// The spectated game a PLAYBACK_STATUS event is of (`None`: a replay's, or one that says no game).
pub fn watching(instance: &str, status: &ppo_dolphin_base::types::ReplayPlaybackStatus) -> Option<ppo_replays::highlights::manual_clips::Watching> {
    let is = |key: &str| status.raw_field(key) == Some(Value::Bool(true));
    if !is("mirror") {
        return None;
    }
    // (`at_end` alone may still be the game's before it while the next one loads.)
    let held = matches!(status.raw_field("state")?.as_str()?, "ended" | "between" | "next" | "close");
    Some(ppo_replays::highlights::manual_clips::Watching {
        instance: instance.to_owned(),
        command_id: status.command_id.clone()?,
        index: status.raw_field("index")?.as_f64()?,
        path: status.replay.clone().filter(|path| !path.is_empty())?,
        at_end: held && is("at_end"),
    })
}

/// A replay's marks as the replays module makes them, in the Dolphin manager's type (through
/// their JSON: the fields are the same).
pub fn playback_marks(marks: Vec<ppo_replays::highlights::replay_marks::PlaybackMark>) -> Vec<ppo_dolphin_base::types::PlaybackMark> {
    marks
        .into_iter()
        .filter_map(|mark| serde_json::to_value(&mark).ok().and_then(|value| serde_json::from_value(value).ok()))
        .collect()
}

type ManualClip = ppo_replays::highlights::types::ManualClip;

/// The stored `manualClips` as they are in the Settings file (any JSON).
fn stored_manual_clips(settings: &SettingsManager) -> Vec<Value> {
    match settings.get_value()["settings"].get("manualClips") {
        Some(Value::Array(clips)) => clips.clone(),
        _ => Vec::new(),
    }
}

/// One stored clip as the replays module's type. A clip that lacks a field (one saved by an older
/// launcher, or edited by hand) is still a clip: its `path`, `startFrame` and `endFrame` still mark
/// the seek bar and count as "already saved", and a missing field gets the value that compares as
/// an absent one (a NaN frame, an empty text, no players). An entry that is no object (null, a
/// text) has no `path` to read: it is left out of the list read (and kept in the file, see
/// `manual_clips_to_save`).
fn lenient_manual_clip(value: &Value) -> Option<ManualClip> {
    let object = value.as_object()?;
    if let Ok(clip) = serde_json::from_value::<ManualClip>(value.clone()) {
        return Some(clip);
    }
    let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    let number = |key: &str| object.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN);
    let players = match object.get("players") {
        Some(Value::Array(players)) => players.iter().filter_map(|p| serde_json::from_value(p.clone()).ok()).collect(),
        _ => Vec::new(),
    };
    Some(ManualClip {
        path: text("path"),
        start_frame: number("startFrame"),
        end_frame: number("endFrame"),
        saved_at: text("savedAt"),
        date: text("date"),
        players,
        is_teams: object.get("isTeams").is_some_and(truthy),
        recorder_port: object.get("recorderPort").and_then(Value::as_i64),
        stage_id: object.get("stageId").map(Value::as_i64),
        game_build: object.get("gameBuild").map(|v| v.as_str().map(str::to_owned)),
        spectated: object.get("spectated").and_then(Value::as_bool),
        source: object.get("source").and_then(Value::as_str).map(str::to_owned),
    })
}

/// `settingsManager.get().settings.manualClips`, each entry as the replays module reads a clip.
pub fn manual_clips(settings: &SettingsManager) -> Vec<ManualClip> {
    stored_manual_clips(settings).iter().filter_map(lenient_manual_clip).collect()
}

/// The `manualClips` list to save for the replays module's `clips`: every stored entry stays as it
/// was (also one read leniently or not at all, above), in its place, and the module's new clips
/// follow.
pub fn manual_clips_to_save(settings: &SettingsManager, clips: Vec<ManualClip>) -> Value {
    let stored = stored_manual_clips(settings);
    let mut clips = clips.into_iter();
    let mut out = Vec::with_capacity(stored.len() + 1);
    for entry in stored {
        match lenient_manual_clip(&entry) {
            // Not read as a clip: the module never saw it.
            None => out.push(entry),
            Some(read) => match clips.next() {
                Some(clip) if serde_json::to_value(&clip).ok() == serde_json::to_value(&read).ok() => out.push(entry),
                Some(clip) => out.push(serde_json::to_value(&clip).unwrap_or(Value::Null)),
                // (The module removed it: it never does.)
                None => {}
            },
        }
    }
    out.extend(clips.map(|clip| serde_json::to_value(&clip).unwrap_or(Value::Null)));
    Value::Array(out)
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
        let dir = std::env::temp_dir().join(format!("ppo-adapters-{name}-{}", std::process::id()));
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
    fn the_launch_gate_rejects_with_the_update_required_error_by_name() {
        let err = launch_gate_error(ppo_main::app_updater::LauncherUpdateRequiredError { version: "0.9.1".into() });
        assert_eq!(err.name(), "LauncherUpdateRequiredError");
        assert_eq!(err.message, "Version 0.9.1 of the launcher is out. Update before starting Dolphin.");
        let ipc: IpcError = err.into();
        assert_eq!(ipc.name, "LauncherUpdateRequiredError");
        assert_eq!(ipc.message, "Version 0.9.1 of the launcher is out. Update before starting Dolphin.");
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

    #[tokio::test]
    async fn manual_clips_that_are_not_whole_are_handed_on_and_kept() {
        let s = scratch("clips");
        let whole = serde_json::json!({
            "path": "C:\\r\\a.brawlrep", "startFrame": 10, "endFrame": 20, "savedAt": "2026-12-01T00:00:00.000Z",
            "date": "2026-11-30T00:00:00.000Z", "players": [], "isTeams": false, "recorderPort": 1, "stageId": 3
        });
        // An older or hand-edited clip: no players, date or savedAt, an extra field.
        let partial = serde_json::json!({ "path": "C:\\r\\b.brawlrep", "startFrame": 5, "endFrame": 9, "note": "kept" });
        s.1.update_setting("manualClips", serde_json::json!([whole, null, partial, "text"])).await.unwrap();
        let read = manual_clips(&s.1);
        assert_eq!(read.len(), 2);
        assert_eq!((read[1].path.as_str(), read[1].start_frame, read[1].end_frame), ("C:\\r\\b.brawlrep", 5.0, 9.0));
        assert!(read[1].players.is_empty());
        // The replays module pushes a new clip onto what it read and saves: every stored entry stays
        // as it was, in its place, the new one after them.
        let mut clips = read.clone();
        let mut new = read[0].clone();
        new.path = "C:\\r\\c.brawlrep".into();
        clips.push(new.clone());
        let saved = manual_clips_to_save(&s.1, clips);
        ppo_common::assert_json_eq!(saved, serde_json::json!([whole, null, partial, "text", serde_json::to_value(&new).unwrap()]));
        // Nothing stored: the new clips alone.
        s.1.update_setting("manualClips", serde_json::json!([])).await.unwrap();
        ppo_common::assert_json_eq!(manual_clips_to_save(&s.1, vec![new.clone()]), serde_json::json!([serde_json::to_value(&new).unwrap()]));
    }

    #[test]
    fn a_spectated_game_s_status_says_when_it_is_held_at_its_end() {
        let status = |state: &str, at_end: bool, mirror: bool| {
            ppo_dolphin_base::types::ReplayPlaybackStatus::from_raw(serde_json::json!({
                "commandId": "spectate-1", "state": state, "index": 1, "count": 2, "replay": "s\\2.brep", "mirror": mirror, "at_end": at_end
            }))
        };
        let at_end = |state: &str| watching("multiview-2", &status(state, true, true)).unwrap().at_end;
        assert!(["ended", "between", "next", "close"].into_iter().all(at_end));
        // (The game before it was held at its end: this one is loading, or plays.)
        assert!(!["loading", "waiting", "playing"].into_iter().any(at_end));
        let playing = watching("multiview-2", &status("playing", false, true)).unwrap();
        assert_eq!((playing.instance.as_str(), playing.command_id.as_str(), playing.index, playing.path.as_str()), ("multiview-2", "spectate-1", 1.0, "s\\2.brep"));
        // A replay's.
        assert_eq!(watching("playback", &status("ended", true, false)), None);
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
        ppo_common::assert_json_eq!(json["startFrame"], serde_json::json!(10));
        ppo_common::assert_json_eq!(json["position"], serde_json::json!(1));
    }
}
