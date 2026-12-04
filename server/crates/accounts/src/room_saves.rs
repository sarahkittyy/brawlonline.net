//! The saves Other Games lobbies start from (`docs/design/room-lobby.md` decision 5,
//! `migrations/0053_room_saves.sql`; Sarah's board, 2026-12-04, bug report #461: "let's just go
//! back to sending the host's save on room start, with no warning", without collect.vff).
//!
//! - `PUT /v1/room-saves/{key}` (logged in), the pack as the body: a host's launcher, when it
//!   hosts a Brawl game. Stored once per key, after checking that the pack's SHA-256 is `key` and
//!   that its header is well formed, so nobody can put other bytes under a room's key. 201 when
//!   stored, 200 when the server already had it.
//! - `GET /v1/room-saves/{key}` (logged in): the pack, or 404.
//!
//! A pack (the launcher's `room_save.ts`): `BOSV`, a version byte (1), a file count (1 to
//! [`MAX_FILES`]), then per file a name length (1 to 12), the name (lowercase letters, digits,
//! `.`, `_`, `-`; never `collect.vff`) and its size (u32 LE), then the files' bytes one after
//! another, raw-deflated. The server never inflates it; the launcher inflates at most the sizes
//! the header gives. A pack is needed only while its room is open: packs unused for a day are
//! deleted at the next upload, and the table's rows are left out of the backups (pp-backup.sh).

use std::collections::HashSet;

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::sd_cards::parse_root;
use crate::AppState;

/// The largest pack one upload may send. A Brawl save without collect.vff is about 2 MB, a few
/// hundred KB deflated.
pub const MAX_PACK_BYTES: usize = 4 * 1024 * 1024;
/// All packs together (prod's disk was 95% full on 2026-12-04). Past it new packs are refused
/// (507) until unused ones are deleted; the host's room then starts with no save.
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_FILES: u8 = 32;
/// A NAND file name is at most 12 characters.
const MAX_NAME: u8 = 12;
/// A Wii title's save is at most 16 MB; the header's sizes together at most twice that.
const MAX_TOTAL_SIZE: u64 = 32 * 1024 * 1024;
const UNUSED_DAYS: i32 = 1;
/// Stage Builder stages, replays and snapshots: never sent (a crafted stage runs code, Smash Stack).
const LEFT_OUT: &str = "collect.vff";

/// Why a pack is refused (the message the launcher logs), or Ok when its header is well formed.
pub fn check_pack(bytes: &[u8]) -> Result<(), &'static str> {
    const BAD: &str = "the save's header is not valid";
    if bytes.get(..4) != Some(b"BOSV".as_slice()) {
        return Err("not a save");
    }
    if bytes.get(4) != Some(&1) {
        return Err("another version of a save");
    }
    let count = *bytes.get(5).ok_or(BAD)?;
    if count == 0 || count > MAX_FILES {
        return Err(BAD);
    }
    let mut pos = 6;
    let mut total = 0u64;
    let mut names = HashSet::new();
    for _ in 0..count {
        let len = *bytes.get(pos).ok_or(BAD)?;
        if len == 0 || len > MAX_NAME {
            return Err(BAD);
        }
        let name = bytes.get(pos + 1..pos + 1 + usize::from(len)).ok_or(BAD)?;
        if !name.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')) {
            return Err(BAD);
        }
        if name == LEFT_OUT.as_bytes() {
            return Err("collect.vff is never sent");
        }
        if !names.insert(name) {
            return Err(BAD);
        }
        pos += 1 + usize::from(len);
        let size = bytes.get(pos..pos + 4).ok_or(BAD)?;
        total += u64::from(u32::from_le_bytes([size[0], size[1], size[2], size[3]]));
        pos += 4;
    }
    if total == 0 || total > MAX_TOTAL_SIZE || pos >= bytes.len() {
        return Err(BAD);
    }
    Ok(())
}

fn bad_key() -> ApiError {
    ApiError::bad_request("bad_key", "A save's key is 64 lowercase hex digits")
}

pub async fn upload(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.room_save_upload.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let key_bytes = parse_root(&key).ok_or_else(bad_key)?;
    let bytes = axum::body::to_bytes(body, MAX_PACK_BYTES).await.map_err(|_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("A room's save is at most {} MB.", MAX_PACK_BYTES / (1024 * 1024)),
        )
    })?;
    if Sha256::digest(&bytes).as_slice() != key_bytes {
        return Err(ApiError::bad_request("bad_save", "the save is not the key's"));
    }
    check_pack(&bytes).map_err(|why| ApiError::bad_request("bad_save", why))?;

    sqlx::query("DELETE FROM room_saves WHERE used_at < now() - make_interval(days => $1)")
        .bind(UNUSED_DAYS)
        .execute(&state.pool)
        .await?;
    // Already here (the same save hosted before): only marked as used.
    let known = sqlx::query("UPDATE room_saves SET used_at = now() WHERE key = $1").bind(&key).execute(&state.pool).await?;
    if known.rows_affected() == 1 {
        return Ok(StatusCode::OK);
    }
    let stored: i64 =
        sqlx::query_scalar("SELECT COALESCE(sum(bytes), 0)::bigint FROM room_saves").fetch_one(&state.pool).await?;
    if stored as u64 + bytes.len() as u64 > MAX_TOTAL_BYTES {
        tracing::warn!(stored, "room save refused: the room saves' total is reached");
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "storage_full",
            "The server has no room for more room saves right now.",
        ));
    }
    let inserted = sqlx::query(
        "INSERT INTO room_saves (key, pack, bytes, uploaded_by) VALUES ($1, $2, $3, $4) ON CONFLICT (key) DO NOTHING",
    )
    .bind(&key)
    .bind(bytes.as_ref())
    .bind(bytes.len() as i64)
    .bind(user.uid)
    .execute(&state.pool)
    .await?;
    Ok(if inserted.rows_affected() == 1 { StatusCode::CREATED } else { StatusCode::OK })
}

pub async fn download(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.room_save_fetch.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    parse_root(&key).ok_or_else(bad_key)?;
    let pack: Option<Vec<u8>> = sqlx::query_scalar("UPDATE room_saves SET used_at = now() WHERE key = $1 RETURNING pack")
        .bind(&key)
        .fetch_optional(&state.pool)
        .await?;
    let pack = pack.ok_or_else(ApiError::not_found)?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], pack).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(files: &[(&str, u32)]) -> Vec<u8> {
        let mut out = b"BOSV\x01".to_vec();
        out.push(files.len() as u8);
        for (name, size) in files {
            out.push(name.len() as u8);
            out.extend(name.as_bytes());
            out.extend(size.to_le_bytes());
        }
        out.extend([0x03, 0x00]); // a raw-deflated nothing: the server never inflates it
        out
    }

    #[test]
    fn a_brawl_save_is_taken() {
        assert_eq!(check_pack(&pack(&[("advsv0.bin", 955_744), ("autosv0.bin", 50_816), ("banner.bin", 29_344)])), Ok(()));
    }

    #[test]
    fn collect_vff_is_never_taken() {
        assert_eq!(check_pack(&pack(&[("autosv0.bin", 10), ("collect.vff", 14_630_912)])), Err("collect.vff is never sent"));
    }

    #[test]
    fn malformed_packs_are_refused() {
        let good = pack(&[("autosv0.bin", 10)]);
        assert!(check_pack(&good[..good.len() - 2]).is_err(), "no deflated bytes");
        assert!(check_pack(&good[..8]).is_err(), "cut short");
        let mut version = good.clone();
        version[4] = 2;
        assert!(check_pack(&version).is_err());
        assert!(check_pack(&pack(&[])).is_err(), "no files");
        assert!(check_pack(&pack(&[("a", 0)])).is_err(), "nothing in them");
        assert!(check_pack(&pack(&[("../x", 1)])).is_err(), "a path");
        assert!(check_pack(&pack(&[("Autosv0.bin", 1)])).is_err(), "upper case");
        assert!(check_pack(&pack(&[("thirteen.char", 1)])).is_err(), "longer than a NAND name");
        assert!(check_pack(&pack(&[("a", 1), ("a", 1)])).is_err(), "twice the same file");
        assert!(check_pack(&pack(&[("a", 20 << 20), ("b", 20 << 20)])).is_err(), "too large");
        assert!(check_pack(b"PK\x03\x04").is_err());
    }
}
