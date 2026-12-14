//! project_punch/setup.ts: Home's lab button, its dialog and Settings > Add-ons.
//!
//! What setup.ts took from the Dolphin manager is taken as the `PunchDolphin` trait, each method
//! with the TypeScript call it stands for (PORT_NOTES.md "Needs from others").

use crate::ipc::*;
use crate::project_punch::{ProjectPunch, ProjectPunchOptions, PROJECT_PUNCH_FOLDER};
use crate::PpResult;
use futures::future::BoxFuture;
use ppo_common::node_path;
use ppo_common::test_mode::read_test_mode;
use ppo_core::Scope;
use ppo_ipc::{Events, IpcError, Registry, Success};
use ppo_common::js_value::JsValue;
use ppo_ipc::js::TAG;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const LOG: Scope = Scope::new("dolphin/project_punch");

/// What setup.ts calls of the Dolphin manager.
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
    /// `await dolphinManager.launchProjectPunch(card, onClosed)`: its answer
    /// (`{ emissaryFallback? }`) as it is.
    fn launch_project_punch(&self, card: String, on_closed: Box<dyn FnOnce() + Send>) -> BoxFuture<'static, Result<Value, IpcError>>;
}

/// What `setupProjectPunchIpc` took, and what it read of Electron and the process.
pub struct PunchSetup {
    pub dolphin: Arc<dyn PunchDolphin>,
    /// `process.env`
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
    /// `app.isPackaged`
    pub is_packaged: bool,
    /// The store's fetch and clone (tests); the rest is set here.
    pub fetch: Option<Arc<dyn ppo_common::download::Transport + Send + Sync>>,
    pub other_pplus_build: Option<Arc<dyn Fn(String, String) -> BoxFuture<'static, Option<String>> + Send + Sync>>,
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
        let env = &i.setup.env;
        let active = read_test_mode(&|k| env(k), i.setup.is_packaged).map(|t| t.active).unwrap_or(false);
        // Installs an older release, to try updating (`PPO_PROJECT_PUNCH_TAG=v1.3.0`).
        let tag = if active || !i.setup.is_packaged { env("PPO_PROJECT_PUNCH_TAG").map(|t| ppo_common::js::trim(&t).to_owned()).filter(|t| !t.is_empty()) } else { None };
        let (d1, d2) = (i.setup.dolphin.clone(), i.setup.dolphin.clone());
        let events = i.events.clone();
        let pp = ProjectPunch::new(ProjectPunchOptions {
            root,
            source_card: Arc::new(move || d1.plain_sd_card_image()),
            pplus_release: Arc::new(move || d2.pplus_release_version()),
            other_pplus_build: i.setup.other_pplus_build.clone().unwrap_or_else(|| {
                Arc::new(|card, release| Box::pin(async move { ppo_dolphin_install::pplus_builds::other_project_plus_build(&card, &release, None).await }))
            }),
            tag,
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
/// payload (undefined) and null are two things, as in Electron.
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

fn has_bigint(v: &JsValue) -> bool {
    match v {
        JsValue::Array(items) => items.iter().any(has_bigint),
        JsValue::Object(object) => object.iter().any(|(_, item)| has_bigint(item)),
        JsValue::Other(Value::Object(map)) => {
            tag(v) == Some("bigint")
                || (tag(v) == Some("bytes")
                    && matches!(map.get("t").and_then(Value::as_str), Some("BigInt64Array" | "BigUint64Array"))
                    && map.get("v").and_then(Value::as_str).is_some_and(|bytes| !bytes.is_empty()))
        }
        _ => false,
    }
}

/// utils/ipc.ts's wrapper: after the handler answered, the payload is written with
/// `JSON.stringify` for its hash, which throws for a BigInt anywhere in it; the endpoint then
/// rejects with that, after what the handler did. It writes `payload || {}`: a payload of 0n is
/// written as `{}`, no error.
fn hashed<T>(payload: &JsValue, answer: T) -> Result<T, IpcError> {
    let zero = matches!(payload, JsValue::Other(Value::Object(map)) if tag(payload) == Some("bigint") && map.get("v").and_then(Value::as_str) == Some("0"));
    if !zero && has_bigint(payload) {
        return Err(type_error("Do not know how to serialize a BigInt"));
    }
    Ok(answer)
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

/// setup.ts.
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
            let card = pp.card_for_play().await?;
            pp.set_running(true);
            let closed = pp.clone();
            match h.0.setup.dolphin.launch_project_punch(card, Box::new(move || closed.set_running(false))).await {
                Ok(answer) => hashed(&payload_of(&raw), answer),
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
