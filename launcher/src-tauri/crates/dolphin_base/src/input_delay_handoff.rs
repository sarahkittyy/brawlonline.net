//! launcher/src/dolphin/input_delay_handoff.ts
//!
//! The Input Delay setting, changed while the game runs (docs/rooms-protocol.md §5).
//!
//! `input-delay.json`, launcher -> game, in Dolphin's online folder (`<User>/Online/`, next to
//! `join-room.json`): `{version, id, inputDelay, offlineDelay, createdAt}`, `inputDelay` a profile (0
//! Normal, -1 Aggressive, -2 Smooth; common/input_delay.ts), 1-9 frames or -3 for 0 frames;
//! `offlineDelay` the offline input delay's frames (0-9, `offlineDelayFrames`). Either may be left
//! out (a Dolphin from before `offlineDelay` ignores a file without `inputDelay`). The game reads
//! it within half a second, deletes it, keeps the setting (its Dolphin.ini, which the launcher
//! writes too) and plays a running game with it from its next frame: a P+ game
//! or an Other Games room alike. `game-status.json` then says `inputDelay: {setting, current,
//! request}` (`current`: the running game's delay, null without one; `request`: this file's `id`).
//!
//! A Dolphin that has not booted a game yet (Configure) reads it at its first boot, where the
//! setting is already in Dolphin.ini; the launcher removes it before each start.

use crate::error::{DolphinError, DolphinResult};
use crate::from_others::INPUT_DELAY_ZERO_FRAMES;
use crate::js::{is_integer, json_stringify_pretty, number_to_string, to_iso_string, JsNumber};
use crate::node_path;
use serde::{Deserialize, Serialize};

pub const INPUT_DELAY_REQUEST_FILE: &str = "input-delay.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDelayRequest {
    pub version: u32,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_delay: Option<JsNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offline_delay: Option<JsNumber>,
    pub created_at: String,
}

/// What changed: the online setting, the offline delay's frames, or both.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct InputDelayChange {
    pub input_delay: Option<f64>,
    pub offline_delay: Option<f64>,
}

pub fn input_delay_request_path(online_dir: &str) -> String {
    node_path::join(&[online_dir, INPUT_DELAY_REQUEST_FILE])
}

/// Writes `input-delay.json` atomically (a reader never sees half a file); a newer one replaces it.
/// `now`: milliseconds (`Date.now()`).
pub async fn write_input_delay_request(online_dir: &str, change: InputDelayChange, now: i64) -> DolphinResult<InputDelayRequest> {
    let InputDelayChange { input_delay, offline_delay } = change;
    if input_delay.is_none() && offline_delay.is_none() {
        return Err(DolphinError::new("No input delay to send"));
    }
    if let Some(input_delay) = input_delay {
        if !is_integer(input_delay) || input_delay < INPUT_DELAY_ZERO_FRAMES as f64 || input_delay > 9.0 {
            return Err(DolphinError::new(format!("Not an input delay: {}", number_to_string(input_delay))));
        }
    }
    if let Some(offline_delay) = offline_delay {
        if !is_integer(offline_delay) || !(0.0..=9.0).contains(&offline_delay) {
            return Err(DolphinError::new(format!("Not an offline input delay: {}", number_to_string(offline_delay))));
        }
    }
    let req = InputDelayRequest {
        version: 1,
        id: uuid::Uuid::new_v4().to_string(),
        input_delay: input_delay.map(JsNumber),
        offline_delay: offline_delay.map(JsNumber),
        created_at: to_iso_string(now),
    };
    let file = input_delay_request_path(online_dir);
    let tmp = format!("{file}.{}.tmp", req.id);
    tokio::fs::write(&tmp, json_stringify_pretty(&req, 2)).await.map_err(|e| DolphinError::fs(&e, "open", &tmp))?;
    tokio::fs::rename(&tmp, &file).await.map_err(|e| DolphinError::fs_dest(&e, "rename", &tmp, &file))?;
    Ok(req)
}

/// Removes `input-delay.json` (one the game never took).
pub async fn clear_input_delay_request(online_dir: &str) {
    let _ = tokio::fs::remove_file(input_delay_request_path(online_dir)).await;
}
