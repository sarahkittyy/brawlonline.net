//! The skin catalog (card 2202, docs/design/skins-sync.md, migrations/0066_skins.sql): custom
//! costumes an admin approved, which every launcher lists, fetches while idle and puts on the
//! game's card, so a player's catalog skin shows on every machine of a match. Matches never ask
//! the server: the lock-in carries the catalog id.
//!
//! Players (logged in):
//! - `GET /v1/skins/catalog?build=pplus[&fighter=N][&page=N]`: `{items: [CatalogItem], more}`,
//!   [`PAGE`] a page, by id.
//! - `GET /v1/skins/files/{sha256}`: a catalog skin's costume or picture (immutable); 404 unknown,
//!   410 only in removed entries.
//! - `POST /v1/skins/requests {url, fighter?}`: asks for the skin of a page (GameBanana, Brawl Mart
//!   or another link); each account counts once per URL. `{id, status}`.
//!
//! Admins (`role = 'admin'`, the launcher's Requests view):
//! - `PUT /v1/admin/skins/files/{sha256}?kind=costume|picture`: a file, checked (a costume by
//!   skin_check; a picture is a PNG of at most 512x512). 201 stored, 200 already here.
//! - `POST /v1/admin/skins/catalog {manifest, requestId?}`: publishes the packing tool's bundle
//!   (its `bundle.json`) whose files are uploaded; a request named is approved. The entry.
//! - `DELETE /v1/admin/skins/catalog/{id}` (`?reason=`), `POST .../{id}/restore`.
//! - `GET /v1/admin/skins/requests[?status=open|approved|rejected|all]`,
//!   `POST /v1/admin/skins/requests/{id}/reject`.
//!
//! `pp-admin skins` (admin crate) exports the catalog's sources and imports them on another server
//! through the same functions ([`publish_entry`], [`store_file`]).

use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::admin::require_admin;
use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::{store, AppState};

/// The largest costume: skin_check's stored-size cap.
pub const MAX_UPLOAD_BYTES: usize = skin_check::MAX_STORED;
/// The largest picture (a 192x240 thumbnail PNG is about 60 KB).
pub const MAX_PICTURE_BYTES: usize = 256 * 1024;
/// A picture's largest side.
pub const MAX_PICTURE_SIDE: u32 = 512;
/// The publish call's body: the manifest with the packing tool's report.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;
/// Catalog entries a page.
pub const PAGE: i64 = 200;
/// Masquerade's cosmetic ids are at most this.
pub const MAX_FIGHTER: u8 = 127;
/// Masquerade has up to 50 CSS slots per fighter.
pub const MAX_SLOT: u8 = 49;
const MAX_NAME: usize = 80;
const MAX_PATH: usize = 400;
const MAX_URL: usize = 500;
const MAX_SOURCE_BYTES: usize = 2048;
const MAX_REASON: usize = 300;
/// The source kinds the packing tool writes.
const SOURCE_KINDS: [&str; 4] = ["gamebanana", "brawlMart", "url", "file"];

/// 64 lowercase hex digits.
pub fn valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn bad_key() -> ApiError {
    ApiError::bad_request("bad_key", "A file's key is its SHA-256: 64 lowercase hex digits")
}

fn gone() -> ApiError {
    ApiError::new(StatusCode::GONE, "skin_removed", "This skin was taken off the catalog.")
}

/// A file of a manifest: its name in the bundle, SHA-256 and size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ManifestFiles {
    pub costume: FileRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csp: Option<FileRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stc: Option<FileRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bp: Option<FileRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<FileRef>,
}

fn pplus() -> String {
    "pplus".into()
}

/// The packing tool's `bundle.json` (the launcher's brawl-pack), the fields the catalog keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default = "pplus")]
    pub build: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub source: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub files: ManifestFiles,
    #[serde(default)]
    pub check: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pictures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CostumeRef {
    pub sha256: String,
    pub size: u64,
}

/// A catalog entry as the launcher gets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogItem {
    pub id: i32,
    pub build: String,
    pub fighter: u8,
    pub base_slot: u8,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub source: Value,
    pub costume: CostumeRef,
    pub pictures: Pictures,
    /// Milliseconds since 1970.
    pub added_at: i64,
    /// Admin answers only: "ok" | "removed".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

type ItemRow = (
    i32,
    String,
    i16,
    i16,
    String,
    Option<String>,
    sqlx::types::Json<Value>,
    String,
    i32,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    chrono::DateTime<chrono::Utc>,
    String,
);

const ITEM_COLUMNS: &str = "id, build, fighter, base_slot, name, author, source, costume, costume_size, csp, stc, bp, \
                            thumb, added_at, status";

fn item(r: ItemRow, with_status: bool) -> CatalogItem {
    CatalogItem {
        id: r.0,
        build: r.1,
        fighter: r.2 as u8,
        base_slot: r.3 as u8,
        name: r.4,
        author: r.5,
        source: r.6 .0,
        costume: CostumeRef { sha256: r.7, size: r.8 as u64 },
        pictures: Pictures { csp: r.9, stc: r.10, bp: r.11, thumb: r.12 },
        added_at: r.13.timestamp_millis(),
        status: with_status.then_some(r.14),
    }
}

pub async fn entry(pool: &PgPool, id: i32) -> sqlx::Result<Option<CatalogItem>> {
    let row: Option<ItemRow> = sqlx::query_as(&format!("SELECT {ITEM_COLUMNS} FROM skin_catalog WHERE id = $1"))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|r| item(r, true)))
}

// ------------------------------------------------------------------ files

/// Why a file was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    BadKey,
    NotTheKey,
    TooLarge,
    Refused(String),
    KindClash,
}

impl From<FileError> for ApiError {
    fn from(e: FileError) -> ApiError {
        match e {
            FileError::BadKey => bad_key(),
            FileError::NotTheKey => ApiError::bad_request("bad_skin", "the file is not the key's"),
            FileError::TooLarge => ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "The file is too large."),
            FileError::Refused(why) => ApiError::bad_request("bad_skin", why),
            FileError::KindClash => ApiError::conflict("kind_clash", "The server has this file as another kind."),
        }
    }
}

/// A PNG's width and height from its IHDR.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIG: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || &bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

/// Checks and stores a catalog file. Ok(true): stored now, Ok(false): already here.
pub async fn store_file(
    pool: &PgPool,
    key: &str,
    kind: &str,
    bytes: &[u8],
    uploaded_by: Option<Uuid>,
) -> Result<bool, StoreFileError> {
    if !valid_sha256(key) {
        return Err(FileError::BadKey.into());
    }
    if hex::encode(Sha256::digest(bytes)) != key {
        return Err(FileError::NotTheKey.into());
    }
    let known: Option<String> =
        sqlx::query_scalar("SELECT kind FROM skin_files WHERE sha256 = $1").bind(key).fetch_optional(pool).await?;
    if let Some(k) = known {
        return if k == kind { Ok(false) } else { Err(FileError::KindClash.into()) };
    }
    let (unpacked, skeleton) = match kind {
        "costume" => {
            if bytes.len() > MAX_UPLOAD_BYTES {
                return Err(FileError::TooLarge.into());
            }
            let c = skin_check::check_costume(bytes).map_err(|why| FileError::Refused(why.to_string()))?;
            (Some(c.unpacked as i32), Some(hex::encode(Sha256::digest(c.skeleton_bytes()))))
        }
        "picture" => {
            if bytes.len() > MAX_PICTURE_BYTES {
                return Err(FileError::TooLarge.into());
            }
            match png_size(bytes) {
                Some((w, h)) if (1..=MAX_PICTURE_SIDE).contains(&w) && (1..=MAX_PICTURE_SIDE).contains(&h) => {}
                _ => {
                    return Err(FileError::Refused(format!(
                        "a picture is a PNG of at most {MAX_PICTURE_SIDE}x{MAX_PICTURE_SIDE}"
                    ))
                    .into())
                }
            }
            (None, None)
        }
        _ => return Err(FileError::Refused("kind is costume or picture".into()).into()),
    };
    let done = sqlx::query(
        "INSERT INTO skin_files (sha256, kind, data, size, unpacked, skeleton, uploaded_by) VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (sha256) DO NOTHING",
    )
    .bind(key)
    .bind(kind)
    .bind(bytes)
    .bind(bytes.len() as i32)
    .bind(unpacked)
    .bind(skeleton)
    .bind(uploaded_by)
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// [`store_file`]'s error: the file's or the database's.
#[derive(Debug)]
pub enum StoreFileError {
    File(FileError),
    Db(sqlx::Error),
}

impl From<FileError> for StoreFileError {
    fn from(e: FileError) -> Self {
        StoreFileError::File(e)
    }
}

impl From<sqlx::Error> for StoreFileError {
    fn from(e: sqlx::Error) -> Self {
        StoreFileError::Db(e)
    }
}

impl From<StoreFileError> for ApiError {
    fn from(e: StoreFileError) -> ApiError {
        match e {
            StoreFileError::File(f) => f.into(),
            StoreFileError::Db(d) => d.into(),
        }
    }
}

impl std::fmt::Display for StoreFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreFileError::File(e) => write!(f, "{e:?}"),
            StoreFileError::Db(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StoreFileError {}

#[derive(Debug, Deserialize)]
pub struct KindQuery {
    pub kind: String,
}

pub async fn upload_file(
    State(state): State<AppState>,
    UrlPath(key): UrlPath<String>,
    Query(q): Query<KindQuery>,
    headers: HeaderMap,
    body: Body,
) -> ApiResult<StatusCode> {
    let admin = require_admin(&state, &headers).await?;
    let bytes = axum::body::to_bytes(body, MAX_UPLOAD_BYTES).await.map_err(|_| ApiError::from(FileError::TooLarge))?;
    let stored = store_file(&state.pool, &key, &q.kind, &bytes, Some(admin.uid)).await?;
    if stored {
        tracing::info!(%key, kind = %q.kind, size = bytes.len(), uid = %admin.uid, "skin catalog file stored");
    }
    Ok(if stored { StatusCode::CREATED } else { StatusCode::OK })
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
    // Only the files of entries on the catalog (an admin also gets removed entries' files).
    let row: Option<(Vec<u8>, bool)> = sqlx::query_as(
        "SELECT f.data, EXISTS (SELECT 1 FROM skin_catalog c WHERE c.status = 'ok'
                                  AND $1 IN (c.costume, c.csp, c.stc, c.bp, c.thumb))
           FROM skin_files f WHERE f.sha256 = $1",
    )
    .bind(&key)
    .fetch_optional(&state.pool)
    .await?;
    let (data, listed) = row.ok_or_else(ApiError::not_found)?;
    if !listed && user.role != "admin" {
        let removed: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM skin_catalog WHERE $1 IN (costume, csp, stc, bp, thumb))")
                .bind(&key)
                .fetch_one(&state.pool)
                .await?;
        return Err(if removed { gone() } else { ApiError::not_found() });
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

// ------------------------------------------------------------------ the catalog

/// Why a manifest was refused.
#[derive(Debug)]
pub enum PublishError {
    Bad(&'static str, String),
    Missing(String),
    Taken(i32),
    Db(sqlx::Error),
}

impl From<sqlx::Error> for PublishError {
    fn from(e: sqlx::Error) -> Self {
        PublishError::Db(e)
    }
}

impl From<PublishError> for ApiError {
    fn from(e: PublishError) -> ApiError {
        match e {
            PublishError::Bad(code, why) => ApiError::bad_request(code, why),
            PublishError::Missing(sha) => ApiError::bad_request("missing_file", format!("upload the file {sha} first")),
            PublishError::Taken(id) => {
                ApiError::conflict("already_in_catalog", format!("This costume is catalog skin {id} already."))
            }
            PublishError::Db(d) => d.into(),
        }
    }
}

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PublishError::Bad(code, why) => write!(f, "{code}: {why}"),
            PublishError::Missing(sha) => write!(f, "the server lacks the file {sha}"),
            PublishError::Taken(id) => write!(f, "the costume is catalog skin {id} already"),
            PublishError::Db(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PublishError {}

/// The manifest's own checks (the files are checked against the database by [`publish_entry`]).
pub fn check_manifest(m: &Manifest) -> Result<(), PublishError> {
    let bad = |why: &str| Err(PublishError::Bad("bad_manifest", why.to_string()));
    if m.build.is_empty()
        || m.build.len() > 64
        || !m.build.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return bad("build");
    }
    if m.fighter > MAX_FIGHTER || m.base_slot > MAX_SLOT {
        return bad("fighter or base slot out of range");
    }
    let name = m.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME || name.chars().any(char::is_control) {
        return bad("name");
    }
    if m.author.as_deref().is_some_and(|a| a.chars().count() > MAX_NAME || a.chars().any(char::is_control)) {
        return bad("author");
    }
    if m.path.as_deref().is_some_and(|p| p.chars().count() > MAX_PATH) {
        return bad("path");
    }
    let kind = m.source.get("kind").and_then(Value::as_str);
    if !m.source.is_object() || !kind.is_some_and(|k| SOURCE_KINDS.contains(&k)) {
        return bad("source");
    }
    if serde_json::to_vec(&m.source).map_or(true, |b| b.len() > MAX_SOURCE_BYTES) {
        return bad("source too long");
    }
    if !(m.check.is_object() || m.check.is_null()) {
        return bad("check");
    }
    let files = [
        Some(&m.files.costume),
        m.files.csp.as_ref(),
        m.files.stc.as_ref(),
        m.files.bp.as_ref(),
        m.files.thumb.as_ref(),
    ];
    if files.iter().flatten().any(|f| !valid_sha256(&f.sha256) || f.size == 0) {
        return bad("files");
    }
    Ok(())
}

/// Puts `m` on the catalog (as entry `id` when given: an import keeps the exported ids). Every file
/// must be stored ([`store_file`]) with its manifest size and kind. A request named is approved.
pub async fn publish_entry(
    pool: &PgPool,
    m: &Manifest,
    request_id: Option<i64>,
    added_by: Option<Uuid>,
    id: Option<i32>,
) -> Result<CatalogItem, PublishError> {
    check_manifest(m)?;
    let mut want: Vec<(&FileRef, &str)> = vec![(&m.files.costume, "costume")];
    for f in [&m.files.csp, &m.files.stc, &m.files.bp, &m.files.thumb].into_iter().flatten() {
        want.push((f, "picture"));
    }
    for (f, kind) in &want {
        let row: Option<(String, i32)> = sqlx::query_as("SELECT kind, size FROM skin_files WHERE sha256 = $1")
            .bind(&f.sha256)
            .fetch_optional(pool)
            .await?;
        match row {
            Some((k, size)) if k == *kind && size as u64 == f.size => {}
            Some(_) => {
                return Err(PublishError::Bad("bad_manifest", format!("the file {} is not that {kind}", f.sha256)))
            }
            None => return Err(PublishError::Missing(f.sha256.clone())),
        }
    }
    // The costume fits its fighter (skin_check's per-fighter limit; store_file checked the global one).
    let unpacked: Option<i32> = sqlx::query_scalar("SELECT unpacked FROM skin_files WHERE sha256 = $1")
        .bind(&m.files.costume.sha256)
        .fetch_one(pool)
        .await?;
    match (unpacked, skin_check::max_unpacked(m.fighter)) {
        (Some(n), Some(max)) if n as usize <= max => {}
        _ => {
            return Err(PublishError::Bad(
                "bad_manifest",
                "the costume is larger than its fighter's memory holds".into(),
            ))
        }
    }
    if let Some(taken) = sqlx::query_scalar::<_, i32>("SELECT id FROM skin_catalog WHERE build = $1 AND costume = $2")
        .bind(&m.build)
        .bind(&m.files.costume.sha256)
        .fetch_optional(pool)
        .await?
    {
        return Err(PublishError::Taken(taken));
    }
    if let Some(id) = id {
        if !(1..=16_777_215).contains(&id) {
            return Err(PublishError::Bad("bad_manifest", "id".into()));
        }
    }
    let mut tx = pool.begin().await?;
    let new_id: i32 = sqlx::query_scalar(
        "INSERT INTO skin_catalog (id, build, fighter, base_slot, name, author, source, path, costume, costume_size,
                                   csp, stc, bp, thumb, check_report, request_id, added_by)
         VALUES (COALESCE($1, nextval(pg_get_serial_sequence('skin_catalog', 'id'))::int), $2, $3, $4, $5, $6, $7, $8,
                 $9, $10, $11, $12, $13, $14, $15, $16, $17)
         RETURNING id",
    )
    .bind(id)
    .bind(&m.build)
    .bind(m.fighter as i16)
    .bind(m.base_slot as i16)
    .bind(m.name.trim())
    .bind(m.author.as_deref().map(str::trim).filter(|a| !a.is_empty()))
    .bind(sqlx::types::Json(&m.source))
    .bind(&m.path)
    .bind(&m.files.costume.sha256)
    .bind(m.files.costume.size as i32)
    .bind(m.files.csp.as_ref().map(|f| &f.sha256))
    .bind(m.files.stc.as_ref().map(|f| &f.sha256))
    .bind(m.files.bp.as_ref().map(|f| &f.sha256))
    .bind(m.files.thumb.as_ref().map(|f| &f.sha256))
    .bind(sqlx::types::Json(if m.check.is_null() { json!({}) } else { m.check.clone() }))
    .bind(request_id)
    .bind(added_by)
    .fetch_one(&mut *tx)
    .await?;
    if id.is_some() {
        // An explicit id: the identity goes on past the largest.
        sqlx::query(
            "SELECT setval(pg_get_serial_sequence('skin_catalog', 'id'), GREATEST((SELECT max(id) FROM skin_catalog), 1))",
        )
        .execute(&mut *tx)
        .await?;
    }
    if let Some(r) = request_id {
        sqlx::query("UPDATE skin_requests SET status = 'approved', decided_at = now(), decided_by = $2 WHERE id = $1")
            .bind(r)
            .bind(added_by)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(entry(pool, new_id).await?.expect("just inserted"))
}

/// Takes an entry off the catalog (`removed`) or puts it back. Ok(false): no such entry, or
/// already so.
pub async fn set_removed(pool: &PgPool, id: i32, removed: bool, reason: &str) -> sqlx::Result<bool> {
    let done = if removed {
        sqlx::query(
            "UPDATE skin_catalog SET status = 'removed', removed_at = now(), removed_reason = NULLIF($2, ''),
                    updated_at = now()
              WHERE id = $1 AND status <> 'removed'",
        )
        .bind(id)
        .bind(reason)
        .execute(pool)
        .await?
    } else {
        sqlx::query(
            "UPDATE skin_catalog SET status = 'ok', removed_at = NULL, removed_reason = NULL, updated_at = now()
              WHERE id = $1 AND status = 'removed'",
        )
        .bind(id)
        .execute(pool)
        .await?
    };
    Ok(done.rows_affected() == 1)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishReq {
    pub manifest: Manifest,
    #[serde(default)]
    pub request_id: Option<i64>,
}

pub async fn publish(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<PublishReq>,
) -> ApiResult<Json<CatalogItem>> {
    let admin = require_admin(&state, &headers).await?;
    let item = publish_entry(&state.pool, &req.manifest, req.request_id, Some(admin.uid), None).await?;
    store::audit(
        &state.pool,
        &format!("launcher:{}", admin.uid),
        "skin.publish",
        Some(&item.id.to_string()),
        json!({ "costume": item.costume.sha256, "name": item.name, "request": req.request_id }),
    )
    .await?;
    tracing::info!(id = item.id, costume = %item.costume.sha256, "skin catalog entry published");
    Ok(Json(item))
}

#[derive(Debug, Deserialize)]
pub struct ReasonQuery {
    #[serde(default)]
    pub reason: String,
}

pub async fn remove_entry(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<i32>,
    Query(q): Query<ReasonQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<CatalogItem>> {
    let admin = require_admin(&state, &headers).await?;
    if q.reason.chars().count() > MAX_REASON {
        return Err(ApiError::bad_request("bad_reason", "reason too long"));
    }
    set_removed(&state.pool, id, true, &q.reason).await?;
    let item = entry(&state.pool, id).await?.ok_or_else(ApiError::not_found)?;
    store::audit(
        &state.pool,
        &format!("launcher:{}", admin.uid),
        "skin.remove",
        Some(&id.to_string()),
        json!({ "reason": q.reason }),
    )
    .await?;
    Ok(Json(item))
}

pub async fn restore_entry(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<i32>,
    headers: HeaderMap,
) -> ApiResult<Json<CatalogItem>> {
    let admin = require_admin(&state, &headers).await?;
    set_removed(&state.pool, id, false, "").await?;
    let item = entry(&state.pool, id).await?.ok_or_else(ApiError::not_found)?;
    store::audit(&state.pool, &format!("launcher:{}", admin.uid), "skin.restore", Some(&id.to_string()), json!({}))
        .await?;
    Ok(Json(item))
}

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    #[serde(default = "pplus")]
    pub build: String,
    #[serde(default)]
    pub fighter: Option<u8>,
    #[serde(default)]
    pub page: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    pub more: bool,
}

pub async fn list(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<CatalogPage>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_list.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let page = q.page.unwrap_or(0).clamp(0, 10_000);
    let rows: Vec<ItemRow> = sqlx::query_as(&format!(
        "SELECT {ITEM_COLUMNS} FROM skin_catalog
          WHERE status = 'ok' AND build = $1 AND ($2::smallint IS NULL OR fighter = $2)
          ORDER BY id LIMIT $3 OFFSET $4"
    ))
    .bind(&q.build)
    .bind(q.fighter.map(i16::from))
    .bind(PAGE + 1)
    .bind(page * PAGE)
    .fetch_all(&state.pool)
    .await?;
    let more = rows.len() as i64 > PAGE;
    let items = rows.into_iter().take(PAGE as usize).map(|r| item(r, false)).collect();
    Ok(Json(CatalogPage { items, more }))
}

// ------------------------------------------------------------------ skins in use

/// Catalog ids one launcher may say it has on.
pub const MAX_USE_IDS: usize = 64;
/// How long a launcher's word counts (it says it again every few minutes while it runs).
pub const USE_HOURS: i32 = 24;
/// Entries `GET /v1/skins/in-use` answers at most.
pub const IN_USE_TOP: i64 = 300;

#[derive(Debug, Deserialize)]
pub struct UseReq {
    #[serde(default = "pplus")]
    pub build: String,
    pub ids: Vec<i64>,
}

/// `PUT /v1/me/skins {build, ids}`: the catalog skins this account's launcher has turned on (its
/// players' picks), in place of what it said before. Ids not in the catalog are left out.
pub async fn put_use(State(state): State<AppState>, headers: HeaderMap, Json(req): Json<UseReq>) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_list.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    if req.build.is_empty() || req.build.len() > 64 {
        return Err(ApiError::bad_request("bad_build", "Unknown build"));
    }
    if req.ids.len() > MAX_USE_IDS || req.ids.iter().any(|&id| !(1..=0xFF_FFFF).contains(&id)) {
        return Err(ApiError::bad_request("bad_ids", "Too many skins, or not catalog ids"));
    }
    let mut ids: Vec<i32> = req.ids.iter().map(|&id| id as i32).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut tx = state.pool.begin().await?;
    sqlx::query("DELETE FROM skin_use WHERE uid = $1 AND build = $2").bind(user.uid).bind(&req.build).execute(&mut *tx).await?;
    let kept = sqlx::query(
        "INSERT INTO skin_use (uid, build, catalog_id)
         SELECT $1, $2, c.id FROM skin_catalog c WHERE c.id = ANY($3) AND c.build = $2 AND c.status = 'ok'",
    )
    .bind(user.uid)
    .bind(&req.build)
    .bind(&ids)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    tx.commit().await?;
    Ok(Json(json!({ "ok": true, "count": kept })))
}

#[derive(Debug, Deserialize)]
pub struct InUseQuery {
    #[serde(default = "pplus")]
    pub build: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InUse {
    pub id: i32,
    /// Accounts that said they have it on in the last [`USE_HOURS`].
    pub players: i64,
}

/// `GET /v1/skins/in-use?build=`: the catalog skins accounts said they have on in the last
/// [`USE_HOURS`], most players first (counts only).
pub async fn in_use(State(state): State<AppState>, Query(q): Query<InUseQuery>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    limit(&state, |l, now| l.skin_list.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let rows: Vec<(i32, i64)> = sqlx::query_as(
        "SELECT u.catalog_id, count(*) FROM skin_use u
           JOIN skin_catalog c ON c.id = u.catalog_id AND c.status = 'ok'
          WHERE u.build = $1 AND u.seen_at > now() - make_interval(hours => $2)
          GROUP BY u.catalog_id ORDER BY count(*) DESC, u.catalog_id DESC LIMIT $3",
    )
    .bind(&q.build)
    .bind(USE_HOURS)
    .bind(IN_USE_TOP)
    .fetch_all(&state.pool)
    .await?;
    let items: Vec<InUse> = rows.into_iter().map(|(id, players)| InUse { id, players }).collect();
    Ok(Json(json!({ "items": items })))
}

// ------------------------------------------------------------------ requests

#[derive(Debug, Deserialize)]
pub struct RequestReq {
    pub url: String,
    #[serde(default)]
    pub fighter: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinRequest {
    pub id: i64,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fighter: Option<u8>,
    pub count: i32,
    pub first_at: i64,
    pub last_at: i64,
    pub status: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub catalog_ids: Vec<i32>,
}

pub async fn request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RequestReq>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let url = req.url.trim();
    if url.is_empty()
        || url.chars().count() > MAX_URL
        || !(url.starts_with("https://") || url.starts_with("http://"))
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(ApiError::bad_request("bad_url", "A request is a link to the skin's page"));
    }
    if req.fighter.is_some_and(|f| f > MAX_FIGHTER) {
        return Err(ApiError::bad_request("bad_fighter", "fighter out of range"));
    }
    limit(&state, |l, now| l.skin_request.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let mut tx = state.pool.begin().await?;
    let (id, status): (i64, String) = sqlx::query_as(
        "INSERT INTO skin_requests (url, fighter, count) VALUES ($1, $2, 0)
         ON CONFLICT (url) DO UPDATE SET fighter = COALESCE(skin_requests.fighter, EXCLUDED.fighter)
         RETURNING id, status",
    )
    .bind(url)
    .bind(req.fighter.map(i16::from))
    .fetch_one(&mut *tx)
    .await?;
    let voted = sqlx::query("INSERT INTO skin_request_votes (request_id, uid) VALUES ($1, $2) ON CONFLICT DO NOTHING")
        .bind(id)
        .bind(user.uid)
        .execute(&mut *tx)
        .await?;
    if voted.rows_affected() == 1 {
        sqlx::query("UPDATE skin_requests SET count = count + 1, last_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "id": id, "status": status })))
}

#[derive(Debug, Deserialize)]
pub struct RequestsQuery {
    #[serde(default)]
    pub status: Option<String>,
}

pub async fn requests(
    State(state): State<AppState>,
    Query(q): Query<RequestsQuery>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<SkinRequest>>> {
    require_admin(&state, &headers).await?;
    let status = q.status.unwrap_or_else(|| "open".into());
    if !["open", "approved", "rejected", "all"].contains(&status.as_str()) {
        return Err(ApiError::bad_request("bad_status", "status is open, approved, rejected or all"));
    }
    type Row =
        (i64, String, Option<i16>, i32, chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>, String, Vec<i32>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, r.url, r.fighter, r.count, r.first_at, r.last_at, r.status,
                COALESCE(ARRAY(SELECT c.id FROM skin_catalog c WHERE c.request_id = r.id ORDER BY c.id), '{}')
           FROM skin_requests r
          WHERE $1 = 'all' OR r.status = $1
          ORDER BY r.count DESC, r.last_at DESC LIMIT 500",
    )
    .bind(&status)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| SkinRequest {
                id: r.0,
                url: r.1,
                fighter: r.2.map(|f| f as u8),
                count: r.3,
                first_at: r.4.timestamp_millis(),
                last_at: r.5.timestamp_millis(),
                status: r.6,
                catalog_ids: r.7,
            })
            .collect(),
    ))
}

pub async fn reject(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<i64>,
    headers: HeaderMap,
) -> ApiResult<StatusCode> {
    let admin = require_admin(&state, &headers).await?;
    let done =
        sqlx::query("UPDATE skin_requests SET status = 'rejected', decided_at = now(), decided_by = $2 WHERE id = $1")
            .bind(id)
            .bind(admin.uid)
            .execute(&state.pool)
            .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ export / import

/// One entry of an export: everything to put it on another server's catalog, and where its
/// costume came from (the backup of the catalog's sources).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportEntry {
    pub id: i32,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_reason: Option<String>,
    pub added_at: i64,
    pub manifest: Manifest,
}

/// `pp-admin skins export`'s file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogExport {
    pub v: u32,
    pub exported_at: i64,
    pub skins: Vec<ExportEntry>,
}

pub const EXPORT_VERSION: u32 = 1;

/// The whole catalog, removed entries too, by id.
pub async fn export(pool: &PgPool) -> sqlx::Result<CatalogExport> {
    type Head = (i32, String, i16, i16, String, Option<String>, sqlx::types::Json<Value>, Option<String>, String, i32);
    type Tail = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        sqlx::types::Json<Value>,
        String,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
    );
    let rows: Vec<Head> = sqlx::query_as(
        "SELECT id, build, fighter, base_slot, name, author, source, path, costume, costume_size
               FROM skin_catalog ORDER BY id",
    )
    .fetch_all(pool)
    .await?;
    let mut skins = Vec::with_capacity(rows.len());
    for (id, build, fighter, base_slot, name, author, source, path, costume, costume_size) in rows {
        let (csp, stc, bp, thumb, check, status, removed_reason, added_at): Tail = sqlx::query_as(
            "SELECT csp, stc, bp, thumb, check_report, status, removed_reason, added_at FROM skin_catalog WHERE id = $1",
        )
        .bind(id)
        .fetch_one(pool)
        .await?;
        let picture = |sha: Option<String>| async move {
            match sha {
                Some(s) => {
                    let size: Option<i32> = sqlx::query_scalar("SELECT size FROM skin_files WHERE sha256 = $1")
                        .bind(&s)
                        .fetch_optional(pool)
                        .await?;
                    // (a file the backup left out: its size is unknown until it is put back)
                    Ok::<_, sqlx::Error>(Some(FileRef {
                        name: String::new(),
                        sha256: s,
                        size: size.unwrap_or(0).max(0) as u64,
                    }))
                }
                None => Ok(None),
            }
        };
        let files = ManifestFiles {
            costume: FileRef { name: String::new(), sha256: costume, size: costume_size as u64 },
            csp: picture(csp).await?,
            stc: picture(stc).await?,
            bp: picture(bp).await?,
            thumb: picture(thumb).await?,
        };
        skins.push(ExportEntry {
            id,
            status,
            removed_reason,
            added_at: added_at.timestamp_millis(),
            manifest: Manifest {
                build,
                fighter: fighter as u8,
                base_slot: base_slot as u8,
                name,
                author,
                source: source.0,
                path,
                files,
                check: check.0,
            },
        });
    }
    Ok(CatalogExport { v: EXPORT_VERSION, exported_at: chrono::Utc::now().timestamp_millis(), skins })
}

/// A file's bytes from the database, for an export with files.
pub async fn file_bytes(pool: &PgPool, sha256: &str) -> sqlx::Result<Option<(String, Vec<u8>)>> {
    sqlx::query_as("SELECT kind, data FROM skin_files WHERE sha256 = $1").bind(sha256).fetch_optional(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "v": 1, "type": "costume", "build": "pplus", "fighter": 0, "baseSlot": 3, "name": "Red",
            "source": {"kind": "gamebanana", "modId": 1, "fileId": 2}, "path": "a/FitMario03.pac",
            "files": {"costume": {"name": "costume.pac", "sha256": "a".repeat(64), "size": 10}},
            "check": {"tool": "brawl-pack 1"}
        }))
        .unwrap()
    }

    #[test]
    fn manifests_are_checked() {
        assert!(check_manifest(&manifest()).is_ok());
        let mut m = manifest();
        m.fighter = 200;
        assert!(check_manifest(&m).is_err());
        let mut m = manifest();
        m.name = "  ".into();
        assert!(check_manifest(&m).is_err());
        let mut m = manifest();
        m.source = json!({"kind": "ftp"});
        assert!(check_manifest(&m).is_err());
        let mut m = manifest();
        m.files.costume.sha256 = "x".into();
        assert!(check_manifest(&m).is_err());
        let mut m = manifest();
        m.build = "P+".into();
        assert!(check_manifest(&m).is_err());
    }

    #[test]
    fn png_sizes() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&192u32.to_be_bytes());
        png.extend_from_slice(&240u32.to_be_bytes());
        assert_eq!(png_size(&png), Some((192, 240)));
        assert_eq!(png_size(b"GIF89a"), None);
    }
}
