//! update_watch.ts. A running EmissaryRecomp's update, as its game hears of it
//! (docs/design/brawl-recompiled.md §16). mm tells a recomp older than the latest release so as
//! soon as it reads the release (`emissary-update`); the game shows "Update Available" and writes it
//! into game-status.json (`emissaryUpdate: {version, requested}`). While the recomp runs, this reads
//! that file:
//! - a version not seen before: GitHub is asked again at once (the launcher's own check runs every
//!   30 minutes), and with "Update automatically" on, the release downloads beside the game
//!   (staged; it applies when the game closes, or at the next Play);
//! - Update Now (`requested`, a time): the release is downloaded if it isn't yet, the game is closed
//!   once it is idle (never in a match, a search or a set) and Play starts the new one.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex};

use futures::future::{BoxFuture, FutureExt, Shared};
use ppo_dolphin_base::room_handoff::GameStatus;
use regex::Regex;
use serde_json::Value;

use crate::types::EmissaryState;

/// How often game-status.json is read while the recomp runs.
pub const UPDATE_WATCH_MS: f64 = 2000.0;
/// An Update Now older than this when first read (the launcher started after it) is not acted on.
pub const REQUEST_MAX_AGE_MS: f64 = 2.0 * 60.0 * 1000.0;
/// How long Update Now waits for the game to be idle, and for GitHub to list the release.
pub const UPDATE_NOW_WAIT_MS: f64 = 10.0 * 60.0 * 1000.0;
const RETRY_MS: f64 = 5000.0;

/// What the watch is given (`UpdateWatchDeps`). An `Err` is the TypeScript's promise rejecting, with
/// the error's `message`.
pub trait UpdateWatchDeps: Send + Sync {
    fn running(&self) -> bool;
    fn status(&self) -> BoxFuture<'static, Option<GameStatus>>;
    fn state(&self, refresh: bool) -> BoxFuture<'static, Result<EmissaryState, String>>;
    /// Downloads the latest release (staged while the game runs).
    fn install(&self) -> BoxFuture<'static, Result<EmissaryState, String>>;
    fn auto_update(&self) -> bool;
    /// Closes the game when it is idle and a release is staged; true once it is closed.
    fn close_for_update(&self) -> BoxFuture<'static, Result<bool, String>>;
    /// Play again (the renderer's Play, so its progress and fallbacks show).
    fn relaunch(&self);
    fn log(&self, message: &str);
    /// `Date.now()` by default.
    fn now(&self) -> f64 {
        ppo_common::js::date_now()
    }
    /// A timer of `ms` by default.
    fn sleep(&self, ms: f64) -> BoxFuture<'static, ()> {
        Box::pin(tokio::time::sleep(ppo_common::js::timeout_duration(ms)))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmissaryUpdate {
    pub version: String,
    pub requested: Option<String>,
}

/// game-status.json's `emissaryUpdate`, when it is well formed.
pub fn read_emissary_update(status: Option<&GameStatus>) -> Option<EmissaryUpdate> {
    let u = status?.0.get("emissaryUpdate")?;
    let version = u.get("version").and_then(Value::as_str)?;
    // (A value that is not an object has no `version`: `u.version` is undefined.)
    static VERSION: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    if !VERSION.get_or_init(|| Regex::new(r"^v[0-9.]+$").unwrap()).is_match(version) {
        return None;
    }
    Some(EmissaryUpdate { version: version.to_owned(), requested: u.get("requested").and_then(Value::as_str).map(str::to_owned) })
}

#[derive(Default)]
struct Seen {
    version: Option<String>,
    request: Option<String>,
    first: bool,
    updating: Option<Shared<BoxFuture<'static, ()>>>,
}

pub struct EmissaryUpdateWatch {
    deps: Arc<dyn UpdateWatchDeps>,
    seen: Arc<Mutex<Seen>>,
}

impl EmissaryUpdateWatch {
    pub fn new(deps: Arc<dyn UpdateWatchDeps>) -> Self {
        EmissaryUpdateWatch { deps, seen: Arc::new(Mutex::new(Seen { first: true, ..Seen::default() })) }
    }

    /// One read of game-status.json (every UPDATE_WATCH_MS).
    pub async fn tick(&self) {
        if !self.deps.running() {
            // The next game starts afresh: its request, if any, is new.
            let mut seen = self.seen.lock().unwrap();
            seen.first = true;
            seen.request = None;
            return;
        }
        let update = read_emissary_update(self.deps.status().await.as_ref());
        let first = {
            let mut seen = self.seen.lock().unwrap();
            std::mem::replace(&mut seen.first, false)
        };
        let Some(update) = update else {
            return;
        };
        let new_version = {
            let mut seen = self.seen.lock().unwrap();
            let new = seen.version.as_deref() != Some(&update.version);
            if new {
                seen.version = Some(update.version.clone());
            }
            new
        };
        if new_version {
            self.on_new_version(&update.version).await;
        }
        let Some(requested) = update.requested.clone() else {
            return;
        };
        if requested.is_empty() {
            // (`update.requested &&`: an empty text is false.)
            return;
        }
        let mut seen = self.seen.lock().unwrap();
        if seen.request.as_deref() == Some(&requested) {
            return;
        }
        seen.request = Some(requested.clone());
        let at = ppo_common::js_date::date_parse(&requested, &ppo_common::js_date::local_zone());
        if first && (!at.is_finite() || self.deps.now() - at > REQUEST_MAX_AGE_MS) {
            drop(seen);
            self.deps.log(&format!("EmissaryRecomp: an old Update Now ({requested}) left alone"));
            return;
        }
        if seen.updating.is_none() {
            let deps = self.deps.clone();
            let state = self.seen.clone();
            let version = update.version.clone();
            let task = tokio::spawn(async move {
                update_now(&*deps, &version).await;
                state.lock().unwrap().updating = None;
            });
            let done: BoxFuture<'static, ()> = Box::pin(task.map(|_| ()));
            seen.updating = Some(done.shared());
        }
    }

    /// Resolves when the Update Now that runs (if any) is done; for tests.
    pub async fn idle(&self) {
        let updating = self.seen.lock().unwrap().updating.clone();
        if let Some(updating) = updating {
            updating.await;
        }
    }

    async fn on_new_version(&self, version: &str) {
        let state = self.deps.state(true).await.ok();
        self.deps.log(&format!(
            "EmissaryRecomp: the server says {version} is out (installed {}, GitHub's latest {})",
            state.as_ref().and_then(|s| s.installed.as_ref()).map_or("?", |i| i.version.as_str()),
            state.as_ref().and_then(|s| s.latest.as_ref()).map_or("unknown", |l| l.version.as_str()),
        ));
        if let Some(state) = state {
            if self.deps.auto_update() && state.installed.is_some() && !state.up_to_date && state.job.is_none() && state.staged.is_none() {
                if let Err(err) = self.deps.install().await {
                    self.deps.log(&format!("EmissaryRecomp auto-update: {err}"));
                }
            }
        }
    }
}

async fn update_now(deps: &dyn UpdateWatchDeps, version: &str) {
    deps.log(&format!("EmissaryRecomp: Update Now to {version}"));
    let deadline = deps.now() + UPDATE_NOW_WAIT_MS;
    // The release: GitHub's answer can trail the server's by a minute (its cache).
    loop {
        if !deps.running() {
            return;
        }
        let state = deps.state(true).await.ok();
        if state.as_ref().is_some_and(|s| s.staged.as_deref().is_some_and(|v| !v.is_empty())) {
            break;
        }
        // Not downloading already (the auto-update's download is waited for).
        if let Some(state) = &state {
            if state.installed.is_some() && !state.up_to_date && state.job.is_none() {
                match deps.install().await {
                    Ok(after) if after.staged.as_deref().is_some_and(|v| !v.is_empty()) => break,
                    Ok(_) => {}
                    Err(err) => deps.log(&format!("EmissaryRecomp: Update Now's download failed: {err}")),
                }
            }
        }
        if deps.now() >= deadline {
            deps.log(&format!("EmissaryRecomp: Update Now gave up: {version} is not downloaded"));
            return;
        }
        deps.sleep(RETRY_MS).await;
    }
    // Downloaded: close the game when it is idle, then Play starts the new one.
    loop {
        if !deps.running() {
            // The player closed it: the staged release applies; nothing to start.
            return;
        }
        match deps.close_for_update().await {
            Ok(true) => {
                deps.log("EmissaryRecomp: closed for Update Now, starting the new version");
                deps.relaunch();
                return;
            }
            Ok(false) => {}
            // (A rejection ends the Update Now: the original's promise rejects, unhandled.)
            Err(_) => return,
        }
        if deps.now() >= deadline {
            deps.log("EmissaryRecomp: Update Now gave up: the game stayed busy");
            return;
        }
        deps.sleep(RETRY_MS).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{EmissaryGameFiles, EmissaryInstalled, EmissaryRelease, EmissaryStatus};
    use serde_json::json;

    fn now0() -> f64 {
        ppo_common::js_date::date_parse("2026-11-26T12:00:00Z", &ppo_common::js_date::local_zone())
    }

    fn iso(ms: f64) -> String {
        ppo_common::js_date::to_iso_string(ms).unwrap()
    }

    fn game_status(update: Option<Value>) -> GameStatus {
        let mut v = json!({ "version": 1, "state": "idle", "updatedAt": iso(now0()) });
        if let Some(u) = update {
            v["emissaryUpdate"] = u;
        }
        GameStatus(v.as_object().unwrap().clone())
    }

    fn state() -> EmissaryState {
        EmissaryState {
            status: EmissaryStatus::Running,
            folder: String::new(),
            supported: true,
            installed: Some(EmissaryInstalled {
                version: "v0.7.1".into(),
                program_bytes: 1.0,
                installed_at: String::new(),
                plays_online: true,
                brawl_online: None,
                switches_games: false,
            }),
            game_files: Some(EmissaryGameFiles { bytes: 1.0 }),
            game_files_current: true,
            disc_ready: true,
            latest: None,
            latest_error: None,
            up_to_date: true,
            download_bytes: 0.0,
            disk_bytes: 0.0,
            staged: None,
            job: None,
            running: true,
            error: None,
            interpolates: false,
        }
    }

    fn latest(version: &str) -> Option<EmissaryRelease> {
        Some(EmissaryRelease {
            version: version.into(),
            asset_name: String::new(),
            url: String::new(),
            size: 1.0,
            sha256: None,
            old_cpu: None,
            manifest_url: None,
            manifest: None,
        })
    }

    fn outdated(version: &str) -> EmissaryState {
        EmissaryState { latest: latest(version), up_to_date: false, ..state() }
    }

    type StateAt = Box<dyn Fn(usize, &Rig) -> Option<EmissaryState> + Send + Sync>;

    struct RigState {
        t: f64,
        calls: Vec<String>,
        status: Option<GameStatus>,
        current: EmissaryState,
        running: bool,
        close_tries: usize,
    }

    struct Rig {
        s: Mutex<RigState>,
        auto: bool,
        idle_after: usize,
        state_at: Option<StateAt>,
    }

    struct Deps(Arc<Rig>);

    impl UpdateWatchDeps for Deps {
        fn running(&self) -> bool {
            self.0.s.lock().unwrap().running
        }
        fn status(&self) -> BoxFuture<'static, Option<GameStatus>> {
            let s = self.0.s.lock().unwrap().status.clone();
            Box::pin(async move { s })
        }
        fn state(&self, refresh: bool) -> BoxFuture<'static, Result<EmissaryState, String>> {
            let n = {
                let mut s = self.0.s.lock().unwrap();
                s.calls.push(format!("state {refresh}"));
                s.calls.iter().filter(|c| c.starts_with("state")).count()
            };
            if let Some(at) = self.0.state_at.as_ref().and_then(|f| f(n, &self.0)) {
                self.0.s.lock().unwrap().current = at;
            }
            let current = self.0.s.lock().unwrap().current.clone();
            Box::pin(async move { Ok(current) })
        }
        fn install(&self) -> BoxFuture<'static, Result<EmissaryState, String>> {
            let mut s = self.0.s.lock().unwrap();
            s.calls.push("install".into());
            let staged = s.current.latest.as_ref().map(|l| l.version.clone());
            s.current = EmissaryState { staged, up_to_date: true, ..s.current.clone() };
            let current = s.current.clone();
            Box::pin(async move { Ok(current) })
        }
        fn auto_update(&self) -> bool {
            self.0.auto
        }
        fn close_for_update(&self) -> BoxFuture<'static, Result<bool, String>> {
            let mut s = self.0.s.lock().unwrap();
            s.close_tries += 1;
            s.calls.push("close".into());
            let closed = s.close_tries > self.0.idle_after;
            if closed {
                s.running = false;
            }
            Box::pin(async move { Ok(closed) })
        }
        fn relaunch(&self) {
            self.0.s.lock().unwrap().calls.push("relaunch".into());
        }
        fn log(&self, _message: &str) {}
        fn now(&self) -> f64 {
            self.0.s.lock().unwrap().t
        }
        fn sleep(&self, ms: f64) -> BoxFuture<'static, ()> {
            self.0.s.lock().unwrap().t += ms;
            Box::pin(async {})
        }
    }

    fn rig(auto: bool, idle_after: usize, state_at: Option<StateAt>) -> (EmissaryUpdateWatch, Arc<Rig>) {
        let r = Arc::new(Rig {
            s: Mutex::new(RigState { t: now0(), calls: Vec::new(), status: Some(game_status(None)), current: state(), running: true, close_tries: 0 }),
            auto,
            idle_after,
            state_at,
        });
        (EmissaryUpdateWatch::new(Arc::new(Deps(r.clone()))), r)
    }

    impl Rig {
        fn calls(&self) -> Vec<String> {
            self.s.lock().unwrap().calls.clone()
        }
        fn set_status(&self, s: GameStatus) {
            self.s.lock().unwrap().status = Some(s);
        }
        fn set_state(&self, s: EmissaryState) {
            self.s.lock().unwrap().current = s;
        }
    }

    #[test]
    fn takes_a_version_and_the_time_update_now_was_pressed() {
        assert_eq!(
            read_emissary_update(Some(&game_status(Some(json!({ "version": "v0.7.2", "requested": null }))))),
            Some(EmissaryUpdate { version: "v0.7.2".into(), requested: None })
        );
        assert_eq!(
            read_emissary_update(Some(&game_status(Some(json!({ "version": "v0.7.2", "requested": "2026-11-26T12:00:00Z" }))))).unwrap().requested.as_deref(),
            Some("2026-11-26T12:00:00Z")
        );
        assert_eq!(read_emissary_update(Some(&game_status(None))), None);
        assert_eq!(read_emissary_update(Some(&game_status(Some(json!({ "version": "0.7.2" }))))), None);
        assert_eq!(read_emissary_update(Some(&game_status(Some(json!({ "version": "v0.7.2; rm" }))))), None);
        assert_eq!(read_emissary_update(None), None);
    }

    #[tokio::test]
    async fn looks_for_a_release_the_game_heard_of_at_once_and_downloads_it_when_it_updates_by_itself() {
        let (watch, r) = rig(true, 0, None);
        watch.tick().await;
        assert!(r.calls().is_empty());
        r.set_state(outdated("v0.7.2"));
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": null }))));
        watch.tick().await;
        assert_eq!(r.calls(), ["state true", "install"]);
        // Seen once: not again.
        watch.tick().await;
        assert_eq!(r.calls(), ["state true", "install"]);
    }

    #[tokio::test]
    async fn only_looks_without_update_automatically() {
        let (watch, r) = rig(false, 0, None);
        r.set_state(outdated("v0.7.2"));
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": null }))));
        watch.tick().await;
        assert_eq!(r.calls(), ["state true"]);
    }

    #[tokio::test]
    async fn update_now_downloads_closes_the_idle_game_and_plays_again() {
        let (watch, r) = rig(false, 2, None);
        r.set_state(outdated("v0.7.2"));
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": iso(now0()) }))));
        watch.tick().await;
        watch.idle().await;
        assert_eq!(r.calls(), ["state true", "state true", "install", "close", "close", "close", "relaunch"]);
    }

    #[tokio::test]
    async fn update_now_waits_for_github_to_list_the_release() {
        // GitHub's cache still says v0.7.1 for the first reads after the game's Update Now.
        let (watch, r) = rig(true, 0, Some(Box::new(|n, _| if n == 5 { Some(outdated("v0.7.2")) } else { None })));
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": iso(now0()) }))));
        watch.tick().await;
        watch.idle().await;
        let calls = r.calls();
        assert_eq!(calls.iter().filter(|c| *c == "state true").count(), 5);
        assert_eq!(calls.iter().filter(|c| *c == "install").count(), 1);
        assert_eq!(calls.last().unwrap(), "relaunch");
    }

    #[tokio::test]
    async fn gives_up_on_a_game_that_stays_busy_and_leaves_a_closed_one_closed() {
        let (watch, r) = rig(true, 1_000_000, None);
        r.set_state(EmissaryState { staged: Some("v0.7.2".into()), ..state() });
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": iso(now0()) }))));
        watch.tick().await;
        watch.idle().await;
        assert!(!r.calls().contains(&"relaunch".to_string()));
        assert!(r.calls().iter().filter(|c| *c == "close").count() > 10);

        // Closed by the player while it waited: the staged release applies; nothing starts.
        let (closed, c) = rig(
            true,
            1_000_000,
            Some(Box::new(|n, rig| {
                if n == 3 {
                    rig.s.lock().unwrap().running = false;
                }
                None
            })),
        );
        c.set_state(outdated("v0.7.2"));
        c.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": iso(now0()) }))));
        closed.tick().await;
        closed.idle().await;
        assert!(!c.calls().contains(&"relaunch".to_string()));
        assert_eq!(UPDATE_NOW_WAIT_MS, 10.0 * 60.0 * 1000.0);
    }

    #[tokio::test]
    async fn leaves_an_old_update_now_alone_when_the_launcher_starts_after_it() {
        let (watch, r) = rig(true, 0, None);
        r.set_state(EmissaryState { staged: Some("v0.7.2".into()), ..state() });
        r.set_status(game_status(Some(json!({ "version": "v0.7.2", "requested": iso(now0() - REQUEST_MAX_AGE_MS - 1000.0) }))));
        watch.tick().await;
        watch.idle().await;
        assert!(!r.calls().contains(&"close".to_string()));
    }
}
