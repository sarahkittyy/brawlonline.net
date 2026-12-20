//! Skins online (card 2202, docs/design/skins-sync.md section 7, migrations/0066_skins.sql): the
//! costume files players share, so the other players of their matches load them.
//!
//! - `PUT /v1/skins/{sha256}` (logged in, with a connect code), the file as the body: stored once
//!   per SHA-256 after `skin_check`'s checks (sizes, LZ77, ARC, BRRES, models, bones). 201 stored,
//!   200 already here, 410 taken down, 400 refused (the reason in the message), 507 when all skins
//!   together reach [`MAX_TOTAL_BYTES`].
//! - `GET /v1/skins/{sha256}` (logged in): the file (immutable), 404 unknown, 410 taken down. A
//!   match's other players fetch it when mm names it in the match found.
//! - `GET /v1/me/skins`, `PUT /v1/me/skins` `{skins: [{sha256, game, fighter, baseSlot}]}`: the
//!   account's shared skins, at most [`MAX_SHARED`], each a stored file not taken down. A change
//!   touches `users.updated_at`, so mm has it within its account poll (3 s).
//! - `POST /v1/skins/{sha256}/report` `{reason}` (logged in): one report per account and file, for
//!   `pp-admin skins reports`.

use axum::body::Body;
use axum::extract::{Path as UrlPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use common::skins::{valid_sha256, MAX_FIGHTER, MAX_SHARED, MAX_SLOT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

pub use common::skins::MAX_SHARED as MAX_SHARED_SKINS;

/// The largest upload: skin_check's stored-size cap.
pub const MAX_UPLOAD_BYTES: usize = skin_check::MAX_STORED;
/// All stored skins together. A skin is at most about 1.1 MB (median stock costume 0.47 MB);
/// prod's disk had 42 GB free on 2026-12-04.
pub const MAX_TOTAL_BYTES: i64 = 2 * 1024 * 1024 * 1024;
/// A build key (mm's id of a mod, `ratings.game`) at most this long.
const MAX_GAME: usize = 64;
const MAX_REASON: usize = 300;

fn bad_key() -> ApiError {
    ApiError::bad_request("bad_key", "A skin's key is its SHA-256: 64 lowercase hex digits")
}

fn gone() -> ApiError {
    ApiError::new(StatusCode::GONE, "skin_removed", "This skin was taken down.")
}

pub async fn upload(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    if user.connect_code.is_none() {
        return Err(ApiError::forbidden("no_connect_code", "Set up online play before sharing skins"));
    }
    limit(&state, |l, now| l.skin_upload.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    if !valid_sha256(&key) {
        return Err(bad_key());
    }
    let bytes = axum::body::to_bytes(body, MAX_UPLOAD_BYTES).await.map_err(|_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_large",
            format!("A skin is at most {MAX_UPLOAD_BYTES} bytes."),
        )
    })?;
    if hex::encode(Sha256::digest(&bytes)) != key {
        return Err(ApiError::bad_request("bad_skin", "the file is not the key's"));
    }
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM skins WHERE sha256 = $1").bind(&key).fetch_optional(&state.pool).await?;
    match status.as_deref() {
        Some("removed") => return Err(gone()),
        Some(_) => return Ok(StatusCode::OK),
        None => {}
    }
    let costume =
        skin_check::check_costume(&bytes).map_err(|why| ApiError::bad_request("bad_skin", why.to_string()))?;
    let stored: i64 =
        sqlx::query_scalar("SELECT COALESCE(sum(size), 0)::bigint FROM skins").fetch_one(&state.pool).await?;
    if stored + bytes.len() as i64 > MAX_TOTAL_BYTES {
        tracing::warn!(stored, "skin refused: the skins' total is reached");
        return Err(ApiError::new(
            StatusCode::INSUFFICIENT_STORAGE,
            "storage_full",
            "The server has no room for more skins right now.",
        ));
    }
    let skeleton = hex::encode(Sha256::digest(costume.skeleton_bytes()));
    let inserted = sqlx::query(
        "INSERT INTO skins (sha256, data, size, unpacked, skeleton, uploaded_by) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (sha256) DO NOTHING",
    )
    .bind(&key)
    .bind(bytes.as_ref())
    .bind(bytes.len() as i32)
    .bind(costume.unpacked as i32)
    .bind(&skeleton)
    .bind(user.uid)
    .execute(&state.pool)
    .await?;
    if inserted.rows_affected() == 1 {
        tracing::info!(%key, size = bytes.len(), uid = %user.uid, "skin stored");
    }
    Ok(if inserted.rows_affected() == 1 { StatusCode::CREATED } else { StatusCode::OK })
}

pub async fn download(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_fetch.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    if !valid_sha256(&key) {
        return Err(bad_key());
    }
    let row: Option<(String, Vec<u8>)> = sqlx::query_as("SELECT status, data FROM skins WHERE sha256 = $1")
        .bind(&key)
        .fetch_optional(&state.pool)
        .await?;
    let (status, data) = row.ok_or_else(ApiError::not_found)?;
    if status != "ok" {
        return Err(gone());
    }
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            // A file never changes under its hash.
            (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
        ],
        data,
    )
        .into_response())
}

/// One shared skin as `GET`/`PUT /v1/me/skins` carry it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MySkin {
    pub sha256: String,
    /// mm's id of the build (empty for P+).
    #[serde(default)]
    pub game: String,
    pub fighter: u8,
    pub base_slot: u8,
    /// (answers only)
    #[serde(default, skip_deserializing)]
    pub size: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MySkins {
    pub skins: Vec<MySkin>,
}

async fn my_skins(state: &AppState, uid: uuid::Uuid) -> ApiResult<Vec<MySkin>> {
    let rows: Vec<(String, String, i16, i16, i32)> = sqlx::query_as(
        "SELECT a.sha256, a.game, a.fighter, a.base_slot, s.size FROM account_skins a JOIN skins s ON s.sha256 = a.sha256
          WHERE a.uid = $1 AND s.status = 'ok' ORDER BY a.position",
    )
    .bind(uid)
    .fetch_all(&state.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(sha256, game, fighter, base_slot, size)| MySkin {
            sha256,
            game,
            fighter: fighter as u8,
            base_slot: base_slot as u8,
            size,
        })
        .collect())
}

pub async fn get_mine(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<MySkins>> {
    let user = current_user(&state, &headers).await?;
    Ok(Json(MySkins { skins: my_skins(&state, user.uid).await? }))
}

pub async fn set_mine(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<MySkins>,
) -> ApiResult<Json<MySkins>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_list.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    if req.skins.len() > MAX_SHARED {
        return Err(ApiError::bad_request("too_many_skins", format!("At most {MAX_SHARED} skins can be shared")));
    }
    for (i, s) in req.skins.iter().enumerate() {
        if !valid_sha256(&s.sha256) {
            return Err(bad_key());
        }
        if s.game.len() > MAX_GAME || s.fighter > MAX_FIGHTER || s.base_slot > MAX_SLOT {
            return Err(ApiError::bad_request(
                "bad_skin_entry",
                "a shared skin's build, fighter or slot is out of range",
            ));
        }
        if req.skins[..i].iter().any(|o| o.sha256 == s.sha256 && o.game == s.game) {
            return Err(ApiError::bad_request("bad_skin_entry", "a skin is in the list twice"));
        }
    }
    let shas: Vec<String> = req.skins.iter().map(|s| s.sha256.clone()).collect();
    let known: Vec<String> = sqlx::query_scalar("SELECT sha256 FROM skins WHERE sha256 = ANY($1) AND status = 'ok'")
        .bind(&shas)
        .fetch_all(&state.pool)
        .await?;
    if let Some(missing) = shas.iter().find(|s| !known.contains(s)) {
        return Err(ApiError::bad_request("unknown_skin", format!("the server has no skin {missing}")));
    }
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM account_skins WHERE uid = $1").bind(user.uid).execute(&mut *tx).await?;
    for (i, s) in req.skins.iter().enumerate() {
        sqlx::query(
            "INSERT INTO account_skins (uid, sha256, game, fighter, base_slot, position) VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(user.uid)
        .bind(&s.sha256)
        .bind(&s.game)
        .bind(s.fighter as i16)
        .bind(s.base_slot as i16)
        .bind(i as i16)
        .execute(&mut *tx)
        .await?;
    }
    // mm reads the shared skins with the account (common::db's lookup of changed accounts).
    sqlx::query("UPDATE users SET updated_at = now() WHERE uid = $1").bind(user.uid).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(MySkins { skins: my_skins(&state, user.uid).await? }))
}

#[derive(Debug, Deserialize)]
pub struct ReportReq {
    pub reason: String,
}

pub async fn report(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    headers: HeaderMap,
    Json(req): Json<ReportReq>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_report.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    if !valid_sha256(&key) {
        return Err(bad_key());
    }
    let reason = req.reason.trim();
    if reason.is_empty() || reason.chars().count() > MAX_REASON {
        return Err(ApiError::bad_request(
            "bad_reason",
            format!("A report needs a reason of at most {MAX_REASON} characters"),
        ));
    }
    let known: Option<String> =
        sqlx::query_scalar("SELECT sha256 FROM skins WHERE sha256 = $1").bind(&key).fetch_optional(&state.pool).await?;
    known.ok_or_else(ApiError::not_found)?;
    sqlx::query("INSERT INTO skin_reports (sha256, reporter, reason) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
        .bind(&key)
        .bind(user.uid)
        .bind(reason)
        .execute(&state.pool)
        .await?;
    tracing::info!(%key, uid = %user.uid, "skin reported");
    Ok(StatusCode::NO_CONTENT)
}
