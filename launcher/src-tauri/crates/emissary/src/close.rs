//! close.ts. Closing a running EmissaryRecomp for the launcher (docs/design/brawl-recompiled.md §8.4):
//! for an Other Games room or Project Punch (they play in Dolphin), for an update downloaded while
//! it ran, and when the launcher quits in its Launch Project+ mode.
//!
//! Dolphin answers quit-if-idle.json from its main window, which stays open without a game; the
//! recomp has no window without its game, so "idle" is what its game says in game-status.json (the
//! Brawl Online core in it writes the same file as Dolphin's): `idle` is the menus, an idle online
//! character select or a room between games; a match, a search, a set (Ranked games 2 and 3 come
//! back to the character select of the same session, which stays `busy`) and single-player modes
//! are `busy`. A busy recomp is never closed.
//!
//! SPDX-License-Identifier: GPL-3.0-or-later

use futures::future::BoxFuture;
use ppo_dolphin_base::room_handoff::{read_game_status, StatusRead};
use serde_json::Value;

/// How long the recomp may take to leave its room, log out and exit after it was asked to close.
pub const EMISSARY_CLOSE_TIMEOUT_MS: f64 = 15_000.0;
/// How long it may take to exit once ended.
const KILL_TIMEOUT_MS: f64 = 5_000.0;
const POLL_MS: f64 = 100.0;

/// `{ idle: true } | { idle: false; why: string }`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum EmissaryIdle {
    Idle { idle: True },
    Busy { idle: False, why: String },
}

/// `true` in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct True;
/// `false` in JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct False;

impl serde::Serialize for True {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bool(true)
    }
}

impl serde::Serialize for False {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_bool(false)
    }
}

impl EmissaryIdle {
    pub fn idle() -> Self {
        EmissaryIdle::Idle { idle: True }
    }

    pub fn busy(why: impl Into<String>) -> Self {
        EmissaryIdle::Busy { idle: False, why: why.into() }
    }

    pub fn is_idle(&self) -> bool {
        matches!(self, EmissaryIdle::Idle { .. })
    }

    /// `why` of a busy answer.
    pub fn why(&self) -> Option<&str> {
        match self {
            EmissaryIdle::Busy { why, .. } => Some(why),
            EmissaryIdle::Idle { .. } => None,
        }
    }
}

/// `String(value)` of a JSON value as a template literal writes it.
fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.as_f64().map(ppo_common::js::number_to_string).unwrap_or_default(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(|v| if v.is_null() { String::new() } else { js_string(v) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
    }
}

/// Whether the recomp of process `pid` (its game) is idle: its game-status.json is fresh, its own
/// (the pid it writes) and says `idle`. Missing or stale (a game stuck, or not written yet): not idle.
/// `now`: `Date.now()`.
pub async fn emissary_idle(online_dir: &str, pid: Option<f64>, now: i64) -> EmissaryIdle {
    let read = read_game_status(online_dir, now).await;
    let StatusRead::Fresh { status } = &read else {
        return EmissaryIdle::busy(format!("its game-status.json is {}", read.kind()));
    };
    // (`status.pid != null && status.pid !== pid`: whatever the file holds there.)
    if let (Some(pid), Some(theirs)) = (pid, status.0.get("pid").filter(|v| !v.is_null())) {
        if theirs.as_f64() != Some(pid) {
            return EmissaryIdle::busy(format!("its game-status.json is another game's (pid {})", js_string(theirs)));
        }
    }
    if status.0.get("state").and_then(Value::as_str) != Some("idle") {
        let screen = status.0.get("screen").filter(|v| !v.is_null()).map_or_else(|| "?".to_owned(), js_string);
        return EmissaryIdle::busy(format!("its game is busy ({screen})"));
    }
    EmissaryIdle::idle()
}

/// Asks the program to close as its window's close button does (`opts.ask`).
pub type AskFn = Box<dyn Fn(u32) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

#[derive(Default)]
pub struct CloseOptions {
    /// Node's name of the system (`process.platform` by default).
    pub platform: Option<String>,
    pub timeout_ms: Option<f64>,
    pub kill_timeout_ms: Option<f64>,
    /// Asks the program to close as its window's close button does. Its `Err` is a rejection,
    /// logged as `String(err)` (`Error: <message>` for an Error).
    pub ask: Option<AskFn>,
    pub sleep: Option<Box<dyn Fn(f64) -> BoxFuture<'static, ()> + Send + Sync>>,
    pub now: Option<Box<dyn Fn() -> f64 + Send + Sync>>,
    pub log: Option<Box<dyn Fn(&str) + Send + Sync>>,
}

/// The default `ask` threw synchronously (off Windows, `process.kill(pid, "SIGTERM")` of a process
/// that is gone): closeEmissary rejects with it (see PORT_NOTES.md, "Looks wrong").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloseError(pub String);

/// Windows: `taskkill /PID <pid>` without /F (WM_CLOSE), its window hidden; resolves however it ends.
/// `execFile("taskkill", ["/PID", String(pid)], { windowsHide: true }, () => resolve())`, started as
/// Node starts it (node_exec: the name looked for as libuv looks, in the working folder and PATH).
pub async fn taskkill(pid: u32) {
    let options = ppo_common::node_exec::ExecFileOptions { windows_hide: true, ..Default::default() };
    let _ = ppo_common::node_exec::exec_file_node("taskkill", &["/PID".to_owned(), pid.to_string()], &options).await;
}

/// Off Windows: `process.kill(pid, "SIGTERM")`, which SDL turns into the same quit event.
#[cfg(unix)]
fn sigterm(pid: u32) -> Result<(), String> {
    // SAFETY: kill(2) with a pid and a signal number.
    let rc = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    if rc == 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        Err(format!("kill {}", ppo_common::node_error::code_of(&err)))
    }
}

#[cfg(not(unix))]
fn sigterm(_pid: u32) -> Result<(), String> {
    Err("kill ENOSYS".into())
}

/// Asks the program to close as its window's close button does (Windows: WM_CLOSE through
/// `taskkill` without /F; elsewhere SIGTERM, which SDL turns into the same quit event), so the core
/// leaves its room and logs out; ends it (`kill`) when it is still running after the timeout.
/// Resolves to true once it has exited.
pub async fn close_emissary(
    pid: Option<u32>,
    is_open: &(dyn Fn() -> bool + Send + Sync),
    kill: &(dyn Fn() + Send + Sync),
    opts: CloseOptions,
) -> Result<bool, CloseError> {
    if !is_open() {
        return Ok(true);
    }
    let platform = opts.platform.clone().unwrap_or_else(|| ppo_core::Platform::current().node_name().to_owned());
    let log = |message: &str| {
        if let Some(log) = &opts.log {
            log(message);
        }
    };
    let now = || match &opts.now {
        Some(now) => now(),
        None => ppo_common::js::date_now(),
    };
    let sleep = |ms: f64| -> BoxFuture<'static, ()> {
        match &opts.sleep {
            Some(sleep) => sleep(ms),
            None => Box::pin(tokio::time::sleep(ppo_common::js::timeout_duration(ms))),
        }
    };
    let wait_closed = |ms: f64| {
        let deadline = now() + ms;
        let sleep = &sleep;
        let now = &now;
        async move {
            while is_open() && now() < deadline {
                sleep(POLL_MS).await;
            }
            !is_open()
        }
    };
    if let Some(pid) = pid {
        let asked = match &opts.ask {
            Some(ask) => ask(pid).await,
            None if platform == "win32" => {
                taskkill(pid).await;
                Ok(())
            }
            None => {
                // `Promise.resolve(void process.kill(p, "SIGTERM"))`: a throw here is not caught by `.catch`.
                sigterm(pid).map_err(CloseError)?;
                Ok(())
            }
        };
        if let Err(err) = asked {
            log(&format!("EmissaryRecomp: could not ask it to close ({err})"));
        }
        if wait_closed(opts.timeout_ms.unwrap_or(EMISSARY_CLOSE_TIMEOUT_MS)).await {
            log("EmissaryRecomp closed");
            return Ok(true);
        }
        log("EmissaryRecomp did not close when asked: ending it");
    }
    kill();
    let closed = wait_closed(opts.kill_timeout_ms.unwrap_or(KILL_TIMEOUT_MS)).await;
    log(if closed { "EmissaryRecomp ended" } else { "EmissaryRecomp is still running after it was ended" });
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ppo_dolphin_base::room_handoff::GAME_STATUS_FILE;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    mod emissary_idle {
        use super::*;

        struct Dir(std::path::PathBuf);
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        fn dir(name: &str) -> Dir {
            let d = crate::test_support::scratch(&format!("close-{name}"));
            Dir(d)
        }

        fn now() -> i64 {
            ppo_common::js::date_now() as i64
        }

        fn iso(ms: i64) -> String {
            ppo_common::js_date::to_iso_string(ms as f64).unwrap()
        }

        fn status(dir: &Dir, s: Value) {
            let mut v = json!({ "version": 1, "updatedAt": iso(now()), "pid": 42 });
            for (k, x) in s.as_object().unwrap() {
                v[k] = x.clone();
            }
            std::fs::write(dir.0.join(GAME_STATUS_FILE), serde_json::to_string(&v).unwrap()).unwrap();
        }

        #[tokio::test]
        async fn is_idle_in_the_menus_an_online_character_select_or_a_room_between_games() {
            let d = dir("idle");
            for screen in ["menus", "online-css", "room", "other"] {
                status(&d, json!({ "state": "idle", "screen": screen }));
                assert_eq!(emissary_idle(d.0.to_str().unwrap(), Some(42.0), now()).await, EmissaryIdle::idle());
            }
        }

        #[tokio::test]
        async fn is_busy_in_a_match_a_search_a_sets_session_or_single_player() {
            let d = dir("busy");
            for screen in ["match", "searching", "online-css", "single-player"] {
                status(&d, json!({ "state": "busy", "screen": screen }));
                assert_eq!(
                    emissary_idle(d.0.to_str().unwrap(), Some(42.0), now()).await,
                    EmissaryIdle::busy(format!("its game is busy ({screen})"))
                );
            }
        }

        #[tokio::test]
        async fn is_not_idle_without_a_fresh_status_of_its_own() {
            let d = dir("own");
            let at = d.0.to_str().unwrap();
            assert!(!emissary_idle(at, Some(42.0), now()).await.is_idle());
            status(&d, json!({ "state": "idle", "screen": "menus", "pid": 7 }));
            let got = emissary_idle(at, Some(42.0), now()).await;
            assert!(!got.is_idle() && got.why().unwrap().contains("pid 7"), "{got:?}");
            status(&d, json!({ "state": "idle", "screen": "menus", "updatedAt": iso(now() - 60_000) }));
            let got = emissary_idle(at, Some(42.0), now()).await;
            assert!(!got.is_idle() && got.why().unwrap().contains("stale"), "{got:?}");
        }
    }

    mod close_emissary {
        use super::*;

        /// The test's clock: `sleep` moves it on, `now` reads it.
        fn opts(t: &Arc<AtomicU64>) -> CloseOptions {
            let (a, b) = (t.clone(), t.clone());
            CloseOptions {
                sleep: Some(Box::new(move |ms| {
                    a.fetch_add(ms as u64, Ordering::SeqCst);
                    Box::pin(async {})
                })),
                now: Some(Box::new(move || b.load(Ordering::SeqCst) as f64)),
                platform: Some("win32".into()),
                ..CloseOptions::default()
            }
        }

        #[tokio::test]
        async fn asks_it_to_close_and_waits_for_it() {
            let t = Arc::new(AtomicU64::new(0));
            let open = Arc::new(AtomicBool::new(true));
            let asked = Arc::new(Mutex::new(Vec::new()));
            let killed = AtomicBool::new(false);
            let (o, a) = (open.clone(), asked.clone());
            let closed = close_emissary(
                Some(9),
                &|| open.load(Ordering::SeqCst),
                &|| killed.store(true, Ordering::SeqCst),
                CloseOptions {
                    ask: Some(Box::new(move |pid| {
                        a.lock().unwrap().push(pid);
                        let o = o.clone();
                        // setTimeout(() => (open = false), 0)
                        tokio::spawn(async move { o.store(false, Ordering::SeqCst) });
                        Box::pin(async { Ok(()) })
                    })),
                    sleep: Some(Box::new(|_| Box::pin(tokio::time::sleep(std::time::Duration::from_millis(1))))),
                    ..opts(&t)
                },
            )
            .await;
            assert_eq!(closed, Ok(true));
            assert_eq!(*asked.lock().unwrap(), [9]);
            assert!(!killed.load(Ordering::SeqCst));
        }

        #[tokio::test]
        async fn ends_it_when_it_doesnt_close_in_time() {
            let t = Arc::new(AtomicU64::new(0));
            let open = AtomicBool::new(true);
            let killed = AtomicBool::new(false);
            let closed = close_emissary(
                Some(9),
                &|| open.load(Ordering::SeqCst),
                &|| {
                    killed.store(true, Ordering::SeqCst);
                    open.store(false, Ordering::SeqCst);
                },
                CloseOptions { ask: Some(Box::new(|_| Box::pin(async { Ok(()) }))), timeout_ms: Some(1000.0), ..opts(&t) },
            )
            .await;
            assert_eq!(closed, Ok(true));
            assert!(killed.load(Ordering::SeqCst));
            assert!(t.load(Ordering::SeqCst) >= 1000);
        }

        #[tokio::test]
        async fn does_nothing_when_it_is_not_open() {
            let t = Arc::new(AtomicU64::new(0));
            assert_eq!(close_emissary(Some(9), &|| false, &|| (), opts(&t)).await, Ok(true));
        }
    }
}
