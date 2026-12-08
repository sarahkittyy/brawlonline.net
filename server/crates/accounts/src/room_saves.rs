//! The saves Other Games lobbies start from (`docs/design/room-lobby.md` decision 5,
//! `migrations/0053_room_saves.sql`; Sarah's board, 2026-12-04, bug report #461: "let's just go
//! back to sending the host's save on room start, with no warning", without collect.vff).
//!
//! - `PUT /v1/room-saves/{key}` (logged in), the pack as the body: a host's launcher, when it
//!   hosts a game with a save. Stored once per key, after checking that the pack's SHA-256 is `key` and
//!   that its header is well formed, so nobody can put other bytes under a room's key. 201 when
//!   stored, 200 when the server already had it.
//! - `GET /v1/room-saves/{key}` (logged in): the pack, or 404.
//!
//! A pack (the launcher's `room_save.ts`): `BOSV`, a version byte, a file count, then per file a
//! name length, the name and its size (u32 LE), then the files' bytes one after another,
//! raw-deflated. Version 1: 1 to [`MAX_FILES`] files, names of 1 to 12 lowercase letters, digits,
//! `.`, `_`, `-`. Version 2 (2026-12-05, every game's save, bug report #485: a Wii save's
//! sub-folders, a GameCube card's .gci names): 1 to [`MAX_FILES_V2`] entries, each a path of 1 to
//! [`MAX_PATH_V2`] bytes, parts between `/` of printable ASCII without `\ : * ? " < > |`, never
//! `.`, `..` or ending in a space or `.`, a folder's ending in `/` (size 0). Never a top-level
//! `collect.vff`. The server never inflates it; the launcher inflates at most the sizes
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
/// Version 2: a GameCube card holds at most 127 saves.
const MAX_FILES_V2: u8 = 128;
const MAX_PATH_V2: u8 = 200;
const MAX_PART_V2: usize = 80;
const MAX_DEPTH_V2: usize = 8;
/// A Wii title's save is at most 16 MB; the header's sizes together at most twice that.
const MAX_TOTAL_SIZE: u64 = 32 * 1024 * 1024;
const UNUSED_DAYS: i32 = 1;
/// Stage Builder stages, replays and snapshots: never sent (a crafted stage runs code, Smash Stack).
const LEFT_OUT: &str = "collect.vff";

/// A version 2 entry's name: a path below the save's folder (a folder's ends in `/`).
fn valid_path_v2(name: &[u8]) -> bool {
    let body = name.strip_suffix(b"/").unwrap_or(name);
    let parts: Vec<&[u8]> = body.split(|&c| c == b'/').collect();
    parts.len() <= MAX_DEPTH_V2
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= MAX_PART_V2
                && part.iter().all(|&c| (0x20..=0x7e).contains(&c) && !b"\\/:*?\"<>|".contains(&c))
                && *part != b"."
                && *part != b".."
                && !part.starts_with(b" ")
                && !part.ends_with(b" ")
                && !part.ends_with(b".")
                && !reserved_on_windows(part)
        })
}

/// CON, PRN, AUX, NUL, COM0-9, LPT0-9, with any extension: no file on Windows may be named so.
fn reserved_on_windows(part: &[u8]) -> bool {
    let stem = part.split(|&c| c == b'.').next().unwrap_or(part).to_ascii_lowercase();
    matches!(stem.as_slice(), b"con" | b"prn" | b"aux" | b"nul")
        || (stem.len() == 4 && (stem.starts_with(b"com") || stem.starts_with(b"lpt")) && stem[3].is_ascii_digit())
}

/// Why a pack is refused (the message the launcher logs), or Ok when its header is well formed.
pub fn check_pack(bytes: &[u8]) -> Result<(), &'static str> {
    const BAD: &str = "the save's header is not valid";
    if bytes.get(..4) != Some(b"BOSV".as_slice()) {
        return Err("not a save");
    }
    let version = *bytes.get(4).ok_or(BAD)?;
    if version != 1 && version != 2 {
        return Err("another version of a save");
    }
    let (max_files, max_name) = if version == 1 { (MAX_FILES, MAX_NAME) } else { (MAX_FILES_V2, MAX_PATH_V2) };
    let count = *bytes.get(5).ok_or(BAD)?;
    if count == 0 || count > max_files {
        return Err(BAD);
    }
    let mut pos = 6;
    let mut total = 0u64;
    let mut names = HashSet::new();
    for _ in 0..count {
        let len = *bytes.get(pos).ok_or(BAD)?;
        if len == 0 || len > max_name {
            return Err(BAD);
        }
        let name = bytes.get(pos + 1..pos + 1 + usize::from(len)).ok_or(BAD)?;
        let valid = if version == 1 {
            name.iter().all(|&c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-'))
                && !reserved_on_windows(name)
        } else {
            valid_path_v2(name)
        };
        if !valid {
            return Err(BAD);
        }
        if name == LEFT_OUT.as_bytes() {
            return Err("collect.vff is never sent");
        }
        // One file on a disk that ignores case (Windows), the trailing `/` of a folder aside.
        if !names.insert(name.strip_suffix(b"/").unwrap_or(name).to_ascii_lowercase()) {
            return Err(BAD);
        }
        pos += 1 + usize::from(len);
        let size = bytes.get(pos..pos + 4).ok_or(BAD)?;
        let size = u64::from(u32::from_le_bytes([size[0], size[1], size[2], size[3]]));
        if name.ends_with(b"/") && size != 0 {
            return Err(BAD);
        }
        total += size;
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
        pack_v(1, files)
    }

    fn pack_v(version: u8, files: &[(&str, u32)]) -> Vec<u8> {
        let mut out = vec![b'B', b'O', b'S', b'V', version];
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
        version[4] = 3;
        assert!(check_pack(&version).is_err());
        assert!(check_pack(&pack(&[])).is_err(), "no files");
        assert!(check_pack(&pack(&[("a", 0)])).is_err(), "nothing in them");
        assert!(check_pack(&pack(&[("../x", 1)])).is_err(), "a path");
        assert!(check_pack(&pack(&[("Autosv0.bin", 1)])).is_err(), "upper case");
        assert!(check_pack(&pack(&[("thirteen.char", 1)])).is_err(), "longer than a NAND name");
        assert!(check_pack(&pack(&[("a", 1), ("a", 1)])).is_err(), "twice the same file");
        assert!(check_pack(&pack(&[("nul.bin", 1)])).is_err(), "no file on Windows");
        assert!(check_pack(&pack(&[("a", 20 << 20), ("b", 20 << 20)])).is_err(), "too large");
        assert!(check_pack(b"PK\x03\x04").is_err());
    }

    #[test]
    fn every_games_save_is_taken_as_version_2() {
        // A Wii save with a sub-folder and upper case, an empty folder; a GameCube card's .gci files.
        assert_eq!(
            check_pack(&pack_v(2, &[("GameData.bin", 10), ("banner.bin", 5), ("sub/a.dat", 3), ("empty/", 0)])),
            Ok(())
        );
        assert_eq!(check_pack(&pack_v(2, &[("01-GALE-SuperSmashBros0110290334.gci", 8_256)])), Ok(()));
        assert_eq!(check_pack(&pack_v(2, &[("__3a__x.bin", 1)])), Ok(()), "Dolphin's escaped NAND names");
    }

    #[test]
    fn version_2_paths_stay_in_the_folder() {
        for name in ["../x", "a/../x", "/x", "a//b", "a\\b", "c:x", ".", "a/.", "x.", " x", "con", ""] {
            assert!(check_pack(&pack_v(2, &[(name, 1)])).is_err(), "{name:?}");
        }
        assert!(check_pack(&pack_v(2, &[("a/", 1)])).is_err(), "a folder with bytes");
        assert!(check_pack(&pack_v(2, &[("A.bin", 1), ("a.bin", 1)])).is_err(), "one file on Windows");
        assert_eq!(check_pack(&pack_v(2, &[("collect.vff", 1)])), Err("collect.vff is never sent"));
        let deep = "a/".repeat(8) + "x";
        assert!(check_pack(&pack_v(2, &[(deep.as_str(), 1)])).is_err(), "too deep");
    }
}
