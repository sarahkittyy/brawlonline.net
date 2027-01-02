//! Mods on our own server (docs/design/own-mods.md, `migrations/0080_own_mods.sql`): skins an admin uploads, which every
//! launcher lists on its Skins page beside GameBanana's.
//!
//! - `GET /v1/mods` → `{mods}`: all that are not hidden, for anyone. Launchers sort and filter them themselves.
//! - `GET /v1/mods/{id}/{file name}`: a mod's file, counted as a download.
//! - `GET /v1/mods/pictures/{name}`: a picture, cached for good (its name is its content's hash).
//! - `GET`, `POST /v1/admin/mods`, `PUT`, `DELETE /v1/admin/mods/{id}`: an admin's launcher (403 `not_admin` for anyone
//!   else). `PUT /v1/admin/mods/files`: a mod's file or a picture, the raw file as the body.
//!
//! `pp-admin mods` makes the same changes with the functions here. Every change is in the audit log as `mod.<what>`.

use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};

use axum::body::Body;
use axum::extract::{ConnectInfo, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use common::net::ip_key;
use common::playkey::random_token;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::io::AsyncWriteExt;

use crate::admin::{actor, require_admin};
use crate::api::{client_ip, limit};
use crate::error::{ApiError, ApiResult};
use crate::{store, AppState};

/// The largest mod: what the launcher installs at most (ppo-skins listing.rs MAX_DOWNLOAD).
pub const MAX_MOD_BYTES: u64 = 64 * 1024 * 1024;
/// The largest picture: every launcher that scrolls past it fetches it.
pub const MAX_PICTURE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_PICTURES: usize = 12;
/// A create or update call's body.
pub const MAX_BODY: usize = 128 * 1024;
const MAX_NAME: usize = 100;
const MAX_AUTHOR: usize = 100;
const MAX_LINK: usize = 300;
const MAX_TEXT: usize = 10_000;

/// A mod, as an admin sees it. Launchers get the same without the admin's fields ([`Self::public`]).
#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct OwnMod {
    pub id: i64,
    /// gmCharacterKind.
    pub fighter: i16,
    pub name: String,
    pub author: String,
    pub author_page: String,
    pub description: String,
    pub credits: String,
    pub nsfw: bool,
    pub hidden: bool,
    pub unverified: bool,
    pub costumes: i32,
    pub online: i32,
    pub offline: i32,
    /// The stored name: another file has another one.
    pub file: String,
    pub file_name: String,
    pub file_bytes: i64,
    pub pictures: Vec<String>,
    pub downloads: i64,
    #[serde(serialize_with = "seconds")]
    pub added_at: DateTime<Utc>,
    #[serde(serialize_with = "seconds")]
    pub refreshed_at: DateTime<Utc>,
    #[serde(serialize_with = "seconds")]
    pub updated_at: DateTime<Utc>,
}

const COLUMNS: &str = "id, fighter, name, author, author_page, description, credits, nsfw, hidden, unverified, costumes, \
     online, offline, file, file_name, file_bytes, pictures, downloads, added_at, refreshed_at, updated_at";

/// Seconds since 1970, as GameBanana's lists have their dates.
fn seconds<S: serde::Serializer>(t: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_i64(t.timestamp())
}

#[derive(Debug, Serialize)]
pub struct Mods {
    pub mods: Vec<OwnMod>,
}

/// What an admin says of a mod. A new one needs `name`, `fighter` and `file`; a change, only what changes.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Edit {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fighter: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author_page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unverified: Option<bool>,
    /// Another file, with what the check found in it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<NewFile>,
    /// All of its pictures (stored names), in their order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewFile {
    /// The stored name an upload answered.
    pub stored: String,
    /// The name it had.
    pub name: String,
    pub costumes: i32,
    pub online: i32,
    pub offline: i32,
}

/// An upload's answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stored {
    /// Its name in MODS_DIR: its content's hash and its type.
    pub name: String,
    pub bytes: u64,
    /// A picture, not a mod's file.
    pub picture: bool,
}

const MOD_EXTS: [&str; 4] = ["zip", "rar", "7z", "pac"];
const PICTURE_EXTS: [&str; 4] = ["png", "jpg", "gif", "webp"];

/// What a file is, by how it starts.
fn sniff(head: &[u8]) -> Option<&'static str> {
    match head {
        [b'P', b'K', 3, 4, ..] => Some("zip"),
        [b'R', b'a', b'r', b'!', 0x1a, 7, ..] => Some("rar"),
        [b'7', b'z', 0xbc, 0xaf, 0x27, 0x1c, ..] => Some("7z"),
        // A costume by itself: as it is (.pac), or LZ77 packed (.pcs).
        [b'A', b'R', b'C', 0, ..] | [0x10 | 0x11, ..] => Some("pac"),
        [0x89, b'P', b'N', b'G', ..] => Some("png"),
        [0xff, 0xd8, 0xff, ..] => Some("jpg"),
        [b'G', b'I', b'F', b'8', ..] => Some("gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("webp"),
        _ => None,
    }
}

/// A stored file's name: 40 hex digits of its SHA-256 and a type of `exts`.
fn is_stored(name: &str, exts: &[&str]) -> bool {
    let Some((stem, ext)) = name.split_once('.') else { return false };
    stem.len() == 40 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) && exts.contains(&ext)
}

fn too_large(max: u64) -> ApiError {
    let msg = format!("The file is larger than {} MB.", max / (1024 * 1024));
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "too_large", msg)
}

fn storage(e: impl std::fmt::Display) -> ApiError {
    tracing::error!("mods storage: {e}");
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable", "The server could not store the file.")
}

/// Keeps a file on its way in, deleted unless it was [`Self::store`]d.
struct Incoming {
    path: PathBuf,
    file: tokio::fs::File,
    hasher: Sha256,
    head: Vec<u8>,
    bytes: u64,
}

impl Incoming {
    async fn new(dir: &FsPath) -> ApiResult<Incoming> {
        tokio::fs::create_dir_all(dir).await.map_err(|e| storage(format!("{}: {e}", dir.display())))?;
        let path = dir.join(format!(".upload-{}.partial", &random_token()[..12]));
        let file = tokio::fs::File::create(&path).await.map_err(|e| storage(format!("{}: {e}", path.display())))?;
        Ok(Incoming { path, file, hasher: Sha256::new(), head: Vec::new(), bytes: 0 })
    }

    async fn write(&mut self, chunk: &[u8]) -> ApiResult<()> {
        self.bytes += chunk.len() as u64;
        if self.bytes > MAX_MOD_BYTES {
            return Err(too_large(MAX_MOD_BYTES));
        }
        self.head.extend(chunk.iter().take(16_usize.saturating_sub(self.head.len())));
        self.hasher.update(chunk);
        self.file.write_all(chunk).await.map_err(storage)
    }

    async fn store(mut self, pool: &PgPool, dir: &FsPath) -> ApiResult<Stored> {
        self.file.flush().await.map_err(storage)?;
        let ext = sniff(&self.head).ok_or_else(|| {
            let msg = "Only .zip, .rar, .7z and .pac files, and PNG, JPEG, GIF and WebP pictures.";
            ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_type", msg)
        })?;
        let picture = PICTURE_EXTS.contains(&ext);
        if picture && self.bytes > MAX_PICTURE_BYTES {
            return Err(too_large(MAX_PICTURE_BYTES));
        }
        let name = format!("{}.{ext}", &hex::encode(std::mem::take(&mut self.hasher).finalize())[..40]);
        // The row first: a file without one would never be swept. (Uploaded again, its day starts anew.)
        sqlx::query(
            "INSERT INTO own_mod_files (name, bytes) VALUES ($1, $2) ON CONFLICT (name) DO UPDATE SET uploaded_at = now()",
        )
        .bind(&name)
        .bind(self.bytes as i64)
        .execute(pool)
        .await?;
        tokio::fs::rename(&self.path, dir.join(&name)).await.map_err(storage)?;
        Ok(Stored { name, bytes: self.bytes, picture })
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        // (Gone already once it is stored.)
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Refuses `more` bytes past `max` for all of them together.
async fn room_for(pool: &PgPool, more: u64, max: u64) -> ApiResult<()> {
    let stored: i64 =
        sqlx::query_scalar("SELECT COALESCE(sum(bytes), 0)::bigint FROM own_mod_files").fetch_one(pool).await?;
    if stored as u64 + more > max {
        let msg = "The server's room for mods is full (MODS_MAX_TOTAL_BYTES).";
        return Err(ApiError::new(StatusCode::INSUFFICIENT_STORAGE, "storage_full", msg));
    }
    Ok(())
}

/// Stores a file of this machine (`pp-admin mods`).
pub async fn store_file(pool: &PgPool, dir: &FsPath, max_total: u64, path: &FsPath) -> ApiResult<Stored> {
    let bytes = tokio::fs::read(path).await.map_err(|e| {
        ApiError::bad_request("invalid", format!("{}: {e}", path.display()))
    })?;
    room_for(pool, bytes.len() as u64, max_total).await?;
    let mut incoming = Incoming::new(dir).await?;
    incoming.write(&bytes).await?;
    incoming.store(pool, dir).await
}

/// `PUT /v1/admin/mods/files`.
pub async fn upload(State(state): State<AppState>, headers: HeaderMap, body: Body) -> ApiResult<Json<Stored>> {
    let admin = require_admin(&state, &headers).await?;
    let declared: Option<u64> =
        headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok());
    if declared.is_some_and(|n| n > MAX_MOD_BYTES) {
        return Err(too_large(MAX_MOD_BYTES));
    }
    room_for(&state.pool, declared.unwrap_or(MAX_MOD_BYTES), state.cfg.mods_max_total_bytes).await?;
    let dir = &state.cfg.mods_dir;
    let mut incoming = Incoming::new(dir).await?;
    let mut stream = std::pin::pin!(body.into_data_stream());
    while let Some(chunk) = std::future::poll_fn(|cx| futures_core::Stream::poll_next(stream.as_mut(), cx)).await {
        // (The body limit layer ends the stream with an error past its limit.)
        incoming.write(&chunk.map_err(|_| too_large(MAX_MOD_BYTES))?).await?;
    }
    let stored = incoming.store(&state.pool, dir).await?;
    tracing::info!(uid = %admin.uid, name = %stored.name, bytes = stored.bytes, "mod file uploaded");
    Ok(Json(stored))
}

/// `text` without control characters, but line breaks where `lines`, trimmed. An error past `max` characters.
fn clean(what: &str, text: &str, max: usize, lines: bool) -> ApiResult<String> {
    let text: String = text.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || (lines && *c == '\n')).collect();
    let text = text.trim();
    if text.chars().count() > max {
        return Err(ApiError::bad_request("invalid", format!("{what} is at most {max} characters.")));
    }
    Ok(text.to_owned())
}

impl Edit {
    /// The fields as they are kept, or what is wrong with them.
    fn checked(self) -> ApiResult<Edit> {
        let text = |what: &str, v: Option<String>, max, lines| v.map(|v| clean(what, &v, max, lines)).transpose();
        let invalid = |msg: &str| Err(ApiError::bad_request("invalid", msg));
        let out = Edit {
            name: text("The name", self.name, MAX_NAME, false)?,
            author: text("The author", self.author, MAX_AUTHOR, false)?,
            author_page: text("The link", self.author_page, MAX_LINK, false)?,
            description: text("The description", self.description, MAX_TEXT, true)?,
            credits: text("The credits", self.credits, MAX_TEXT, true)?,
            file: match self.file {
                Some(f) => Some(NewFile { name: clean("The file's name", &f.name, 200, false)?, ..f }),
                None => None,
            },
            ..self
        };
        if out.name.as_deref() == Some("") {
            return invalid("It needs a name.");
        }
        if out.author_page.as_deref().is_some_and(|l| !l.is_empty() && !l.starts_with("https://")) {
            return invalid("The link starts with https://.");
        }
        if out.fighter.is_some_and(|f| !(0..=255).contains(&f)) {
            return invalid("There is no such fighter.");
        }
        if let Some(f) = &out.file {
            let counted = f.online >= 0 && f.offline >= 0 && i64::from(f.online) + i64::from(f.offline) <= i64::from(f.costumes);
            if !is_stored(&f.stored, &MOD_EXTS) || f.name.is_empty() || !counted {
                return invalid("That is not a mod's file.");
            }
        }
        if let Some(p) = &out.pictures {
            if p.len() > MAX_PICTURES {
                return invalid("That is too many pictures.");
            }
            if !p.iter().all(|n| is_stored(n, &PICTURE_EXTS)) {
                return invalid("That is not a picture.");
            }
        }
        Ok(out)
    }

    /// The bytes of its file, which must be stored, as its pictures must.
    async fn stored_bytes(&self, pool: &PgPool) -> ApiResult<Option<i64>> {
        let names: Vec<&String> = self.pictures.iter().flatten().chain(self.file.iter().map(|f| &f.stored)).collect();
        // (Kept from the sweep while the mod is being written.)
        let had: Vec<(String, i64)> =
            sqlx::query_as("UPDATE own_mod_files SET uploaded_at = now() WHERE name = ANY($1) RETURNING name, bytes")
                .bind(names.iter().map(|n| n.as_str()).collect::<Vec<_>>())
                .fetch_all(pool)
                .await?;
        let bytes = |name: &String| had.iter().find(|(n, _)| n == name).map(|(_, b)| *b);
        if names.iter().any(|n| bytes(n).is_none()) {
            return Err(ApiError::bad_request("missing_file", "The file is not on the server. Upload it again."));
        }
        Ok(self.file.as_ref().and_then(|f| bytes(&f.stored)))
    }
}

/// Every mod, the newest first; without `hidden`, those that are not.
pub async fn all(pool: &PgPool, hidden: bool) -> sqlx::Result<Vec<OwnMod>> {
    sqlx::query_as(&format!("SELECT {COLUMNS} FROM own_mods WHERE $1 OR NOT hidden ORDER BY added_at DESC, id DESC"))
        .bind(hidden)
        .fetch_all(pool)
        .await
}

pub async fn add(pool: &PgPool, actor: &str, edit: Edit) -> ApiResult<OwnMod> {
    let edit = edit.checked()?;
    let (Some(name), Some(fighter), Some(file)) = (&edit.name, edit.fighter, &edit.file) else {
        return Err(ApiError::bad_request("invalid", "It needs a name, a fighter and a file."));
    };
    let bytes = edit.stored_bytes(pool).await?;
    let added: OwnMod = sqlx::query_as(&format!(
        "INSERT INTO own_mods (fighter, name, author, author_page, description, credits, nsfw, hidden, unverified,
                               costumes, online, offline, file, file_name, file_bytes, pictures, added_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17) RETURNING {COLUMNS}"
    ))
    .bind(fighter)
    .bind(name)
    .bind(edit.author.as_deref().unwrap_or_default())
    .bind(edit.author_page.as_deref().unwrap_or_default())
    .bind(edit.description.as_deref().unwrap_or_default())
    .bind(edit.credits.as_deref().unwrap_or_default())
    .bind(edit.nsfw.unwrap_or(false))
    .bind(edit.hidden.unwrap_or(false))
    .bind(edit.unverified.unwrap_or(false))
    .bind(file.costumes)
    .bind(file.online)
    .bind(file.offline)
    .bind(&file.stored)
    .bind(&file.name)
    .bind(bytes.unwrap_or(0))
    .bind(edit.pictures.clone().unwrap_or_default())
    .bind(actor)
    .fetch_one(pool)
    .await?;
    store::audit(pool, actor, "mod.add", Some(&added.id.to_string()), json!(edit)).await?;
    Ok(added)
}

/// Changes what `edit` has of mod `id`. None: there is no such mod.
pub async fn change(pool: &PgPool, actor: &str, id: i64, edit: Edit) -> ApiResult<Option<OwnMod>> {
    let edit = edit.checked()?;
    let bytes = edit.stored_bytes(pool).await?;
    let file = edit.file.as_ref();
    let changed: Option<OwnMod> = sqlx::query_as(&format!(
        "UPDATE own_mods SET
                fighter = COALESCE($2, fighter), name = COALESCE($3, name), author = COALESCE($4, author),
                author_page = COALESCE($5, author_page), description = COALESCE($6, description),
                credits = COALESCE($7, credits), nsfw = COALESCE($8, nsfw), hidden = COALESCE($9, hidden),
                unverified = COALESCE($10, unverified), costumes = COALESCE($11, costumes),
                online = COALESCE($12, online), offline = COALESCE($13, offline),
                refreshed_at = CASE WHEN $14 IS NULL OR $14 = file THEN refreshed_at ELSE now() END,
                file = COALESCE($14, file), file_name = COALESCE($15, file_name),
                file_bytes = COALESCE($16, file_bytes), pictures = COALESCE($17, pictures), updated_at = now()
          WHERE id = $1 RETURNING {COLUMNS}"
    ))
    .bind(id)
    .bind(edit.fighter)
    .bind(edit.name.as_deref())
    .bind(edit.author.as_deref())
    .bind(edit.author_page.as_deref())
    .bind(edit.description.as_deref())
    .bind(edit.credits.as_deref())
    .bind(edit.nsfw)
    .bind(edit.hidden)
    .bind(edit.unverified)
    .bind(file.map(|f| f.costumes))
    .bind(file.map(|f| f.online))
    .bind(file.map(|f| f.offline))
    .bind(file.map(|f| f.stored.as_str()))
    .bind(file.map(|f| f.name.as_str()))
    .bind(bytes)
    .bind(edit.pictures.as_deref())
    .fetch_optional(pool)
    .await?;
    if changed.is_some() {
        store::audit(pool, actor, "mod.change", Some(&id.to_string()), json!(edit)).await?;
    }
    Ok(changed)
}

/// Deletes mod `id` for good (its files go with the next [`sweep`]): what it was.
pub async fn remove(pool: &PgPool, actor: &str, id: i64) -> sqlx::Result<Option<OwnMod>> {
    let gone: Option<OwnMod> =
        sqlx::query_as(&format!("DELETE FROM own_mods WHERE id = $1 RETURNING {COLUMNS}")).bind(id).fetch_optional(pool).await?;
    if let Some(m) = &gone {
        store::audit(pool, actor, "mod.delete", Some(&id.to_string()), json!(m)).await?;
    }
    Ok(gone)
}

/// Deletes the files no mod uses, a day after they were uploaded (a form may still be open with them).
pub async fn sweep(pool: &PgPool, dir: &FsPath) -> sqlx::Result<u64> {
    let names: Vec<String> = sqlx::query_scalar(
        "DELETE FROM own_mod_files f
          WHERE f.uploaded_at < now() - interval '1 day'
            AND NOT EXISTS (SELECT 1 FROM own_mods m WHERE m.file = f.name OR f.name = ANY(m.pictures))
      RETURNING f.name",
    )
    .fetch_all(pool)
    .await?;
    for name in &names {
        if let Err(e) = tokio::fs::remove_file(dir.join(name)).await {
            tracing::warn!("{name}: {e}");
        }
    }
    Ok(names.len() as u64)
}

/// [`sweep`]s every six hours.
pub async fn sweeper(state: AppState) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(6 * 60 * 60)).await;
        match sweep(&state.pool, &state.cfg.mods_dir).await {
            Ok(0) => {}
            Ok(n) => tracing::info!("{n} unused mod files deleted"),
            Err(e) => tracing::warn!("deleting unused mod files failed: {e}"),
        }
    }
}

// ---------------------------------------------------------------- the calls

/// `GET /v1/mods`.
pub async fn list(State(state): State<AppState>) -> ApiResult<Response> {
    let mods = all(&state.pool, false).await?;
    Ok(([(header::CACHE_CONTROL, "public, max-age=30")], Json(Mods { mods })).into_response())
}

/// `GET /v1/admin/mods`: the hidden ones too.
pub async fn admin_list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Mods>> {
    require_admin(&state, &headers).await?;
    Ok(Json(Mods { mods: all(&state.pool, true).await? }))
}

/// `POST /v1/admin/mods`.
pub async fn admin_add(State(state): State<AppState>, headers: HeaderMap, Json(edit): Json<Edit>) -> ApiResult<Json<OwnMod>> {
    let admin = require_admin(&state, &headers).await?;
    Ok(Json(add(&state.pool, &actor(&admin), edit).await?))
}

/// `PUT /v1/admin/mods/{id}`.
pub async fn admin_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(edit): Json<Edit>,
) -> ApiResult<Json<OwnMod>> {
    let admin = require_admin(&state, &headers).await?;
    change(&state.pool, &actor(&admin), id, edit).await?.map(Json).ok_or_else(ApiError::not_found)
}

/// `DELETE /v1/admin/mods/{id}`.
pub async fn admin_remove(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let admin = require_admin(&state, &headers).await?;
    remove(&state.pool, &actor(&admin), id).await?.map(|_| StatusCode::NO_CONTENT).ok_or_else(ApiError::not_found)
}

async fn serve(dir: &FsPath, name: &str, req: Request, cache: &'static str) -> Response {
    match tower_http::services::ServeFile::new(dir.join(name)).try_call(req).await {
        Ok(resp) => {
            let ok = resp.status().is_success();
            let mut resp = resp.map(Body::new);
            if ok {
                resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
            }
            resp.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            resp
        }
        Err(e) => {
            tracing::error!("mod file {name}: {e}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// `GET /v1/mods/pictures/{name}`.
pub async fn picture(State(state): State<AppState>, Path(name): Path<String>, req: Request) -> Response {
    if !is_stored(&name, &PICTURE_EXTS) {
        return StatusCode::NOT_FOUND.into_response();
    }
    serve(&state.cfg.mods_dir, &name, req, "public, max-age=31536000, immutable").await
}

/// `GET /v1/mods/{id}/{file name}`: the mod's file as it is now, whatever the name says (the launcher tells an archive by
/// it). A download that goes on where it broke off (`Range`) is not counted again.
pub async fn download(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Path((id, _)): Path<(i64, String)>,
    req: Request,
) -> ApiResult<Response> {
    let ip = ip_key(client_ip(&state, req.headers(), peer));
    limit(&state, |l, now| l.mod_download_ip.check(&ip, now)).map_err(ApiError::rate_limited)?;
    let counts = req.method() == Method::GET && !req.headers().contains_key(header::RANGE);
    let file: Option<String> =
        sqlx::query_scalar("UPDATE own_mods SET downloads = downloads + $2 WHERE id = $1 AND NOT hidden RETURNING file")
            .bind(id)
            .bind(i64::from(counts))
            .fetch_optional(&state.pool)
            .await?;
    let file = file.ok_or_else(ApiError::not_found)?;
    Ok(serve(&state.cfg.mods_dir, &file, req, "private, no-cache").await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_told_by_how_they_start() {
        for (head, ext) in [
            (&b"PK\x03\x04...."[..], "zip"),
            (b"Rar!\x1a\x07\x01\x00", "rar"),
            (b"7z\xbc\xaf\x27\x1c\x00\x04", "7z"),
            (b"ARC\0\x01\x01", "pac"),
            (b"\x89PNG\r\n\x1a\n", "png"),
            (b"\xff\xd8\xff\xe0", "jpg"),
            (b"RIFF\0\0\0\0WEBPVP8 ", "webp"),
        ] {
            assert_eq!(sniff(head), Some(ext));
        }
        for head in [&b"MZ\x90\x00"[..], b"<svg xmlns=", b"<html>", b"RIFF\0\0\0\0WAVE", b"PK", b""] {
            assert_eq!(sniff(head), None, "{head:?}");
        }
    }

    #[test]
    fn a_stored_name_is_a_hash_and_a_type() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert!(is_stored(&format!("{sha}.zip"), &MOD_EXTS));
        for name in [format!("{sha}.zip"), format!("{sha}.svg"), "../../etc/passwd.png".into(), format!("{}.png", &sha[1..])] {
            assert!(!is_stored(&name, &PICTURE_EXTS), "{name}");
        }
    }

    #[test]
    fn what_an_admin_writes_is_checked() {
        let of = |json: serde_json::Value| serde_json::from_value::<Edit>(json).unwrap().checked();
        let ok = of(json!({ "name": "  Gold\u{7} Mario ", "description": "One.\r\nTwo.\n" })).unwrap();
        assert_eq!((ok.name.as_deref(), ok.description.as_deref()), (Some("Gold Mario"), Some("One.\nTwo.")));
        let file = |online: i32| json!({ "file": { "stored": format!("{}.zip", "a".repeat(40)), "name": "a.zip", "costumes": 2, "online": online, "offline": 0 } });
        assert!(of(file(2)).is_ok());
        for bad in [json!({ "name": " " }), json!({ "authorPage": "javascript:alert(1)" }), json!({ "fighter": 256 }), json!({ "pictures": ["a.png"] }), file(3)] {
            assert!(of(bad.clone()).is_err(), "{bad}");
        }
    }
}
