//! setup.ts: the Dolphin module's endpoints (`setupDolphinIpc`), each a call of the Dolphin manager, and its events
//! sent to the page.
//!
//! What setup.ts took from Electron besides the manager is [`DolphinIpcHost`]: `shell.openPath`, and
//! `installRosettaElevated` (dolphin_base's by default).

use crate::ipc::*;
use crate::manager::{DolphinManager, PrepareProgressFn};
use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::chat_key::{chat_key_expression, ChatKeyPress};
use ppo_common::node_path;
use ppo_common::product::DOLPHIN_ONLINE_DIR;
use ppo_core::{Platform, Scope};
use ppo_dolphin_base::from_others::HighlightPlayItem;
use ppo_dolphin_base::render_queue::{RenderJob, RenderJobPiece};
use ppo_dolphin_base::room_handoff::{clear_room_request, hand_off_room, is_hand_off_code, write_room_request, HandOffOptions, RoomHandOffResult};
use ppo_dolphin_base::types::{
    DolphinLaunchType, PlaybackOverlayFile, RenderRequest, RenderResult, ReplayPlayChoice, ReplayPlayResult, SearchGameLook,
};
use ppo_dolphin_install::pplus_versions::KeptReason;
use ppo_dolphin_install::InstallError;
use ppo_ipc::{Events, IpcError, IpcResult, Registry};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// `import log from "electron-log"`: the unscoped log.
const LOG: Scope = Scope::new("");

/// What setup.ts took from Electron and the rest of the main process.
pub trait DolphinIpcHost: Send + Sync {
    /// `shell.openPath(path)`: "" when it opened, else the error text (setup.ts does not read it).
    fn open_path(&self, path: String) -> BoxFuture<'static, String>;

    /// `installRosettaElevated()`: the installer's exit code.
    fn install_rosetta(&self) -> BoxFuture<'static, i32> {
        ppo_dolphin_base::rosetta::install_rosetta::install_rosetta_elevated().boxed()
    }
}

/// A rejection as the page reads it (`Error: <message>`, or the class's name).
pub(crate) fn ipc_error(err: InstallError) -> IpcError {
    match err.name() {
        "Error" => IpcError::new(err.message),
        name => IpcError::named(name, err.message),
    }
}

fn dolphin_error(err: ppo_dolphin_base::error::DolphinError) -> IpcError {
    IpcError::new(err.message)
}

fn success() -> Value {
    json!({ "success": true })
}

/// `{ dolphinType }`, taken as setup.ts takes it: any value. "netplay" and "playback" are the two
/// Dolphins; the manager takes anything else as neither (`getInstallation`'s other branch).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TypePayload {
    #[serde(default, deserialize_with = "present")]
    dolphin_type: Option<Value>,
}

/// A field that is there, `null` included (absent: `None`, JavaScript's `undefined`).
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

impl TypePayload {
    /// The Dolphin it names, or `None` for a value that is neither.
    fn known(&self) -> Option<DolphinLaunchType> {
        match self.dolphin_type.as_ref().and_then(Value::as_str) {
            Some("netplay") => Some(DolphinLaunchType::Netplay),
            Some("playback") => Some(DolphinLaunchType::Playback),
            _ => None,
        }
    }

    /// `String(dolphinType)` (the configure log line's text).
    fn name(&self) -> String {
        match &self.dolphin_type {
            None => "undefined".to_owned(),
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => ppo_common::js::number_to_string(n.as_f64().unwrap_or(f64::NAN)),
            Some(Value::Array(_)) => "[array]".to_owned(),
            Some(Value::Object(_)) => "[object Object]".to_owned(),
            Some(other) => other.to_string(),
        }
    }

    /// The type the install and reset channels take; a value that is neither is refused (PORT_NOTES, Deviations).
    fn required(&self, channel: &str) -> IpcResult<DolphinLaunchType> {
        self.known().ok_or_else(|| {
            IpcError::new(format!("{channel}: the payload is not what the endpoint takes: dolphinType {} is neither netplay nor playback", self.name()))
        })
    }
}

#[derive(Deserialize)]
struct FolderPayload {
    folder: String,
}

#[derive(Deserialize)]
struct KeyPayload {
    key: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewPayload {
    files: Vec<Value>,
    #[serde(default)]
    choice: Option<ReplayPlayChoice>,
    #[serde(default)]
    command_id: Option<String>,
    #[serde(default)]
    nav: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HighlightsPayload {
    items: Vec<Value>,
    #[serde(default)]
    command_id: Value,
    #[serde(default)]
    choice: Option<ReplayPlayChoice>,
    #[serde(default)]
    list: Option<Map<String, Value>>,
    #[serde(default)]
    update_only: Option<bool>,
}

#[derive(Deserialize)]
struct RenderPayload {
    request: RenderRequest,
    #[serde(default)]
    choice: Option<ReplayPlayChoice>,
}

/// `{ overlay }`: any value, passed on as setup.ts does (`null` or missing: none).
#[derive(Deserialize)]
struct OverlayPayload {
    #[serde(default)]
    overlay: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JobPayload {
    job_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreparePayload {
    release: String,
    #[serde(default)]
    import_from: Option<String>,
    #[serde(default)]
    reason: Option<Value>,
}

#[derive(Deserialize)]
struct ReleasePayload {
    release: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BootPayload {
    #[serde(default)]
    boot_game: Option<bool>,
}

#[derive(Deserialize)]
struct SearchPayload {
    ids: Vec<String>,
    #[serde(default)]
    looks: Option<HashMap<String, SearchGameLook>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoomPayload {
    code: String,
    #[serde(default)]
    ruleset: Option<String>,
    #[serde(default)]
    is_private: Option<bool>,
}

#[derive(Deserialize)]
struct IdPayload {
    id: Value,
}

#[derive(Deserialize)]
struct PressPayload {
    press: ChatKeyPress,
}

#[derive(Deserialize)]
struct Empty {}

/// A create request's extras for the log: " (ruleset BCDFGH, private)".
fn room_details(ruleset: Option<&str>, is_private: Option<bool>) -> String {
    let parts: Vec<String> = [
        ruleset.filter(|r| !r.is_empty()).map(|r| format!("ruleset {r}")).unwrap_or_default(),
        if is_private == Some(true) { "private".to_owned() } else { String::new() },
    ]
    .into_iter()
    .filter(|p| !p.is_empty())
    .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    }
}

/// The paths of a request's items (`files.map((f) => f.path)`).
fn paths_of(items: &[Value]) -> Vec<String> {
    items.iter().map(|i| i.get("path").and_then(Value::as_str).unwrap_or_default().to_owned()).collect()
}

/// `d.playAnyway || undefined`: the key left out when false (its value would be `undefined`).
fn put_true(comm: &mut Map<String, Value>, key: &str, value: bool) {
    if value {
        comm.insert(key.to_owned(), Value::Bool(true));
    }
}

/// A value the page sent as `undefined` (absent) is left out; `commandId` keeps its place as `undefined`, which the
/// manager fills in (`Value::Null` stands for it there, as instance.rs's `play` reads it).
fn put_value(comm: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    if let Some(value) = value {
        comm.insert(key.to_owned(), value);
    }
}

/// The original's `{ pplusRelease: d.release }` start of the playback Dolphin.
async fn play(manager: &DolphinManager, comm: Map<String, Value>, release: Option<String>) -> IpcResult<()> {
    manager.launch_playback_dolphin("playback", comm, release, None).await.map_err(ipc_error)
}

/// `KeptReason` of the page's `reason` ("replay" or "download"); another value is none.
fn kept_reason(reason: Option<&Value>) -> Option<KeptReason> {
    match reason.and_then(Value::as_str) {
        Some("replay") => Some(KeptReason::Replay),
        Some("download") => Some(KeptReason::Download),
        _ => None,
    }
}

/// `pplusVersionStates()`, run on a blocking thread of the runtime: dolphin_install's `PPlusVersions::states` holds an
/// iterator of closures across a wait, so its future cannot be proved Send (PORT_NOTES.md, "Needs from others").
fn version_states(m: DolphinManager) -> BoxFuture<'static, IpcResult<crate::manager::PPlusVersionStates>> {
    async move {
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || runtime.block_on(m.pplus_version_states()))
            .await
            .map_err(|e| IpcError::new(e.to_string()))?
            .map_err(ipc_error)
    }
    .boxed()
}

/// `setupDolphinIpc({ dolphinManager })`: registers the module's channels and sends the manager's events to the page.
/// Returns the manager (`{ dolphinManager }`).
pub fn setup(registry: &mut Registry, events: Events, dolphin_manager: DolphinManager, host: Arc<dyn DolphinIpcHost>) -> DolphinManager {
    let sent = events.clone();
    std::mem::forget(dolphin_manager.subscribe(move |event| sent.emit(DOLPHIN_EVENT, event)));

    let m = dolphin_manager.clone();
    registry.handle(DOWNLOAD_DOLPHIN, move |p: TypePayload| {
        let m = m.clone();
        async move {
            m.install_dolphin(p.required(DOWNLOAD_DOLPHIN)?).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(CONFIGURE_DOLPHIN, move |p: TypePayload| {
        let m = m.clone();
        async move {
            println!("configuring dolphin...");
            match p.known() {
                Some(dolphin_type) => m.configure_dolphin(dolphin_type, Default::default()).await.map_err(ipc_error)?,
                None => m.configure_dolphin_of_other(&p.name()).await.map_err(ipc_error)?,
            }
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(SOFT_RESET_DOLPHIN, move |p: TypePayload| {
        let m = m.clone();
        async move {
            println!("soft resetting dolphin...");
            m.reinstall_dolphin(p.required(SOFT_RESET_DOLPHIN)?, false).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let (m, h) = (dolphin_manager.clone(), host.clone());
    registry.handle(OPEN_DOLPHIN_SETTINGS_FOLDER, move |p: TypePayload| {
        let (m, h) = (m.clone(), h.clone());
        async move {
            // Our Dolphin always runs with `-u <User folder>`, so that is where its settings are.
            let install = m.get_installation_of(p.known());
            install.ensure_user_folder(None).await.map_err(ipc_error)?;
            h.open_path(install.user_folder().to_owned()).await;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(HARD_RESET_DOLPHIN, move |p: TypePayload| {
        let m = m.clone();
        async move {
            println!("hard resetting dolphin...");
            m.reinstall_dolphin(p.required(HARD_RESET_DOLPHIN)?, true).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GET_DOLPHIN_PATHS, move |p: TypePayload| {
        let m = m.clone();
        async move {
            let installation = m.get_installation_of(p.known());
            let user_folder = installation.user_folder().to_owned();
            let play_key_file = node_path::join(&[&user_folder, DOLPHIN_ONLINE_DIR, "user.json"]);
            Ok(json!({
                "executable": m.get_dolphin_executable_path_of(p.known()),
                "userFolder": user_folder,
                "playKeyFile": play_key_file,
                "gameFilesFolder": m.netplay_folder(),
            }))
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(MOVE_MAIN_FOLDER, move |p: FolderPayload| {
        let m = m.clone();
        async move {
            match m.move_main_folder(&p.folder).await {
                Ok(None) => Ok(json!({ "action": "cancelled" })),
                Ok(Some(result)) => Ok(json!({
                    "action": "moved",
                    "folder": result.folder,
                    "replays": result.replays,
                    // (null when they moved: the manager's `replaysError: string | null`.)
                    "replaysError": result.replays_error,
                    "leftBehind": result.left_behind,
                })),
                Err(err) => {
                    LOG.error(format!("{}: {}", err.name(), err.message));
                    Ok(json!({ "action": "error", "message": err.message }))
                }
            }
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(STORE_PLAY_KEY_FILE, move |p: KeyPayload| {
        let m = m.clone();
        async move {
            let installation = m.get_installation(DolphinLaunchType::Netplay);
            ppo_dolphin_base::playkey::write_play_key_file(&installation, &p.key).await.map_err(dolphin_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(CHECK_PLAY_KEY_EXISTS, move |p: KeyPayload| {
        let m = m.clone();
        async move {
            let installation = m.get_installation(DolphinLaunchType::Netplay);
            let key_path = installation.find_play_key().await.map_err(ipc_error)?;
            if !ppo_common::file_exists::file_exists(&key_path).await {
                return Ok(json!({ "exists": false }));
            }
            let read = tokio::fs::read(&key_path).await;
            let stored = match read {
                Ok(bytes) => serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("SyntaxError: {e}")),
                Err(err) => Err(format!("Error: {}", ppo_common::node_error::NodeError::from_io_read_file(&err, &key_path).message)),
            };
            match stored {
                // (lodash's isEqual: objects whatever their keys' order.)
                Ok(stored) => Ok(json!({ "exists": stored == p.key })),
                Err(text) => {
                    LOG.warn(text);
                    Ok(json!({ "exists": false }))
                }
            }
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(REMOVE_PLAY_KEY_FILE, move |_: Empty| {
        let m = m.clone();
        async move {
            let installation = m.get_installation(DolphinLaunchType::Netplay);
            ppo_dolphin_base::playkey::delete_play_key_file(&installation).await.map_err(dolphin_error)?;
            Ok(success())
        }
    });

    // Replays play on the Project+ release they were recorded on (docs/design/pplus-versions.md):
    // when that release's files are not here yet, the renderer is told so (and asks) instead.
    let m = dolphin_manager.clone();
    registry.handle(VIEW_SLP_REPLAY, move |p: ViewPayload| {
        let m = m.clone();
        async move {
            let d = m.decide_replay_release(&paths_of(&p.files), p.choice.unwrap_or(ReplayPlayChoice::Auto)).await.map_err(ipc_error)?;
            if matches!(d.result, ReplayPlayResult::Playing { .. }) {
                let queue: Vec<Value> = p.files.iter().filter(|f| f.get("path").and_then(Value::as_str).is_some_and(|x| d.paths.iter().any(|p| p == x))).cloned().collect();
                let mut comm = Map::new();
                comm.insert("mode".into(), json!("queue"));
                comm.insert("queue".into(), Value::Array(queue));
                put_true(&mut comm, "playAnyway", d.play_anyway);
                comm.insert("commandId".into(), p.command_id.map(Value::String).unwrap_or(Value::Null));
                put_value(&mut comm, "nav", p.nav);
                play(&m, comm, d.release.clone()).await?;
            }
            Ok(d.result)
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(SET_PLAYBACK_OVERLAY, move |p: OverlayPayload| {
        let m = m.clone();
        async move {
            m.set_playback_overlay(p.overlay.map(PlaybackOverlayFile::from_raw)).await;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(PLAY_HIGHLIGHTS, move |p: HighlightsPayload| {
        let m = m.clone();
        async move {
            // (An update of the list's stars and count: only to a Dolphin playing it, on its release already.)
            if p.update_only == Some(true) && !m.is_playback_open("playback") {
                return Ok(ReplayPlayResult::Playing { release: None, skipped: 0.into(), skipped_release: None });
            }
            let d = m.decide_replay_release(&paths_of(&p.items), p.choice.unwrap_or(ReplayPlayChoice::Auto)).await.map_err(ipc_error)?;
            if matches!(d.result, ReplayPlayResult::Playing { .. }) {
                let queue: Vec<Value> = p.items.iter().filter(|f| f.get("path").and_then(Value::as_str).is_some_and(|x| d.paths.iter().any(|p| p == x))).cloned().collect();
                let mut comm = Map::new();
                comm.insert("mode".into(), json!("highlights"));
                comm.insert("queue".into(), Value::Array(queue));
                comm.insert("commandId".into(), if p.command_id.is_null() { Value::Null } else { p.command_id.clone() });
                put_true(&mut comm, "playAnyway", d.play_anyway);
                put_value(&mut comm, "marks", p.list.as_ref().and_then(|l| l.get("marks").cloned()));
                put_value(&mut comm, "nav", p.list.as_ref().and_then(|l| l.get("nav").cloned()));
                play(&m, comm, d.release.clone()).await?;
            }
            Ok(d.result)
        }
    });

    // Rendering (render_queue.ts): every replay on its own Project+ release, so a request whose
    // releases are not all here yet is answered as a play request is, and the renderer asks.
    let m = dolphin_manager.clone();
    registry.handle(RENDER_HIGHLIGHTS, move |p: RenderPayload| {
        let m = m.clone();
        async move {
            let RenderRequest { items, names, music, combo, whole_match } = p.request;
            // (A whole match: its frames from the file.)
            let items: Vec<HighlightPlayItem> = if whole_match == Some(true) {
                let paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
                let mut out = Vec::new();
                for path in paths {
                    let item = tokio::task::spawn_blocking(move || ppo_replays::highlights::match_frames::match_frames(&path))
                        .await
                        .map_err(|e| IpcError::new(e.to_string()))?
                        .map_err(IpcError::new)?;
                    let item = serde_json::to_value(item).and_then(serde_json::from_value).map_err(|e| IpcError::new(e.to_string()))?;
                    out.push(item);
                }
                out
            } else {
                items
            };
            if items.is_empty() {
                return Ok(RenderResult::Queued { jobs: Vec::new() });
            }
            let paths: Vec<String> = items.iter().map(|i| i.path.clone()).collect();
            let d = m.decide_render_releases(&paths, p.choice.unwrap_or(ReplayPlayChoice::Auto)).await.map_err(ipc_error)?;
            if let Some(result) = d.result {
                return Ok(match result {
                    ReplayPlayResult::NeedsFiles { release, current, download_bytes } => RenderResult::NeedsFiles { release, current, download_bytes },
                    ReplayPlayResult::Unplayable { release, current, is_mod, game } => RenderResult::Unplayable { release, current, is_mod, game },
                    // (decideRenderReleases answers no "playing")
                    ReplayPlayResult::Playing { .. } => RenderResult::Queued { jobs: Vec::new() },
                });
            }
            let resolution = m.clip_resolution();
            let job = |name: String, pieces: Vec<RenderJobPiece>| RenderJob { name, music, play_anyway: d.play_anyway, resolution, pieces, whole_match };
            let jobs: Vec<RenderJob> = if combo {
                // One movie, in the list's order: a run of clips recorded on another Project+ release than
                // the one before is another piece (a Dolphin plays one release's card), the pieces joined.
                let mut pieces: Vec<RenderJobPiece> = Vec::new();
                for (i, item) in items.into_iter().enumerate() {
                    let release = d.releases.get(i).cloned().flatten();
                    match pieces.last_mut() {
                        Some(last) if last.release == release => last.items.push(item),
                        _ => pieces.push(RenderJobPiece { release, items: vec![item] }),
                    }
                }
                vec![job(names.first().cloned().unwrap_or_default(), pieces)]
            } else {
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let name = names.get(i).or(names.first()).cloned().unwrap_or_default();
                        job(name, vec![RenderJobPiece { release: d.releases.get(i).cloned().flatten(), items: vec![item] }])
                    })
                    .collect()
            };
            Ok(RenderResult::Queued { jobs: m.renders().add(jobs) })
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(CANCEL_RENDER, move |p: JobPayload| {
        let m = m.clone();
        async move {
            m.renders().cancel(&p.job_id);
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GET_RENDER_JOBS, move |_: Empty| {
        let m = m.clone();
        async move { Ok(json!({ "jobs": m.renders().jobs() })) }
    });

    let m = dolphin_manager.clone();
    registry.handle(FIND_MISSING_DLLS, move |p: TypePayload| {
        let m = m.clone();
        async move {
            let exe = m.get_installation_of(p.known()).find_dolphin_executable().await.map_err(ipc_error)?;
            let dlls = ppo_dolphin_base::missing_dlls::find_missing_dlls(&exe, None, None).await.map_err(dolphin_error)?;
            let listed: Vec<String> = dlls
                .iter()
                .map(|d| {
                    let problem = serde_json::to_value(d.problem).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
                    format!("{} ({problem}, imported by {})", d.name, d.imported_by)
                })
                .collect();
            let text = if listed.is_empty() { "no missing DLL found".to_owned() } else { listed.join(", ") };
            LOG.warn(format!("Dolphin could not load: {text}"));
            Ok(json!({ "dlls": dlls }))
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GET_PPLUS_VERSIONS, move |_: Empty| {
        let m = m.clone();
        version_states(m)
    });

    let (m, e) = (dolphin_manager.clone(), events.clone());
    registry.handle(PREPARE_PPLUS_RELEASE, move |p: PreparePayload| {
        let (m, e) = (m.clone(), e.clone());
        async move {
            let release = p.release.clone();
            let on_progress: PrepareProgressFn = Arc::new(move |progress| {
                e.emit(
                    DOLPHIN_EVENT,
                    json!({
                        "type": "PPLUS_PREPARE_PROGRESS",
                        "release": release,
                        "phase": progress.phase,
                        "current": ppo_common::js_number::value(progress.current),
                        "total": ppo_common::js_number::value(progress.total),
                    }),
                );
            });
            match m.prepare_pplus_release(&p.release, p.import_from.as_deref(), Some(on_progress), kept_reason(p.reason.as_ref())).await {
                Ok(state) => Ok(json!({ "ok": true, "state": state })),
                Err(err) => {
                    LOG.error(format!("{}: {}", err.name(), err.message));
                    let code = err.pplus_version_code().map_or("error", |c| c.as_str());
                    Ok(json!({ "ok": false, "code": code, "message": err.message }))
                }
            }
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(REMOVE_PPLUS_RELEASE, move |p: ReleasePayload| {
        let m = m.clone();
        async move {
            let runtime = tokio::runtime::Handle::current();
            // (On a blocking thread, as `version_states`: its future reaches `PPlusVersions::states`.)
            tokio::task::spawn_blocking(move || runtime.block_on(m.remove_pplus_release(&p.release)))
                .await
                .map_err(|e| IpcError::new(e.to_string()))?
                .map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(REMOVE_PROJECT_PLUS, move |_: Empty| {
        let m = m.clone();
        async move {
            m.remove_project_plus().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GET_PROJECT_PLUS, move |_: Empty| {
        let m = m.clone();
        async move {
            m.get_project_plus().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(LAUNCH_NETPLAY_DOLPHIN, move |p: BootPayload| {
        let m = m.clone();
        async move { m.launch_netplay_dolphin(p.boot_game).await.map_err(ipc_error) }
    });

    let m = dolphin_manager.clone();
    registry.handle(REPLACE_PROJECT_PLUS_CARD, move |_: Empty| {
        let m = m.clone();
        async move {
            m.replace_project_plus_card().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(CLOSE_NETPLAY_IF_IDLE, move |_: Empty| {
        let m = m.clone();
        async move { Ok(json!({ "closed": m.close_netplay_if_idle().await.map_err(ipc_error)? })) }
    });

    let m = dolphin_manager.clone();
    registry.handle(PREPARE_SEARCH_GAMES, move |p: SearchPayload| {
        let m = m.clone();
        async move {
            let looks = p.looks.unwrap_or_default();
            Ok(json!({ "names": m.prepare_search_games(&p.ids, &looks).await.map_err(ipc_error)? }))
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GAME_SWITCH_REQUEST, move |_: Empty| {
        let m = m.clone();
        async move { Ok(json!({ "request": m.game_switch_request().await })) }
    });

    let m = dolphin_manager.clone();
    registry.handle(CLOSE_NETPLAY_FOR_SWITCH, move |_: Empty| {
        let m = m.clone();
        async move {
            m.close_netplay_for_switch().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(JOIN_ROOM_IN_GAME, move |p: RoomPayload| {
        let m = m.clone();
        async move {
            let RoomPayload { code, ruleset, is_private } = p;
            if !is_hand_off_code(&code) {
                return Err(IpcError::new(format!("Not a room or connect code: {code}")));
            }
            if !m.is_netplay_running() {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A newer EmissaryRecomp was downloaded while it ran: an idle one closes, and the click starts
            // the new version (closeEmissaryForUpdate). One in a match, a search or a set gets the click.
            if m.close_emissary_for_update().await.map_err(ipc_error)? {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A Dolphin open without a game (its game was stopped, or Configure's) closes, and the click
            // starts one. Dolphin itself says (quit_if_idle.ts): game-status.json stays fresh after a
            // stopped game, so a hand-off to it was "accepted" and never happened.
            if m.close_netplay_if_idle().await.map_err(ipc_error)? {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A Brawl Mods build or Project Punch has no P+ online plugin: its Dolphin would answer the
            // request "accepted" (held as for a game still booting, as it never reports P+'s menus) and
            // never go to the room (bug report #281, a Cobalt game in Training).
            let details = room_details(ruleset.as_deref(), is_private);
            if let Some(other_game) = m.hand_off_refused_by() {
                LOG.info(format!("Room {code}{details} not handed off: the open Dolphin plays {other_game}"));
                return Ok(RoomHandOffResult::OtherGame { game: other_game });
            }
            let online_dir = m.netplay_online_dir();
            let result = hand_off_room(&online_dir, &code, HandOffOptions { ruleset, is_private, ..Default::default() }).await.map_err(dolphin_error)?;
            let outcome = serde_json::to_value(&result).ok().and_then(|v| v.get("outcome").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
            LOG.info(format!("Room {code}{details} handed to the running game: {outcome}"));
            Ok(result)
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(PREPARE_ROOM_LAUNCH, move |p: RoomPayload| {
        let m = m.clone();
        async move {
            let online_dir = m.netplay_online_dir();
            tokio::fs::create_dir_all(&online_dir).await.map_err(|err| ipc_error(InstallError::io(&err, "mkdir", &online_dir)))?;
            let now = ppo_common::js::date_now() as i64;
            let req = write_room_request(&online_dir, &p.code, now, p.ruleset.as_deref(), p.is_private).await.map_err(dolphin_error)?;
            let details = room_details(p.ruleset.as_deref(), p.is_private);
            LOG.info(format!("Room {}{details} requested for the game about to start ({})", p.code, req.id));
            Ok(json!({ "id": req.id }))
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(CANCEL_ROOM_LAUNCH, move |p: IdPayload| {
        let m = m.clone();
        async move {
            let id = p.id.as_str().map(str::to_owned);
            clear_room_request(&m.netplay_online_dir(), id.as_deref()).await;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    registry.handle(GET_CHAT_KEY, move |_: Empty| {
        let m = m.clone();
        async move { Ok(json!({ "chatKey": m.get_installation(DolphinLaunchType::Netplay).get_chat_key().await })) }
    });

    let m = dolphin_manager.clone();
    registry.handle(SET_CHAT_KEY, move |p: PressPayload| {
        let m = m.clone();
        async move {
            let chat_key = chat_key_expression(&p.press, Platform::current().node_name());
            if let Some(chat_key) = &chat_key {
                m.get_installation(DolphinLaunchType::Netplay).set_chat_key(chat_key).await.map_err(ipc_error)?;
            }
            Ok(json!({ "chatKey": chat_key }))
        }
    });

    let h = host.clone();
    registry.handle(INSTALL_ROSETTA, move |_: Empty| {
        let h = h.clone();
        async move { Ok(json!({ "exitCode": h.install_rosetta().await })) }
    });

    dolphin_manager
}
