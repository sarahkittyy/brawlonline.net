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

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}

/// setup.ts.
pub fn setup(registry: &mut Registry, events: Events, deps: PunchSetup) -> PunchHandle {
    let handle = PunchHandle(Arc::new(HandleInner { setup: deps, events, store: Mutex::new(None) }));

    let h = handle.clone();
    registry.handle(PROJECT_PUNCH_GET_STATE, move |payload: Value| {
        let h = h.clone();
        async move { Ok(h.project_punch().state(truthy(payload.get("refresh"))).await) }
    });

    let h = handle.clone();
    registry.handle(PROJECT_PUNCH_INSTALL, move |_: Value| {
        let h = h.clone();
        async move {
            Ok(match h.project_punch().install().await {
                Ok(state) => json!({ "ok": true, "state": state }),
                Err(err) => json!({ "ok": false, "cancelled": err.is_cancelled(), "message": err.message }),
            })
        }
    });

    let h = handle.clone();
    registry.handle(PROJECT_PUNCH_CANCEL, move |_: Value| {
        let h = h.clone();
        async move {
            h.project_punch().cancel();
            Ok(Success::OK)
        }
    });

    let h = handle.clone();
    registry.handle(PROJECT_PUNCH_REMOVE, move |_: Value| {
        let h = h.clone();
        async move {
            let pp = h.project_punch();
            // EmissaryRecomp's link to the card, when it played it, goes with it.
            let card = pp.card_image();
            h.0.setup.dolphin.remove_card_with_emissary_links(card, Box::new(move || Box::pin(async move { pp.remove().await }))).await?;
            Ok(Success::OK)
        }
    });

    let h = handle.clone();
    registry.handle(PROJECT_PUNCH_PLAY, move |_: Value| {
        let h = h.clone();
        async move {
            let pp = h.project_punch();
            let card = pp.card_for_play().await?;
            pp.set_running(true);
            let closed = pp.clone();
            match h.0.setup.dolphin.launch_project_punch(card, Box::new(move || closed.set_running(false))).await {
                Ok(answer) => Ok(answer),
                Err(err) => {
                    pp.set_running(false);
                    Err(err)
                }
            }
        }
    });

    handle
}
