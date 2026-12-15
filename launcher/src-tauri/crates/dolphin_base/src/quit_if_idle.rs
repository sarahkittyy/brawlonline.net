//! launcher/src/dolphin/quit_if_idle.ts
//!
//! Asks the open netplay Dolphin whether it has a game, and to close if it has none (its game was
//! stopped and only its main window is left, or Configure's): `quit-if-idle.json` in its online
//! folder, which its main window reads 4 times a second. It answers in `quit-if-idle-answer.json`,
//! `{version, id, result}`: `closing` (no game: it closes, as when its window is closed) or
//! `in-game` (a game is running or booting: it stays, and the launcher hands the click to the game).
//!
//! game-status.json cannot tell: the rooms thread keeps writing it, with the last screen the game
//! showed, until Dolphin exits, so a Dolphin whose game was stopped looks like one in the menus
//! (2026-10-18: it said "sending you there", and Dolphin had to be closed and the click made again).
//! Dolphins before the answer only delete the request (and close without a game), so for
//! them the wait runs out while a game runs.
//!
//! `force` (the launcher is quitting in its Launch Project+ mode, closeNetplayForQuit) asks a Dolphin
//! in a game to close too: it stops the game, as when its window is closed, and answers `closing`.
//! A Dolphin before `force` answers `in-game` as before.

use crate::error::{DolphinError, DolphinResult};
use crate::js::{json_stringify, to_iso_string};
use crate::node_path;
use crate::room_handoff::{default_now, default_sleep, NowFn, SleepFn};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

pub const QUIT_IF_IDLE_FILE: &str = "quit-if-idle.json";
pub const QUIT_IF_IDLE_ANSWER_FILE: &str = "quit-if-idle-answer.json";
/// How long a Dolphin that has answered nothing may take to close (or a game to keep it open).
pub const ANSWER_TIMEOUT_MS: i64 = 4_000;
/// How long a Dolphin that answered `closing` may take to exit (it leaves its room, logs out).
pub const CLOSING_TIMEOUT_MS: i64 = 15_000;
const POLL_MS: u64 = 100;

/// `quit-if-idle-answer.json`: `result` is "closing" or "in-game".
#[derive(Debug, Clone, PartialEq)]
pub struct QuitIfIdleAnswer {
    pub version: Option<f64>,
    pub id: Option<String>,
    pub result: String,
}

#[derive(Clone, Default)]
pub struct QuitIfIdleOptions {
    /// Close even with a game.
    pub force: Option<bool>,
    pub answer_timeout_ms: Option<i64>,
    pub closing_timeout_ms: Option<i64>,
    pub poll_ms: Option<u64>,
    pub sleep: Option<SleepFn>,
    pub now: Option<NowFn>,
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    version: u32,
    id: &'a str,
    created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    force: Option<bool>,
}

async fn read_answer(online_dir: &str) -> Option<QuitIfIdleAnswer> {
    let bytes = tokio::fs::read(node_path::join(&[online_dir, QUIT_IF_IDLE_ANSWER_FILE])).await.ok()?;
    let answer: Value = serde_json::from_str(&String::from_utf8_lossy(&bytes)).ok()?;
    let result = answer.get("result")?.as_str()?;
    (result == "closing" || result == "in-game").then(|| QuitIfIdleAnswer {
        version: answer.get("version").and_then(Value::as_f64),
        id: answer.get("id").and_then(Value::as_str).map(str::to_string),
        result: result.to_string(),
    })
}

/// True when no Dolphin is open any more (it had no game and closed), false while one with a game
/// is open. `is_open` says whether the launcher's netplay Dolphin is still running.
pub async fn close_if_idle(
    online_dir: &str,
    is_open: &(dyn Fn() -> bool + Send + Sync),
    opts: QuitIfIdleOptions,
) -> DolphinResult<bool> {
    if !is_open() {
        return Ok(true);
    }
    let sleep = opts.sleep.clone().unwrap_or_else(default_sleep);
    let now = opts.now.clone().unwrap_or_else(default_now);
    let log = |message: &str| {
        if let Some(log) = &opts.log {
            log(message);
        }
    };
    let file = node_path::join(&[online_dir, QUIT_IF_IDLE_FILE]);
    let answer_file = node_path::join(&[online_dir, QUIT_IF_IDLE_ANSWER_FILE]);
    let id = uuid::Uuid::new_v4().to_string();
    let _ = ppo_common::node_fs::unlink_path(&answer_file).await;
    let tmp = format!("{file}.{id}.tmp");
    let request =
        Request { version: 1, id: &id, created_at: to_iso_string(now()), force: (opts.force == Some(true)).then_some(true) };
    tokio::fs::write(&tmp, json_stringify(&request)).await.map_err(|e| DolphinError::fs(&e, "open", &tmp))?;
    ppo_common::node_fs::rename(&tmp, &file).await.map_err(DolphinError::from)?;
    let mut deadline = now() + opts.answer_timeout_ms.unwrap_or(ANSWER_TIMEOUT_MS);
    let mut answered = false;
    let mut in_game = false;
    while is_open() && now() < deadline {
        sleep(opts.poll_ms.unwrap_or(POLL_MS)).await;
        if answered || !is_open() {
            continue;
        }
        let Some(answer) = read_answer(online_dir).await else {
            continue;
        };
        if answer.id.as_deref() != Some(id.as_str()) {
            continue;
        }
        if answer.result == "in-game" {
            log("The open Dolphin is in a game");
            in_game = true;
            break;
        }
        // Closing: leaving a room and logging out can take longer than an answer.
        answered = true;
        deadline = now() + opts.closing_timeout_ms.unwrap_or(CLOSING_TIMEOUT_MS);
    }
    // (The TypeScript's `finally`.)
    let _ = ppo_common::node_fs::unlink_path(&file).await;
    let _ = ppo_common::node_fs::unlink_path(&answer_file).await;
    if in_game {
        return Ok(false);
    }
    let closed = !is_open();
    log(if closed {
        "The open Dolphin had no game and closed"
    } else if answered {
        "The open Dolphin said it would close but is still open"
    } else {
        "The open Dolphin did not answer and stayed open (a game, or an older build in one)"
    });
    Ok(closed)
}
