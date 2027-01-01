//! Home's lab button, its dialog and Settings > Add-ons: the endpoints.
//!
//! What this needs of the Dolphin manager is the `PunchDolphin` trait.

use crate::ipc::*;
use crate::project_punch::{PracticeStart, ProjectPunch, ProjectPunchOptions, PROJECT_PUNCH_FOLDER};
use crate::PpResult;
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, Registry, Success};
use ppo_common::js_value::JsValue;
use ppo_ipc::js::TAG;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const LOG: Scope = Scope::new("dolphin/project_punch");

/// What the endpoints call of the Dolphin manager.
pub trait PunchDolphin: Send + Sync {
    /// `dolphinManager.netplayFolder()`
    fn netplay_folder(&self) -> String;
    /// `dolphinManager.plainSdCardImage()`
    fn plain_sd_card_image(&self) -> String;
    /// `dolphinManager.pplusReleaseVersion()`
    fn pplus_release_version(&self) -> String;
    /// `await dolphinManager.removeCardWithEmissaryLinks(card, remove)`: runs `remove` and takes
    /// EmissaryRecomp's link to the card with it.
    fn remove_card_with_emissary_links(&self, card: String, remove: Box<dyn FnOnce() -> BoxFuture<'static, PpResult<()>> + Send>) -> BoxFuture<'static, Result<(), IpcError>>;
    /// What the game saved on the card in its last run goes on it (with the player's skins on, that is kept beside).
    /// Before anything else changes the card.
    fn keep_card_writes(&self) -> BoxFuture<'static, ()>;
    /// `await dolphinManager.launchProjectPunch(card, onClosed)`: its answer
    /// (`{ emissaryFallback? }`) as it is.
    fn launch_project_punch(&self, card: String, on_closed: Box<dyn FnOnce() + Send>) -> BoxFuture<'static, Result<Value, IpcError>>;
    /// Closes the replay viewer (not Multiview's or a room's).
    fn close_replay_viewer(&self);
}

/// How long the replay viewer stays once the game it asked for was started (Play from here): until
/// the game's window is up, so there is always one to look at. The page's `TRAINING_SHOWN_MS`.
const VIEWER_KEPT: Duration = Duration::from_millis(3000);

/// What the endpoints are set up with, and what they read of the process.
pub struct PunchSetup {
    pub dolphin: Arc<dyn PunchDolphin>,
    /// `process.env`
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// Whether the launcher runs as installed (not from a development build).
    pub is_packaged: bool,
    /// The store's fetch and clone (tests); the rest is set here.
    pub fetch: Option<Arc<dyn ppo_common::download::Transport + Send + Sync>>,
    pub other_pplus_build: Option<Arc<dyn Fn(String, String) -> BoxFuture<'static, Option<String>> + Send + Sync>>,
    /// The build the games catalog pins (`training`); None: this launcher's own.
    pub pinned: Option<Arc<dyn Fn() -> BoxFuture<'static, Option<crate::types::ProjectPunchRelease>> + Send + Sync>>,
    /// The replay folders (the settings' root and extra ones); None: no replays go on the card.
    pub replay_folders: Option<Arc<dyn Fn() -> Vec<String> + Send + Sync>>,
}

/// `projectPunch()`: the store of the netplay folder now (one per folder).
#[derive(Clone)]
pub struct PunchHandle(Arc<HandleInner>);

struct HandleInner {
    setup: PunchSetup,
    events: Events,
    store: Mutex<Option<ProjectPunch>>,
}

impl PunchHandle {
    pub fn project_punch(&self) -> ProjectPunch {
        let i = &self.0;
        let root = node_path::join(&[&i.setup.dolphin.netplay_folder(), PROJECT_PUNCH_FOLDER]);
        let mut store = i.store.lock().unwrap();
        if let Some(pp) = store.as_ref().filter(|pp| pp.root() == root) {
            return pp.clone();
        }
        let (d1, d2) = (i.setup.dolphin.clone(), i.setup.dolphin.clone());
        let events = i.events.clone();
        let pp = ProjectPunch::new(ProjectPunchOptions {
            root,
            source_card: Arc::new(move || d1.plain_sd_card_image()),
            pplus_release: Arc::new(move || d2.pplus_release_version()),
            other_pplus_build: i.setup.other_pplus_build.clone().unwrap_or_else(|| {
                Arc::new(|card, release| Box::pin(async move { ppo_dolphin_install::pplus_builds::other_project_plus_build(&card, &release, None).await }))
            }),
            pinned: i.setup.pinned.clone().unwrap_or_else(|| Arc::new(|| Box::pin(async { None }))),
            replay_folders: i.setup.replay_folders.clone().unwrap_or_else(|| Arc::new(Vec::new)),
            fetch: i.setup.fetch.clone(),
            // warn: main.log keeps warn and up in packaged builds; installs, updates and failures belong in bug reports.
            log: Some(Arc::new(|m| LOG.warn(m))),
            on_change: Some(Arc::new(move |state| events.emit(PROJECT_PUNCH_STATE, state))),
            clone: None,
        });
        *store = Some(pp.clone());
        pp
    }
}

/// The payload as the handler's code had it: a structured clone of what the page sent, any value.
/// The handlers are registered with `handle_wire`: the payload is the bridge's value, where no
/// payload (undefined) and null are two things.
fn payload_of(payload: &Value) -> JsValue {
    JsValue::from_wire(payload)
}

fn type_error(message: &str) -> IpcError {
    IpcError::named("TypeError", message)
}

fn tag(v: &JsValue) -> Option<&str> {
    match v {
        JsValue::Other(Value::Object(map)) => map.get(TAG).and_then(Value::as_str),
        _ => None,
    }
}

/// The IPC wrapper (ppo_common::js_payload::hashed): after the handler answered, the payload is written with
/// `JSON.stringify` for its hash, which throws for a BigInt anywhere in it or an object that
/// contains itself (whichever it meets first); the endpoint then rejects with that, after what the
/// handler did. It writes `payload || {}`: a payload of 0n is written as `{}`, no error.
fn hashed<T>(payload: &JsValue, answer: T) -> Result<T, IpcError> {
    match ppo_common::js_payload::json_failure(payload) {
        Some(err) => Err(err),
        None => Ok(answer),
    }
}

/// getState's `async ({ refresh })`: undefined and null cannot be destructured; any other value's
/// `refresh` is its own property (a primitive's is undefined), taken for its truthiness.
fn refresh_of(payload: &JsValue) -> Result<bool, IpcError> {
    let refresh = match payload {
        JsValue::Undefined => return Err(type_error("Cannot destructure property 'refresh' of 'undefined' as it is undefined.")),
        JsValue::Null => return Err(type_error("Cannot destructure property 'refresh' of 'object null' as it is null.")),
        JsValue::Object(object) => object.get("refresh").cloned().unwrap_or(JsValue::Undefined),
        _ => JsValue::Undefined,
    };
    Ok(match &refresh {
        // `!!0n` is false; any other BigInt is true.
        JsValue::Other(Value::Object(map)) if tag(&refresh) == Some("bigint") => map.get("v").and_then(Value::as_str) != Some("0"),
        other => other.truthy(),
    })
}

/// Registers the endpoints.
pub fn setup(registry: &mut Registry, events: Events, deps: PunchSetup) -> PunchHandle {
    let handle = PunchHandle(Arc::new(HandleInner { setup: deps, events, store: Mutex::new(None) }));

    let h = handle.clone();
    registry.handle_wire(PROJECT_PUNCH_GET_STATE, move |raw: Value| {
        let h = h.clone();
        async move {
            let payload = payload_of(&raw);
            let refresh = refresh_of(&payload)?;
            let state = h.project_punch().state(refresh).await;
            hashed(&payload, state)
        }
    });

    let h = handle.clone();
    registry.handle_wire(PROJECT_PUNCH_INSTALL, move |raw: Value| {
        let h = h.clone();
        async move {
            h.0.setup.dolphin.keep_card_writes().await;
            let answer = match h.project_punch().install().await {
                Ok(state) => json!({ "ok": true, "state": state }),
                Err(err) => json!({ "ok": false, "cancelled": err.is_cancelled(), "message": err.message }),
            };
            hashed(&payload_of(&raw), answer)
        }
    });

    let h = handle.clone();
    registry.handle_wire(PROJECT_PUNCH_CANCEL, move |raw: Value| {
        let h = h.clone();
        async move {
            h.project_punch().cancel();
            hashed(&payload_of(&raw), Success::OK)
        }
    });

    let h = handle.clone();
    registry.handle_wire(PROJECT_PUNCH_REMOVE, move |raw: Value| {
        let h = h.clone();
        async move {
            let pp = h.project_punch();
            // EmissaryRecomp's link to the card, when it played it, goes with it.
            let card = pp.card_image();
            h.0.setup.dolphin.remove_card_with_emissary_links(card, Box::new(move || Box::pin(async move { pp.remove().await }))).await?;
            hashed(&payload_of(&raw), Success::OK)
        }
    });

    let h = handle.clone();
    registry.handle_wire(PROJECT_PUNCH_PLAY, move |raw: Value| {
        let h = h.clone();
        async move {
            let pp = h.project_punch();
            // `{ replay }`: a .brep on this computer to practice (Practice in Training), else the lab button.
            let payload = payload_of(&raw);
            let replay = match &payload {
                JsValue::Object(object) => match object.get("replay") {
                    Some(JsValue::String(path)) if !path.is_empty() => Some(path.clone()),
                    _ => None,
                },
                _ => None,
            };
            // `start`: `{ frame, port }`, where in it to play on and as whom (the viewer's Play from here).
            let start = raw.get("start").and_then(PracticeStart::from_value);
            h.0.setup.dolphin.keep_card_writes().await;
            // A card behind the pinned build is updated first (its popup shows how far); Cancel plays nothing.
            if !pp.update_for_play().await? {
                return hashed(&payload_of(&raw), json!({ "cancelled": true }));
            }
            let card = pp.card_for_play(replay, start).await?;
            pp.set_running(true);
            let closed = pp.clone();
            match h.0.setup.dolphin.launch_project_punch(card, Box::new(move || closed.set_running(false))).await {
                Ok(answer) => {
                    // Play from here goes on in the game: one game open, not two. (Still open when the game
                    // closed again at once.)
                    if start.is_some() {
                        let (h, pp) = (h.clone(), pp.clone());
                        tokio::spawn(async move {
                            tokio::time::sleep(VIEWER_KEPT).await;
                            if pp.running() {
                                h.0.setup.dolphin.close_replay_viewer();
                            }
                        });
                    }
                    hashed(&payload_of(&raw), answer)
                }
                Err(err) => {
                    pp.set_running(false);
                    Err(err)
                }
            }
        }
    });

    handle
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wire(value: Value) -> JsValue {
        JsValue::from_wire(&value)
    }

    #[test]
    fn the_hash_fails_for_a_bigint_but_not_for_0n_alone_or_an_empty_bigint_array() {
        assert!(hashed(&wire(json!({"$ppo": "bigint", "v": "0"})), ()).is_ok());
        assert!(hashed(&wire(json!({"$ppo": "bigint", "v": "1"})), ()).is_err());
        assert!(hashed(&wire(json!({"a": {"$ppo": "bigint", "v": "0"}})), ()).is_err());
        assert!(hashed(&wire(json!([{"$ppo": "bytes", "t": "BigInt64Array", "v": ""}])), ()).is_ok());
        assert!(hashed(&wire(json!([{"$ppo": "bytes", "t": "BigInt64Array", "v": "AQAAAAAAAAA="}])), ()).is_err());
        assert!(hashed(&wire(json!({"$ppo": "map", "v": [[{"$ppo": "bigint", "v": "1"}, 1]]})), ()).is_ok());
    }
}
