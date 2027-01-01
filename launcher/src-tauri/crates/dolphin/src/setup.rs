//! The Dolphin module's endpoints, each a call of the Dolphin manager, and its events
//! sent to the page.
//!
//! What the endpoints need of the app besides the manager is [`DolphinIpcHost`]: opening a folder,
//! and installing Rosetta (dolphin_base's by default).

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
use ppo_dolphin_base::room_handoff::{
    clear_room_request, hand_off_room, is_hand_off_code, is_room_code, is_ruleset_code, write_room_request, HandOffOptions, RoomHandOffResult, RoomVisibility, CREATE_ROOM,
};
use ppo_dolphin_base::types::{
    DolphinLaunchType, DolphinTypeValue, PlaybackOverlayFile, RenderRequest, RenderResult, ReplayPlayChoice, ReplayPlayResult, SearchGameLook,
};
use ppo_dolphin_install::pplus_versions::KeptReason;
use ppo_dolphin_install::InstallError;
use ppo_common::js_payload as jp;
use ppo_common::js_value::JsValue;
use ppo_ipc::{Events, IpcError, IpcResult, Registry};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

/// The unscoped log.
const LOG: Scope = Scope::new("");

/// What the endpoints need of the app.
pub trait DolphinIpcHost: Send + Sync {
    /// Opens `path` in the system's file manager: "" when it opened, else the error text (not read).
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

/// (Its class's `name` kept, as the rejection carries the thrown error.)
fn dolphin_error(err: ppo_dolphin_base::error::DolphinError) -> IpcError {
    err.into()
}

fn success() -> Value {
    json!({ "success": true })
}

/// The wrapper around a handler (ppo_common::js_payload): the payload as the page sent it (the bridge's value, any
/// value at all: `handle_wire`), and after the handler's answer the payload's hash, whose `JSON.stringify` rejects a
/// BigInt or an object that contains itself (ppo-common's `js_payload::hashed`).
fn handle<O, F, Fut>(registry: &mut Registry, channel: &str, handler: F)
where
    O: Serialize + Send + 'static,
    F: Fn(JsValue) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = IpcResult<O>> + Send + 'static,
{
    registry.handle_wire(channel, move |wire: Value| {
        let payload = jp::of(&wire);
        let answer = handler(payload.clone());
        async move {
            let answer = answer.await?;
            jp::hashed(&payload, answer)
        }
    });
}

/// `dolphinType` as the endpoints pass it on: any value. "netplay" and "playback" are the two Dolphins; the manager
/// takes anything else as neither (`getInstallation`'s other branch), and its events carry the value as it came.
fn dolphin_type(v: &JsValue) -> DolphinTypeValue {
    DolphinTypeValue::from_payload(if v.is_undefined() { None } else { Some(v.to_wire()) })
}

/// Node's TypeError [ERR_INVALID_ARG_TYPE] of a path function given `v` for its argument `name` ("path", "paths[0]").
fn invalid_path(name: &str, v: &JsValue) -> InstallError {
    InstallError::named("TypeError [ERR_INVALID_ARG_TYPE]", format!("The \"{name}\" argument must be of type string. {}", jp::received(v)))
}

/// A path argument of Node's path functions: text, else their TypeError.
fn path_text(name: &str, v: &JsValue) -> Result<String, InstallError> {
    match v {
        JsValue::String(text) => Ok(text.clone()),
        other => Err(invalid_path(name, other)),
    }
}

/// `list.map(...)` of a value that should be a list (the launcher's bundle names it `e`): its items, or V8's TypeError.
fn mapped<'a>(v: &'a JsValue, name: &str) -> IpcResult<&'a [JsValue]> {
    match v {
        JsValue::Array(items) => Ok(items),
        JsValue::Undefined | JsValue::Null => Err(jp::read(v, "map").unwrap_err()),
        _ => Err(jp::type_error(format!("{name}.map is not a function"))),
    }
}

/// `items.map((i) => i.path)`: each item's `path` (a nullish item: V8's TypeError). A path that is no text is "",
/// which the release decision reads as a replay without a header, as it reads `undefined`.
fn paths_of(items: &[JsValue]) -> IpcResult<Vec<String>> {
    items
        .iter()
        .map(|item| match jp::read(item, "path")? {
            JsValue::String(path) => Ok(path),
            _ => Ok(String::new()),
        })
        .collect()
}

/// The items of `items.filter((i) => d.paths.includes(i.path))`, as the playback Dolphin's request takes them.
fn kept(items: &[JsValue], paths: &[String]) -> Vec<Value> {
    items
        .iter()
        .filter(|item| matches!(jp::prop(item, "path"), JsValue::String(path) if paths.iter().any(|p| *p == path)))
        .map(JsValue::to_plain)
        .collect()
}

/// `choice = "auto"`: the decision reads `choice === "current"`, anything else as automatic.
fn choice_of(v: &JsValue) -> ReplayPlayChoice {
    match v {
        JsValue::String(text) if text == "current" => ReplayPlayChoice::Current,
        _ => ReplayPlayChoice::Auto,
    }
}

/// `for (const id of ids)` (the launcher's bundle names it `e`): the items a list, a text (by code points), a String
/// object, a Set or a Map gives; each item that is no text is taken by its `String()` (the catalog's keys are texts).
fn ids_of(v: &JsValue) -> IpcResult<Vec<String>> {
    let text = |item: &JsValue| match item {
        JsValue::String(s) => s.clone(),
        other => jp::string_of(other),
    };
    let not_iterable = || Err(jp::type_error("e is not iterable"));
    match v {
        JsValue::Array(items) => Ok(items.iter().map(text).collect()),
        JsValue::String(s) => Ok(s.chars().map(|c| c.to_string()).collect()),
        JsValue::Other(Value::Object(tagged)) => match jp::tag(v) {
            Some("stringObject") => ids_of(&jp::wrapped(v).unwrap_or(JsValue::Undefined)),
            Some("set") => Ok(tagged.get("v").and_then(Value::as_array).map(|items| items.iter().map(|i| text(&JsValue::from_wire(i))).collect()).unwrap_or_default()),
            Some("map") => Ok(tagged
                .get("v")
                .and_then(Value::as_array)
                .map(|pairs| pairs.iter().map(|pair| text(&JsValue::from_wire(pair))).collect())
                .unwrap_or_default()),
            _ => not_iterable(),
        },
        _ => not_iterable(),
    }
}

/// `looks` (`= {}`): each look of a plain object that reads as one. (A look is read only for a game that is set up.)
fn looks_of(v: &JsValue) -> HashMap<String, SearchGameLook> {
    match v {
        JsValue::Object(object) => object.iter().filter_map(|(id, look)| Some((id.clone(), serde_json::from_value(look.to_plain()).ok()?))).collect(),
        _ => HashMap::new(),
    }
}

/// `isHandOffCode(code)`: its checks read `code.length` (undefined and null have none) and test the text; a value
/// that is no text has no length, so only its text as a room code can pass (a String object is its text).
fn hand_off_code(code: &JsValue) -> IpcResult<Option<String>> {
    match code {
        JsValue::Undefined | JsValue::Null => Err(jp::read(code, "length").unwrap_err()),
        JsValue::String(text) => Ok(is_hand_off_code(text).then(|| text.clone())),
        other if jp::tag(other) == Some("stringObject") => hand_off_code(&jp::wrapped(other).unwrap_or(JsValue::Undefined)),
        other => {
            let text = jp::string_of(other);
            Ok(is_room_code(&text).then_some(text))
        }
    }
}

/// `ruleset` of a create request as writeRoomRequest checks it: undefined is none; anything else must be a ruleset
/// code (a String object counts by its text), else its error with the value's `String()`.
fn ruleset_of(code: &str, ruleset: &JsValue) -> IpcResult<Option<String>> {
    let text = match ruleset {
        JsValue::Undefined => return Ok(None),
        JsValue::String(text) => Some(text.clone()),
        other if jp::tag(other) == Some("stringObject") => Some(jp::string_of(other)),
        _ => None,
    };
    match text {
        Some(text) if code == CREATE_ROOM && is_ruleset_code(&text) => Ok(Some(text)),
        _ => Err(IpcError::new(format!("Not a ruleset code for a create request: {}", jp::string_of(ruleset)))),
    }
}

/// `visibility` of a create request (hand_off_target.ts, RoomVisibility): absent is public; anything unknown is an
/// error, so a room meant for some players is never made public.
fn visibility_of(visibility: &JsValue) -> IpcResult<RoomVisibility> {
    match visibility {
        JsValue::Undefined | JsValue::Null => Some(RoomVisibility::Public),
        JsValue::String(text) => RoomVisibility::parse(text),
        _ => None,
    }
    .ok_or_else(|| IpcError::new(format!("Not a kind of room: {}", jp::string_of(visibility))))
}

/// `replaceGame` of a hand-off: another main game that is open and idle closes for it (a tournament's set).
fn replaces_game(payload: &JsValue) -> bool {
    matches!(jp::prop(payload, "replaceGame"), JsValue::Bool(true))
}

/// `roomDetails(ruleset, visibility)` of the values as they came.
fn room_details_of(ruleset: &JsValue, visibility: RoomVisibility) -> String {
    let ruleset = jp::truthy(ruleset).then(|| jp::string_of(ruleset));
    room_details(ruleset.as_deref(), visibility)
}

/// lodash's `isEqual(stored, key)`: the play key file's JSON (null, booleans, numbers, texts, lists, objects) and the
/// key as the page sent it. A wrapper object equals its primitive (lodash compares them by their tag and value); an
/// object of another kind (a Date, a RegExp, a Map) equals nothing JSON gives.
fn is_equal(stored: &JsValue, key: &JsValue) -> bool {
    use JsValue::*;
    let same_number = |a: f64, b: f64| a == b || (a.is_nan() && b.is_nan());
    match (stored, key) {
        (Undefined, Undefined) | (Null, Null) => true,
        (Bool(a), Bool(b)) => a == b,
        (Number(a), Number(b)) => same_number(*a, *b),
        (String(a), String(b)) => a == b,
        (Array(a), Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| is_equal(x, y)),
        (Object(a), Object(b)) => a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| is_equal(v, w))),
        (Bool(_) | Number(_) | String(_), Other(_)) => match (stored, jp::tag(key), jp::wrapped(key)) {
            (Bool(a), Some("booleanObject"), Some(Bool(b))) => *a == b,
            (Number(a), Some("numberObject"), Some(Number(b))) => same_number(*a, b),
            (String(a), Some("stringObject"), Some(String(b))) => *a == b,
            _ => false,
        },
        _ => false,
    }
}
/// A create request's extras for the log: " (ruleset BCDFGH, private)".
fn room_details(ruleset: Option<&str>, visibility: RoomVisibility) -> String {
    let parts: Vec<String> = [
        ruleset.filter(|r| !r.is_empty()).map(|r| format!("ruleset {r}")).unwrap_or_default(),
        if visibility == RoomVisibility::Public { String::new() } else { visibility.name().to_owned() },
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

/// The playback Dolphin started on the replay's release (`{ pplusRelease: d.release }`).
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

/// `pplusVersionStates()`.
fn version_states(m: DolphinManager) -> BoxFuture<'static, IpcResult<crate::manager::PPlusVersionStates>> {
    async move { m.pplus_version_states().await.map_err(ipc_error) }.boxed()
}

/// `setupDolphinIpc({ dolphinManager })`: registers the module's channels and sends the manager's events to the page.
/// Returns the manager (`{ dolphinManager }`). Every handler takes its payload as the page sent it (any value);
/// a text of V8's that names a variable has the short name the page has always been
/// answered with (`e.map is not a function`).
pub fn setup(registry: &mut Registry, events: Events, dolphin_manager: DolphinManager, host: Arc<dyn DolphinIpcHost>) -> DolphinManager {
    let sent = events.clone();
    std::mem::forget(dolphin_manager.subscribe(move |event| sent.emit(DOLPHIN_EVENT, event)));

    let m = dolphin_manager.clone();
    handle(registry, DOWNLOAD_DOLPHIN, move |p| {
        let m = m.clone();
        async move {
            let dolphin_type = dolphin_type(&jp::destructure(&p, "dolphinType")?);
            m.install_dolphin_of(dolphin_type).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, CONFIGURE_DOLPHIN, move |p| {
        let m = m.clone();
        async move {
            let dolphin_type = dolphin_type(&jp::destructure(&p, "dolphinType")?);
            println!("configuring dolphin...");
            match dolphin_type.known() {
                Some(known) => m.configure_dolphin(known, Default::default()).await.map_err(ipc_error)?,
                None => m.configure_dolphin_of_other(&dolphin_type.js_string()).await.map_err(ipc_error)?,
            }
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, SOFT_RESET_DOLPHIN, move |p| {
        let m = m.clone();
        async move {
            let dolphin_type = dolphin_type(&jp::destructure(&p, "dolphinType")?);
            println!("soft resetting dolphin...");
            m.reinstall_dolphin_of(dolphin_type, false).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let (m, h) = (dolphin_manager.clone(), host.clone());
    handle(registry, OPEN_DOLPHIN_SETTINGS_FOLDER, move |p| {
        let (m, h) = (m.clone(), h.clone());
        async move {
            let dolphin_type = dolphin_type(&jp::destructure(&p, "dolphinType")?);
            // Our Dolphin always runs with `-u <User folder>`, so that is where its settings are.
            let install = m.get_installation_of(dolphin_type.known());
            install.ensure_user_folder(None).await.map_err(ipc_error)?;
            h.open_path(install.user_folder().to_owned()).await;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, HARD_RESET_DOLPHIN, move |p| {
        let m = m.clone();
        async move {
            let dolphin_type = dolphin_type(&jp::destructure(&p, "dolphinType")?);
            println!("hard resetting dolphin...");
            m.reinstall_dolphin_of(dolphin_type, true).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, GET_DOLPHIN_PATHS, move |p| {
        let m = m.clone();
        async move {
            let known = dolphin_type(&jp::destructure(&p, "dolphinType")?).known();
            let installation = m.get_installation_of(known);
            let user_folder = installation.user_folder().to_owned();
            let play_key_file = node_path::join(&[&user_folder, DOLPHIN_ONLINE_DIR, "user.json"]);
            Ok(json!({
                "executable": m.get_dolphin_executable_path_of(known),
                "userFolder": user_folder,
                "playKeyFile": play_key_file,
                "gameFilesFolder": m.netplay_folder(),
            }))
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, MOVE_MAIN_FOLDER, move |p| {
        let m = m.clone();
        async move {
            let folder = jp::destructure(&p, "folder")?;
            // (chooseMainFolder's path.resolve refuses what is no text, after the move's own checks.)
            match m.move_main_folder_value(path_text("paths[0]", &folder)).await {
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
    handle(registry, STORE_PLAY_KEY_FILE, move |p| {
        let m = m.clone();
        async move {
            let key = jp::destructure(&p, "key")?;
            let installation = m.get_installation(DolphinLaunchType::Netplay);
            let key_path = installation.find_play_key().await.map_err(ipc_error)?;
            // `writeFile(keyPath, JSON.stringify(playKey, null, 2))`: the stringify throws for a BigInt or a cycle, and
            // writeFile refuses the undefined it gives for undefined.
            if let Some(err) = jp::stringify_failure(&key) {
                return Err(err);
            }
            let Some(contents) = ppo_common::js_json::stringify_pretty(&key, 2) else {
                return Err(IpcError::named(
                    "TypeError [ERR_INVALID_ARG_TYPE]",
                    "The \"data\" argument must be of type string or an instance of Buffer, TypedArray, or DataView. Received undefined",
                ));
            };
            tokio::fs::write(&key_path, contents).await.map_err(|e| dolphin_error(ppo_dolphin_base::error::DolphinError::fs(&e, "open", &key_path)))?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, CHECK_PLAY_KEY_EXISTS, move |p| {
        let m = m.clone();
        async move {
            let key = jp::destructure(&p, "key")?;
            let installation = m.get_installation(DolphinLaunchType::Netplay);
            let key_path = installation.find_play_key().await.map_err(ipc_error)?;
            if !ppo_common::file_exists::file_exists(&key_path).await {
                return Ok(json!({ "exists": false }));
            }
            let read = tokio::fs::read(&key_path).await;
            let stored = match read {
                // (`JSON.parse(buffer.toString())`: V8's reading and its SyntaxError text.)
                Ok(bytes) => ppo_common::js_json::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| format!("SyntaxError: {e}")),
                Err(err) => Err(format!("Error: {}", ppo_common::node_error::NodeError::from_io_read_file(&err, &key_path).message)),
            };
            match stored {
                // (lodash's isEqual: objects whatever their keys' order.)
                Ok(stored) => Ok(json!({ "exists": is_equal(&stored, &key) })),
                Err(text) => {
                    LOG.warn(text);
                    Ok(json!({ "exists": false }))
                }
            }
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, REMOVE_PLAY_KEY_FILE, move |_| {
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
    handle(registry, VIEW_SLP_REPLAY, move |p| {
        let m = m.clone();
        async move {
            let files = jp::destructure(&p, "files")?;
            let (choice, command_id, nav) = (jp::prop(&p, "choice"), jp::prop(&p, "commandId"), jp::prop(&p, "nav"));
            let files = mapped(&files, "e")?;
            let d = m.decide_replay_release(&paths_of(files)?, choice_of(&choice)).await.map_err(ipc_error)?;
            if matches!(d.result, ReplayPlayResult::Playing { .. }) {
                let mut comm = Map::new();
                comm.insert("mode".into(), json!("queue"));
                comm.insert("queue".into(), Value::Array(kept(files, &d.paths)));
                put_true(&mut comm, "playAnyway", d.play_anyway);
                comm.insert(
                    "commandId".into(),
                    match command_id {
                        JsValue::String(id) => Value::String(id),
                        _ => Value::Null,
                    },
                );
                put_value(&mut comm, "nav", (!nav.is_undefined()).then(|| nav.to_plain()));
                play(&m, comm, d.release.clone()).await?;
            }
            Ok(d.result)
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, SET_PLAYBACK_OVERLAY, move |p| {
        let m = m.clone();
        async move {
            match jp::destructure(&p, "overlay")? {
                JsValue::Undefined => m.set_playback_overlay_undefined().await,
                JsValue::Null => m.set_playback_overlay(None).await,
                overlay => m.set_playback_overlay(Some(PlaybackOverlayFile::from_raw(overlay.to_plain()))).await,
            }
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, PLAY_HIGHLIGHTS, move |p| {
        let m = m.clone();
        async move {
            let items = jp::destructure(&p, "items")?;
            let (command_id, choice, list, update_only) = (jp::prop(&p, "commandId"), jp::prop(&p, "choice"), jp::prop(&p, "list"), jp::prop(&p, "updateOnly"));
            // (An update of the list's stars and count: only to a Dolphin playing it, on its release already.)
            if jp::truthy(&update_only) && !m.is_playback_open("playback") {
                return Ok(ReplayPlayResult::Playing { release: None, skipped: 0.into(), skipped_release: None });
            }
            let items = mapped(&items, "e")?;
            let d = m.decide_replay_release(&paths_of(items)?, choice_of(&choice)).await.map_err(ipc_error)?;
            if matches!(d.result, ReplayPlayResult::Playing { .. }) {
                let mut comm = Map::new();
                comm.insert("mode".into(), json!("highlights"));
                comm.insert("queue".into(), Value::Array(kept(items, &d.paths)));
                comm.insert("commandId".into(), if command_id.is_nullish() { Value::Null } else { command_id.to_plain() });
                put_true(&mut comm, "playAnyway", d.play_anyway);
                // (`list?.marks`, `list?.nav`.)
                let of_list = |key: &str| if list.is_nullish() { None } else { Some(jp::prop(&list, key)).filter(|v| !v.is_undefined()).map(|v| v.to_plain()) };
                put_value(&mut comm, "marks", of_list("marks"));
                put_value(&mut comm, "nav", of_list("nav"));
                play(&m, comm, d.release.clone()).await?;
            }
            Ok(d.result)
        }
    });

    // Rendering (render_queue): every replay on its own Project+ release, so a request whose
    // releases are not all here yet is answered as a play request is, and the renderer asks.
    let m = dolphin_manager.clone();
    handle(registry, RENDER_HIGHLIGHTS, move |p| {
        let m = m.clone();
        async move {
            let request = jp::destructure(&p, "request")?;
            let choice = jp::prop(&p, "choice");
            // `const { names, music, combo, wholeMatch } = request` (the bundle names it `e`).
            if request.is_nullish() {
                let what = if request.is_undefined() { "undefined" } else { "null" };
                return Err(jp::type_error(format!("Cannot destructure property 'names' of 'e' as it is {what}.")));
            }
            let raw_items = jp::prop(&request, "items");
            if jp::truthy(&jp::prop(&request, "wholeMatch")) {
                // (`Promise.all(request.items.map(...))`.)
                if !matches!(raw_items, JsValue::Array(_)) {
                    return Err(match raw_items {
                        JsValue::Undefined | JsValue::Null => jp::read(&raw_items, "map").unwrap_err(),
                        _ => jp::type_error("e.items.map is not a function"),
                    });
                }
            } else {
                // (`!items.length`: a value without a length has no items; a text with some has no `map`.)
                match &raw_items {
                    JsValue::Undefined | JsValue::Null => return Err(jp::read(&raw_items, "length").unwrap_err()),
                    JsValue::Array(items) if items.is_empty() => return Ok(RenderResult::Queued { jobs: Vec::new() }),
                    JsValue::Array(_) => {}
                    JsValue::String(text) if !text.is_empty() => return Err(jp::type_error("o.map is not a function")),
                    _ => return Ok(RenderResult::Queued { jobs: Vec::new() }),
                }
            }
            let RenderRequest { items, names, music, combo, whole_match } = serde_json::from_value(request.to_plain())
                .map_err(|err| IpcError::new(format!("{RENDER_HIGHLIGHTS}: the request is not one the port reads: {err}")))?;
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
            let d = m.decide_render_releases(&paths, choice_of(&choice)).await.map_err(ipc_error)?;
            if let Some(result) = d.result {
                return Ok(match result {
                    ReplayPlayResult::NeedsFiles { release, current, download_bytes } => RenderResult::NeedsFiles { release, current, download_bytes },
                    ReplayPlayResult::Unplayable { release, current, is_mod, game } => RenderResult::Unplayable { release, current, is_mod, game },
                    // (decideRenderReleases answers no "playing")
                    ReplayPlayResult::Playing { .. } => RenderResult::Queued { jobs: Vec::new() },
                });
            }
            let resolution = m.clip_resolution();
            let job = |name: Option<String>, pieces: Vec<RenderJobPiece>| RenderJob { name, music, play_anyway: d.play_anyway, resolution, pieces, whole_match };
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
                vec![job(names.first().cloned(), pieces)]
            } else {
                items
                    .into_iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let name = names.get(i).or(names.first()).cloned();
                        job(name, vec![RenderJobPiece { release: d.releases.get(i).cloned().flatten(), items: vec![item] }])
                    })
                    .collect()
            };
            Ok(RenderResult::Queued { jobs: m.renders().add(jobs)? })
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, CANCEL_RENDER, move |p| {
        let m = m.clone();
        async move {
            // (`entries.find((e) => e.info.jobId === jobId)`: an id that is no text finds none.)
            if let JsValue::String(job_id) = jp::destructure(&p, "jobId")? {
                m.renders().cancel(&job_id);
            }
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, GET_RENDER_JOBS, move |_| {
        let m = m.clone();
        async move { Ok(json!({ "jobs": m.renders().jobs() })) }
    });

    let m = dolphin_manager.clone();
    handle(registry, FIND_MISSING_DLLS, move |p| {
        let m = m.clone();
        async move {
            let known = dolphin_type(&jp::destructure(&p, "dolphinType")?).known();
            let exe = m.get_installation_of(known).find_dolphin_executable().await.map_err(ipc_error)?;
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
    handle(registry, GET_PPLUS_VERSIONS, move |_| version_states(m.clone()));

    let (m, e) = (dolphin_manager.clone(), events.clone());
    handle(registry, PREPARE_PPLUS_RELEASE, move |p| {
        let (m, e) = (m.clone(), e.clone());
        async move {
            let release = jp::destructure(&p, "release")?;
            let (import_from, reason) = (jp::prop(&p, "importFrom"), jp::prop(&p, "reason"));
            // (Not swept by the payload golden: it gets Project+'s files, a download. A release or importFrom that is
            // no text is refused with this launcher's own text.)
            let JsValue::String(release) = release else {
                return Err(IpcError::new(format!("{PREPARE_PPLUS_RELEASE}: the payload is not what the endpoint takes: release")));
            };
            let import_from = match import_from {
                JsValue::Undefined | JsValue::Null => None,
                JsValue::String(text) => Some(text),
                _ => return Err(IpcError::new(format!("{PREPARE_PPLUS_RELEASE}: the payload is not what the endpoint takes: importFrom"))),
            };
            let reason = (!reason.is_undefined()).then(|| reason.to_plain());
            let progress_release = release.clone();
            let on_progress: PrepareProgressFn = Arc::new(move |progress| {
                e.emit(
                    DOLPHIN_EVENT,
                    json!({
                        "type": "PPLUS_PREPARE_PROGRESS",
                        "release": progress_release,
                        "phase": progress.phase,
                        "current": ppo_common::js_number::value(progress.current),
                        "total": ppo_common::js_number::value(progress.total),
                    }),
                );
            });
            match m.prepare_pplus_release(&release, import_from.as_deref(), Some(on_progress), kept_reason(reason.as_ref())).await {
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
    handle(registry, REMOVE_PPLUS_RELEASE, move |p| {
        let m = m.clone();
        async move {
            // (The versions store joins the release to its folder: path.join refuses what is no text.)
            let release = path_text("path", &jp::destructure(&p, "release")?).map_err(ipc_error)?;
            m.remove_pplus_release(&release).await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, REMOVE_PROJECT_PLUS, move |_| {
        let m = m.clone();
        async move {
            m.remove_project_plus().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, GET_PROJECT_PLUS, move |_| {
        let m = m.clone();
        async move {
            m.get_project_plus().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, LAUNCH_NETPLAY_DOLPHIN, move |p| {
        let m = m.clone();
        async move {
            let boot_game = jp::destructure(&p, "bootGame")?;
            // (`opts.bootGame === true` picks the start to wait for; `opts.bootGame || launchGameOnPlay` boots.)
            let exactly_true = matches!(boot_game, JsValue::Bool(true));
            m.launch_netplay_dolphin_value(exactly_true, jp::truthy(&boot_game)).await.map_err(ipc_error)
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, REPLACE_PROJECT_PLUS_CARD, move |_| {
        let m = m.clone();
        async move {
            m.replace_project_plus_card().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, CLOSE_NETPLAY_IF_IDLE, move |_| {
        let m = m.clone();
        async move { Ok(json!({ "closed": m.close_netplay_if_idle().await.map_err(ipc_error)? })) }
    });

    let m = dolphin_manager.clone();
    handle(registry, PREPARE_SEARCH_GAMES, move |p| {
        let m = m.clone();
        async move {
            let ids = jp::destructure(&p, "ids")?;
            let looks = jp::prop(&p, "looks");
            let ids = ids_of(&ids)?;
            Ok(json!({ "names": m.prepare_search_games(&ids, &looks_of(&looks)).await.map_err(ipc_error)? }))
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, GAME_SWITCH_REQUEST, move |_| {
        let m = m.clone();
        async move { Ok(json!({ "request": m.game_switch_request().await })) }
    });

    let m = dolphin_manager.clone();
    handle(registry, CLOSE_NETPLAY_FOR_SWITCH, move |_| {
        let m = m.clone();
        async move {
            m.close_netplay_for_switch().await.map_err(ipc_error)?;
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, NETPLAY_FOCUSED, move |_| {
        let m = m.clone();
        async move {
            let (focused, searching) = m.netplay_focused().await;
            Ok(json!({ "focused": focused, "searching": searching }))
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, JOIN_ROOM_IN_GAME, move |p| {
        let m = m.clone();
        async move {
            let code_value = jp::destructure(&p, "code")?;
            let (ruleset, visibility) = (jp::prop(&p, "ruleset"), visibility_of(&jp::prop(&p, "visibility"))?);
            let Some(code) = hand_off_code(&code_value)? else {
                return Err(IpcError::new(format!("Not a room or connect code: {}", jp::string_of(&code_value))));
            };
            if !m.is_netplay_running() {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A newer EmissaryRecomp was downloaded while it ran: an idle one closes, and the click starts
            // the new version (closeEmissaryForUpdate). One in a match, a search or a set gets the click.
            if m.close_emissary_for_update().await.map_err(ipc_error)? {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A Dolphin open without a game (its game was stopped, or Configure's) closes, and the click
            // starts one. Dolphin itself says (quit_if_idle): game-status.json stays fresh after a
            // stopped game, so a hand-off to it was "accepted" and never happened.
            if m.close_netplay_if_idle().await.map_err(ipc_error)? {
                return Ok(RoomHandOffResult::NotRunning);
            }
            // A Brawl Mods build or Project Punch has no P+ online plugin: its Dolphin would answer the
            // request "accepted" (held as for a game still booting, as it never reports P+'s menus) and
            // never go to the room (bug report #281, a Cobalt game in Training).
            let details = room_details_of(&ruleset, visibility);
            if let Some(other_game) = m.hand_off_refused_by() {
                // A tournament's set, whose clock runs: another main game that is idle makes way for it.
                if replaces_game(&p) {
                    if let Some(result) = m.close_netplay_for_set().await.map_err(ipc_error)? {
                        LOG.info(format!("Room {code}{details}: the open Dolphin plays {other_game}, which {}", if matches!(result, RoomHandOffResult::Busy) { "is busy" } else { "was closed" }));
                        return Ok(result);
                    }
                }
                LOG.info(format!("Room {code}{details} not handed off: the open Dolphin plays {other_game}"));
                return Ok(RoomHandOffResult::OtherGame { game: other_game });
            }
            let online_dir = m.netplay_online_dir();
            // (handOffRoom writes the request as writeRoomRequest checks it.)
            let ruleset = ruleset_of(&code, &ruleset)?;
            let options = HandOffOptions { ruleset, visibility: Some(visibility), ..Default::default() };
            let result = hand_off_room(&online_dir, &code, options).await.map_err(dolphin_error)?;
            let outcome = serde_json::to_value(&result).ok().and_then(|v| v.get("outcome").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
            LOG.info(format!("Room {code}{details} handed to the running game: {outcome}"));
            Ok(result)
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, PREPARE_ROOM_LAUNCH, move |p| {
        let m = m.clone();
        async move {
            let code_value = jp::destructure(&p, "code")?;
            let (ruleset_value, visibility) = (jp::prop(&p, "ruleset"), visibility_of(&jp::prop(&p, "visibility"))?);
            m.hold_snapshot_makers();
            let online_dir = m.netplay_online_dir();
            ppo_common::fs_stat::create_dir_all_async(&online_dir).await.map_err(|err| ipc_error(InstallError::io(&err, "mkdir", &online_dir)))?;
            // writeRoomRequest's checks, in its order, on the values as they came.
            let Some(code) = hand_off_code(&code_value)? else {
                return Err(IpcError::new(format!("Not a room or connect code: {}", jp::string_of(&code_value))));
            };
            let ruleset = ruleset_of(&code, &ruleset_value)?;
            if visibility != RoomVisibility::Public && code != CREATE_ROOM {
                return Err(IpcError::new(format!("Only a create request can be private: {code}")));
            }
            let now = ppo_common::js::date_now() as i64;
            let req = write_room_request(&online_dir, &code, now, ruleset.as_deref(), Some(visibility)).await.map_err(dolphin_error)?;
            let details = room_details_of(&ruleset_value, visibility);
            LOG.info(format!("Room {code}{details} requested for the game about to start ({})", req.id));
            Ok(json!({ "id": req.id }))
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, CANCEL_ROOM_LAUNCH, move |p| {
        let m = m.clone();
        async move {
            // (`if (id)`: a falsy id takes any request back; a truthy one that is no text is never the request's.)
            match jp::destructure(&p, "id")? {
                JsValue::String(id) => {
                    clear_room_request(&m.netplay_online_dir(), Some(&id)).await;
                }
                id if jp::truthy(&id) => {}
                _ => {
                    clear_room_request(&m.netplay_online_dir(), None).await;
                }
            }
            Ok(success())
        }
    });

    let m = dolphin_manager.clone();
    handle(registry, GET_CHAT_KEY, move |_| {
        let m = m.clone();
        async move { Ok(json!({ "chatKey": m.get_installation(DolphinLaunchType::Netplay).get_chat_key().await })) }
    });

    let m = dolphin_manager.clone();
    handle(registry, SET_CHAT_KEY, move |p| {
        let m = m.clone();
        async move {
            let press = jp::destructure(&p, "press")?;
            // (chatKeyExpression reads `press.ctrlKey` first; a press without a key's code and name is no key.)
            let press: ChatKeyPress = match &press {
                JsValue::Undefined | JsValue::Null => return Err(jp::read(&press, "ctrlKey").unwrap_err()),
                JsValue::Object(_) => serde_json::from_value(press.to_plain()).unwrap_or_else(|_| no_key()),
                _ => no_key(),
            };
            let chat_key = chat_key_expression(&press, Platform::current().node_name());
            if let Some(chat_key) = &chat_key {
                m.get_installation(DolphinLaunchType::Netplay).set_chat_key(chat_key).await.map_err(ipc_error)?;
            }
            Ok(json!({ "chatKey": chat_key }))
        }
    });

    let h = host.clone();
    handle(registry, INSTALL_ROSETTA, move |_| {
        let h = h.clone();
        async move { Ok(json!({ "exitCode": h.install_rosetta().await })) }
    });

    dolphin_manager
}

/// A press with no key in it (chatKeyExpression's answer for it is null).
fn no_key() -> ChatKeyPress {
    ChatKeyPress { code: String::new(), key: String::new(), ctrl_key: None, alt_key: None, shift_key: None, meta_key: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_off_replaces_the_open_game_only_when_the_page_says_so() {
        let asked = |payload: Value| replaces_game(&jp::of(&payload));
        assert!(asked(serde_json::json!({"code": "ABCD", "replaceGame": true})));
        assert!(!asked(serde_json::json!({"code": "ABCD", "replaceGame": false})));
        assert!(!asked(serde_json::json!({"code": "ABCD"})));
    }
}
