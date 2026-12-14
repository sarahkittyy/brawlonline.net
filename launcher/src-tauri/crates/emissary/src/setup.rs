//! emissary/setup.ts: Settings > Add-ons' card (the endpoints and the state event), the
//! auto-update and the update watch.
//!
//! What setup.ts took from the rest of the main process is taken as the calls it made of them:
//! the [`EmissaryDolphin`] and [`EmissarySettings`] traits and the `check_iso` closure, each with
//! the TypeScript call it stands for (PORT_NOTES.md "Needs from others"). `EmissarySettings` is
//! implemented for ppo-settings' `SettingsManager`.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use ppo_common::js_payload;
use ppo_core::Scope;
use ppo_dolphin_base::room_handoff::{read_game_status, GameStatus, StatusRead};
use ppo_ipc::{Events, IpcError, IpcResult, Registry, Success};
use serde_json::{json, Value};

use crate::emissary::{EmissaryOptions, EmissaryRecomp, EMISSARY_FOLDER};
use crate::fetch::local_releases_fetch;
use crate::host_cpu::host_missing_cpu_features_here;
use crate::ipc::*;
use crate::types::EmissaryState;
use crate::update_watch::{EmissaryUpdateWatch, UpdateWatchDeps, UPDATE_WATCH_MS};

/// `electronLog.scope("dolphin/emissary")`
const LOG: Scope = Scope::new("dolphin/emissary");

const AUTO_UPDATE_FIRST_MS: u64 = 60 * 1000;
/// How often the auto-update looks for a newer release while Play plays with EmissaryRecomp...
const AUTO_UPDATE_PLAYING_MS: f64 = 30.0 * 60.0 * 1000.0;
/// ...and otherwise (installed, Dolphin chosen).
const AUTO_UPDATE_EVERY_MS: f64 = 6.0 * 60.0 * 60.0 * 1000.0;

/// What the add-on calls of the Dolphin manager (`dolphinManager.<call>` in setup.ts).
pub trait EmissaryDolphin: Send + Sync {
    /// `dolphinManager.netplayFolder()`
    fn netplay_folder(&self) -> String;
    /// `dolphinManager.dolphinToolPath()`
    fn dolphin_tool_path(&self) -> String;
    /// `dolphinManager.isEmissaryRunning()`
    fn is_emissary_running(&self) -> bool;
    /// `dolphinManager.netplayOnlineDir()`
    fn netplay_online_dir(&self) -> String;
    /// `dolphinManager.closeEmissaryForUpdate()`: whether it closed; `Err`: `String(err)` of its rejection.
    fn close_emissary_for_update(&self) -> BoxFuture<'static, Result<bool, String>>;
}

/// What the add-on calls of the settings manager.
pub trait EmissarySettings: Send + Sync {
    /// `settingsManager.get().settings.isoPath`
    fn iso_path(&self) -> Option<String>;
    /// `settingsManager.get().settings.playProjectPlusWith === "emissary"`
    fn plays_with_emissary(&self) -> bool;
    /// `settingsManager.get().settings.emissaryAutoUpdate`
    fn emissary_auto_update(&self) -> bool;
    /// `settingsManager.onSettingChange("isoPath", listener)`: the listener lives as long as the app.
    fn on_iso_path_change(&self, listener: Box<dyn Fn() + Send + Sync>);
    /// `settingsManager.updateSetting("playProjectPlusWith", "dolphin")`, to its save's end.
    fn play_with_dolphin(&self) -> BoxFuture<'static, IpcResult<()>>;
}

impl EmissarySettings for ppo_settings::SettingsManager {
    fn iso_path(&self) -> Option<String> {
        self.get().settings.iso_path
    }

    fn plays_with_emissary(&self) -> bool {
        self.get().settings.play_project_plus_with == ppo_settings::types::PlayProjectPlusWith::Emissary
    }

    fn emissary_auto_update(&self) -> bool {
        self.get().settings.emissary_auto_update
    }

    fn on_iso_path_change(&self, listener: Box<dyn Fn() + Send + Sync>) {
        let _ = self.on_setting_change("isoPath", move |_, _| listener());
    }

    fn play_with_dolphin(&self) -> BoxFuture<'static, IpcResult<()>> {
        let saved = self.update_setting("playProjectPlusWith", "dolphin");
        Box::pin(async move { saved.await.map_err(|err| IpcError::new(err.to_string())) })
    }
}

/// What `setupEmissaryIpc` took, and what it read of Electron.
pub struct EmissarySetup {
    pub dolphin: Arc<dyn EmissaryDolphin>,
    pub settings: Arc<dyn EmissarySettings>,
    /// `checkIso(isoPath)`: whether the image is a valid NTSC-U Brawl (`=== IsoValidity.VALID`; a
    /// rejection is `false`, as the original's `.catch(() => UNVALIDATED)`).
    pub check_iso: Arc<dyn Fn(String) -> BoxFuture<'static, bool> + Send + Sync>,
    /// `test.active || !app.isPackaged`: `PPO_EMISSARY_RELEASES` and `PPO_EMISSARY_TAG` are read.
    pub testing: bool,
    /// `app.runningUnderARM64Translation`: the x64 launcher under Rosetta (the recomp runs natively).
    pub under_arm64_translation: bool,
}

/// `() => EmissaryRecomp`, what setup returns: the add-on of the netplay folder of the moment.
#[derive(Clone)]
pub struct EmissaryHandle(Arc<Shared>);

struct Shared {
    deps: EmissarySetup,
    events: Events,
    missing_cpu: Vec<String>,
    /// The netplay folder can move (Settings > Dolphin): one store per folder.
    store: Mutex<Option<EmissaryRecomp>>,
    /// The Settings disc's check (cached on disk by checkIso); the add-on's state reads it synchronously.
    disc_valid: AtomicBool,
}

impl EmissaryHandle {
    /// `emissary()`.
    pub fn emissary(&self) -> EmissaryRecomp {
        let s = &self.0;
        let root = ppo_common::node_path::join(&[&s.deps.dolphin.netplay_folder(), EMISSARY_FOLDER]);
        let mut store = s.store.lock().unwrap();
        if let Some(em) = store.as_ref().filter(|em| em.root() == root) {
            return em.clone();
        }
        let env = |name: &str| s.deps.testing.then(|| std::env::var(name).ok()).flatten().map(|v| ppo_common::js::trim(&v).to_owned()).filter(|v| !v.is_empty());
        // Releases from a folder instead of GitHub (`PPO_EMISSARY_RELEASES=<dir>`, `<dir>/<tag>/`
        // with the release's assets), to try installs and updates with local builds.
        let local_releases = env("PPO_EMISSARY_RELEASES");
        if let Some(dir) = &local_releases {
            LOG.warn(format!("EmissaryRecomp releases come from {dir} (PPO_EMISSARY_RELEASES)"));
        }
        let (settings, valid, recheck, dolphin, events) = (s.deps.settings.clone(), self.clone(), self.clone(), s.deps.dolphin.clone(), s.events.clone());
        let mut o = EmissaryOptions::new(root, Arc::new(move || settings.iso_path()), Arc::new(move || valid.0.disc_valid.load(Ordering::SeqCst)), Arc::new(move || dolphin.dolphin_tool_path()));
        // Apple silicon also when this launcher is the x64 build under Rosetta: the recomp runs natively.
        o.arch = Some(if s.deps.under_arm64_translation { "arm64".to_owned() } else { ppo_core::node_arch().to_owned() });
        o.missing_cpu = s.missing_cpu.clone();
        o.check_disc = Some(Arc::new(move || {
            let recheck = recheck.clone();
            Box::pin(async move { recheck.recheck_disc().await })
        }));
        // Installs an older release, to try updating (`PPO_EMISSARY_TAG=v0.6.0`).
        o.tag = env("PPO_EMISSARY_TAG");
        o.fetch = local_releases.as_deref().map(local_releases_fetch);
        // warn: main.log keeps warn and up in packaged builds; installs, updates and failures belong in bug reports.
        o.log = Some(Arc::new(|message| LOG.warn(message)));
        o.on_change = Some(Arc::new(move |state: EmissaryState| events.emit(EMISSARY_STATE_EVENT, state)));
        let em = EmissaryRecomp::new(o);
        *store = Some(em.clone());
        em
    }

    /// `recheckDisc()`.
    async fn recheck_disc(&self) {
        let s = &self.0;
        let valid = match s.deps.settings.iso_path().filter(|iso| !iso.is_empty()) {
            Some(iso) => (s.deps.check_iso)(iso).await,
            None => false,
        };
        s.disc_valid.store(valid, Ordering::SeqCst);
        let store = s.store.lock().unwrap().clone();
        if let Some(store) = store {
            s.events.emit(EMISSARY_STATE_EVENT, store.state(false).await);
        }
    }
}

/// The update watch's calls (setup.ts' `new EmissaryUpdateWatch({...})`).
struct WatchDeps(EmissaryHandle);

impl UpdateWatchDeps for WatchDeps {
    fn running(&self) -> bool {
        self.0 .0.deps.dolphin.is_emissary_running()
    }

    fn status(&self) -> BoxFuture<'static, Option<GameStatus>> {
        let dir = self.0 .0.deps.dolphin.netplay_online_dir();
        Box::pin(async move {
            match read_game_status(&dir, ppo_common::js::date_now() as i64).await {
                StatusRead::Missing => None,
                StatusRead::Stale { status } | StatusRead::Fresh { status } => Some(status),
            }
        })
    }

    fn state(&self, refresh: bool) -> BoxFuture<'static, Result<EmissaryState, String>> {
        let em = self.0.emissary();
        Box::pin(async move { Ok(em.state(refresh).await) })
    }

    fn install(&self) -> BoxFuture<'static, Result<EmissaryState, String>> {
        let em = self.0.emissary();
        Box::pin(async move { em.install().await.map_err(|err| err.to_js_string()) })
    }

    fn auto_update(&self) -> bool {
        self.0 .0.deps.settings.emissary_auto_update()
    }

    fn close_for_update(&self) -> BoxFuture<'static, Result<bool, String>> {
        self.0 .0.deps.dolphin.close_emissary_for_update()
    }

    fn relaunch(&self) {
        self.0 .0.events.emit(EMISSARY_RELAUNCH_EVENT, json!({}));
    }

    fn log(&self, message: &str) {
        LOG.warn(message);
    }
}

/// setup.ts. Its timers (the auto-update a minute after start and every 30 minutes, the update
/// watch every 2 s) run on the Tokio runtime it is called on, as long as the app.
pub fn setup(registry: &mut Registry, events: Events, deps: EmissarySetup) -> EmissaryHandle {
    // A Linux processor without AVX2 can't run the release (bug report #489): said once here, then the add-on says so.
    let missing_cpu = host_missing_cpu_features_here();
    let handle = EmissaryHandle(Arc::new(Shared { deps, events, missing_cpu, store: Mutex::new(None), disc_valid: AtomicBool::new(false) }));
    {
        let h = handle.clone();
        handle.0.deps.settings.on_iso_path_change(Box::new(move || {
            h.0.disc_valid.store(false, Ordering::SeqCst);
            let h = h.clone();
            tokio::spawn(async move { h.recheck_disc().await });
        }));
    }
    {
        let h = handle.clone();
        tokio::spawn(async move { h.recheck_disc().await });
    }
    if !handle.0.missing_cpu.is_empty() {
        LOG.warn(format!("EmissaryRecomp: this computer's processor lacks {}: Dolphin plays", handle.0.missing_cpu.join(", ")));
    }
    register(registry, &handle);

    // "Update automatically": a newer release downloads by itself (staged while the game is
    // open, emissary.rs; a room, Direct or queue click then starts it once the game is idle,
    // DolphinManager.closeEmissaryForUpdate). Only once installed; never the first download. Every
    // 30 minutes while Play plays with it, else every 6 hours. Play itself downloads a newer release
    // before it starts the game whatever this says (prepare_for_play).
    {
        let h = handle.clone();
        tokio::spawn(async move {
            let mut last_auto_update = 0.0;
            tokio::time::sleep(Duration::from_millis(AUTO_UPDATE_FIRST_MS)).await;
            loop {
                let h = h.clone();
                tick(&h, &mut last_auto_update).await;
                tokio::time::sleep(Duration::from_millis(AUTO_UPDATE_PLAYING_MS as u64)).await;
            }
        });
    }

    // The server's word while the game runs (update_watch.rs): a release the game heard of is looked
    // for at once (downloaded with "Update automatically"), and the game's Update Now closes it and
    // starts the new version. (One tick at a time: the original's `watching` skips a tick while one runs.)
    {
        let watch = EmissaryUpdateWatch::new(Arc::new(WatchDeps(handle.clone())));
        tokio::spawn(async move {
            let mut every = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_millis(UPDATE_WATCH_MS as u64), Duration::from_millis(UPDATE_WATCH_MS as u64));
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                every.tick().await;
                watch.tick().await;
            }
        });
    }
    handle
}

/// The auto-update, then the game files' tidying (setup.ts `tick`).
async fn tick(h: &EmissaryHandle, last_auto_update: &mut f64) {
    let run = async {
        auto_update(h, last_auto_update).await;
        // Game files extracted before the program read disc images (about 7 GB) go once it plays the
        // Settings disc in place (use_image_for_game; never while the game or a replay plays from them).
        let em = h.emissary();
        if !h.0.deps.dolphin.is_emissary_running() && em.state(false).await.installed.is_some() {
            em.use_image_for_game().await?;
        }
        Ok::<(), crate::error::EmissaryError>(())
    };
    if let Err(err) = run.await {
        LOG.warn(format!("EmissaryRecomp: {}", err.message()));
    }
}

async fn auto_update(h: &EmissaryHandle, last_auto_update: &mut f64) {
    let settings = &h.0.deps.settings;
    if !settings.emissary_auto_update() {
        return;
    }
    let every = if settings.plays_with_emissary() { AUTO_UPDATE_PLAYING_MS } else { AUTO_UPDATE_EVERY_MS };
    if ppo_common::js::date_now() - *last_auto_update < every - 1000.0 {
        return;
    }
    *last_auto_update = ppo_common::js::date_now();
    let em = h.emissary();
    let state = em.state(true).await;
    if let (Some(installed), false, None) = (&state.installed, state.up_to_date, &state.job) {
        LOG.info(format!(
            "EmissaryRecomp: updating {} to {}",
            installed.version,
            state.latest.as_ref().map_or("undefined", |l| l.version.as_str())
        ));
        if let Err(err) = em.install().await {
            LOG.warn(format!("EmissaryRecomp auto-update: {}", err.message()));
        }
    }
}

/// The four endpoints. Each takes its payload as the bridge sent it (`handle_wire`), any value, as
/// the original's handler had it (ppo_common::js_payload): getState destructures `refresh` (no
/// payload or null rejects with V8's TypeError before the add-on is made), and every endpoint
/// rejects with utils/ipc.ts's hash error for a BigInt in its payload after what it did.
fn register(registry: &mut Registry, handle: &EmissaryHandle) {
    let h = handle.clone();
    registry.handle_wire(EMISSARY_GET_STATE, move |raw: Value| {
        let h = h.clone();
        async move {
            let payload = js_payload::of(&raw);
            // `async ({ refresh })`, then emissary.ts' `state({ refresh = false })`, which reads its truthiness.
            let refresh = js_payload::truthy(&js_payload::destructure(&payload, "refresh")?);
            let state = h.emissary().state(refresh).await;
            js_payload::hashed(&payload, state)
        }
    });
    let h = handle.clone();
    registry.handle_wire(EMISSARY_INSTALL, move |raw: Value| {
        let h = h.clone();
        async move {
            let answer = match h.emissary().install().await {
                Ok(state) => json!({ "ok": true, "state": state }),
                Err(err) => json!({ "ok": false, "cancelled": err.is_cancelled(), "message": err.message() }),
            };
            js_payload::hashed(&js_payload::of(&raw), answer)
        }
    });
    let h = handle.clone();
    registry.handle_wire(EMISSARY_CANCEL, move |raw: Value| {
        let h = h.clone();
        async move {
            h.emissary().cancel();
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
    let h = handle.clone();
    registry.handle_wire(EMISSARY_REMOVE, move |raw: Value| {
        let h = h.clone();
        async move {
            let settings = h.0.deps.settings.clone();
            h.emissary().remove().await?;
            // Nothing left to play with: Play uses Dolphin again.
            if settings.plays_with_emissary() {
                settings.play_with_dolphin().await?;
            }
            js_payload::hashed(&js_payload::of(&raw), Success::OK)
        }
    });
}
