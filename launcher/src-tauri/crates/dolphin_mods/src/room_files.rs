//! The launcher's hand-off with a Brawl Mods room (docs/design/brawl-mods.md §3): two files in
//! Dolphin's online folder (`<User>/Online/`), as for P+ rooms (room_handoff.ts):
//!
//! - `mods-request.json`, launcher -> Dolphin: `{version: 1, id, op, slot?, open?, public?,
//!   createdAt}`, written atomically; Dolphin reads and deletes it within half a second and answers
//!   in the status's `lastRequest`.
//! - `mods-room.json`, Dolphin -> launcher: the room as mm shows it and the session, on every
//!   change and at least every 5 s.
//!
//! The port of `mods/room_files.ts`.

use std::fs;

use chrono_tz::Tz;
use ppo_common::js_value::JsValue;
use ppo_common::node_error::NodeError;
use ppo_common::node_path::join;

use ppo_common::node_fs::rename_sync;
use crate::save_import::blocking;
use crate::types::ModRoomRequest;

pub const MODS_REQUEST_FILE: &str = "mods-request.json";
pub const MODS_STATUS_FILE: &str = "mods-room.json";
/// A status older than this is from a Dolphin that is gone.
pub const MODS_STATUS_FRESH_MS: f64 = 15_000.0;

/// The status Dolphin last wrote, or `None` (none, unreadable, or not version 1): the value as
/// `JSON.parse` gives it (`types::ModRoomStatus` reads its fields).
pub async fn read_mod_room_status(online_dir: &str) -> Option<JsValue> {
    let d = online_dir.to_owned();
    blocking(move || read_mod_room_status_sync(&d)).await
}

pub fn read_mod_room_status_sync(online_dir: &str) -> Option<JsValue> {
    let bytes = fs::read(join(&[online_dir, MODS_STATUS_FILE])).ok()?;
    let value = ppo_common::js_json::parse(&String::from_utf8_lossy(&bytes)).ok()?;
    let JsValue::Object(object) = &value else { return None };
    match object.get("version") {
        Some(JsValue::Number(n)) if *n == 1.0 => Some(value),
        _ => None,
    }
}

/// Whether a status is recent enough to show (Dolphin rewrites it at least every 5 s): its
/// `updatedAt`, read by `Date.parse` with local times in `tz` (`js_date::local_zone()`).
pub fn is_fresh_status(updated_at: &str, now: f64, tz: &Tz) -> bool {
    let at = ppo_common::js_date::date_parse(updated_at, tz);
    at.is_finite() && now - at < MODS_STATUS_FRESH_MS
}

/// The request's JSON text: `{ version: 1, id, ...request, createdAt }`.
pub fn request_body(id: &str, request: &ModRoomRequest, created_at: &str) -> String {
    let fields = serde_json::to_string(request).expect("a request is JSON");
    let inner = &fields[1..fields.len() - 1];
    format!(
        "{{\"version\":1,\"id\":{}{}{},\"createdAt\":{}}}",
        ppo_common::js::json_string(id),
        if inner.is_empty() { "" } else { "," },
        inner,
        ppo_common::js::json_string(created_at)
    )
}

/// Writes a request for the running Dolphin; returns its id (answered in the status).
pub async fn write_mod_room_request(online_dir: &str, request: ModRoomRequest) -> Result<String, NodeError> {
    let d = online_dir.to_owned();
    blocking(move || write_mod_room_request_sync(&d, &request)).await
}

pub fn write_mod_room_request_sync(online_dir: &str, request: &ModRoomRequest) -> Result<String, NodeError> {
    let id = uuid::Uuid::new_v4().to_string();
    let created_at = ppo_common::js_date::to_iso_string(ppo_common::js::date_now()).unwrap_or_default();
    let file = join(&[online_dir, MODS_REQUEST_FILE]);
    let tmp = format!("{file}.tmp");
    fs::write(&tmp, request_body(&id, request, &created_at)).map_err(|e| NodeError::from_io(&e, "open", &tmp))?;
    rename_sync(std::path::Path::new(&tmp), std::path::Path::new(&file))?;
    Ok(id)
}

/// Removes the hand-off files a previous Dolphin left (before a launch and after it closed).
pub async fn clear_mod_room_files(online_dir: &str) {
    let d = online_dir.to_owned();
    blocking(move || clear_mod_room_files_sync(&d)).await
}

pub fn clear_mod_room_files_sync(online_dir: &str) {
    for name in [MODS_REQUEST_FILE, MODS_STATUS_FILE] {
        let _ = ppo_common::node_fs::unlink_sync(std::path::Path::new(&join(&[online_dir, name])));
    }
}
