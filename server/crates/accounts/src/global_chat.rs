//! The launchers' global chat (`docs/design/global-chat.md`): one room-wide chat under the
//! launcher's online list. Lines are plaintext (not end-to-end encrypted, like spectator chat),
//! sent with `POST /v1/social/chat` and delivered on every launcher's social stream as
//! `chat {line}`; `chat-delete {id}` takes one back. The hub ([`crate::social::SocialHub`]) keeps
//! the last [`CHAT_HISTORY`] lines for a new stream's `welcome`; `global_chat_lines` keeps every
//! line a week (Sarah: "we should not store endless chat history, but we should store maybe the
//! last week"), for moderation and for `GET /v1/social/chat?before=`, which a launcher reads as
//! its player scrolls up.
//!
//! Moderation (Sarah's board, 2026-12-02):
//! - Every line goes through the name filter ([`crate::slur_filter`], [`What::ChatMessage`])
//!   before anyone sees it, for at most [`FILTER_WAIT`]. A flagged line goes nowhere and the
//!   author's launcher drops it too (`422 filtered`). When the model is slower than that, the
//!   line goes out and is deleted for everyone if the answer comes back flagged. Nobody is ever
//!   muted for it.
//! - A muted author (`pp-admin mute`, the launcher's Mute) is shadow-muted: only their own
//!   launcher gets their lines.
//! - An admin deletes any line (`DELETE /v1/admin/chat/{id}`): it disappears for everyone.

use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use common::ratelimit::Window;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::admin::require_admin;
use crate::api::current_user;
use crate::error::{ApiError, ApiResult};
use crate::slur_filter::What;
use crate::store;
use crate::AppState;

/// Lines the hub keeps for a new stream's `welcome`.
pub const CHAT_HISTORY: usize = 50;
/// Lines per account, as the DMs and spectator chat allow.
pub const CHAT_WINDOWS: [Window; 2] =
    [Window::new(5, Duration::from_secs(5)), Window::new(30, Duration::from_secs(60))];
/// How long a line waits for the name filter's answer before it goes out unchecked.
pub const FILTER_WAIT: Duration = Duration::from_millis(1500);
/// How long `global_chat_lines` keeps a line.
pub const KEEP_DAYS: i32 = 7;
/// Lines per page of `GET /v1/social/chat` (and the most a page asks for).
pub const PAGE: i64 = 50;
/// How often [`pruner`] forgets old lines.
const PRUNE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// The audit actor of the filter's deletions, as for names.
const FILTER_ACTOR: &str = "slur-filter";

/// A line as every launcher gets it: its author as the online list shows them, then the text.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalLine {
    pub id: i64,
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    /// Their flag, main (or the icon an admin set) and badges, as beside their name online.
    #[serde(flatten)]
    pub tag: crate::profile::NameTag,
    pub text: String,
    /// RFC 3339.
    pub at: String,
}

#[derive(Debug, Deserialize)]
pub struct ChatBody {
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct ChatSent {
    pub line: GlobalLine,
}

/// What the filter said in time.
enum Screen {
    Clean,
    Flagged(i64),
    /// No answer within [`FILTER_WAIT`]: the check goes on in the background.
    Late(tokio::task::JoinHandle<anyhow::Result<Option<i64>>>),
}

async fn screen(state: &AppState, text: &str) -> Screen {
    let filter = state.slur_filter.clone();
    let owned = text.to_string();
    let mut check = tokio::spawn(async move {
        let set = filter.rules().await?;
        filter.check(&set, What::ChatMessage, &owned).await
    });
    match tokio::time::timeout(FILTER_WAIT, &mut check).await {
        Ok(Ok(Ok(Some(rule)))) => Screen::Flagged(rule),
        Ok(Ok(Ok(None))) => Screen::Clean,
        Ok(Ok(Err(e))) => {
            // The rules or the model failed: the line goes out, as a name is stored unchecked.
            tracing::warn!("slur check of a chat message failed: {e:#}");
            Screen::Clean
        }
        Ok(Err(e)) => {
            tracing::warn!("slur check of a chat message panicked: {e}");
            Screen::Clean
        }
        Err(_) => Screen::Late(check),
    }
}

/// Stores a line; its id and time.
async fn insert(pool: &PgPool, uid: Uuid, text: &str, muted: bool, flagged: bool) -> sqlx::Result<(i64, String)> {
    let (id, at): (i64, chrono::DateTime<chrono::Utc>) = sqlx::query_as(
        "INSERT INTO global_chat_lines (uid, text, muted, flagged, deleted_at, deleted_by)
         VALUES ($1, $2, $3, $4, CASE WHEN $4 THEN now() END, CASE WHEN $4 THEN $5 END)
         RETURNING id, created_at",
    )
    .bind(uid)
    .bind(text)
    .bind(muted)
    .bind(flagged)
    .bind(FILTER_ACTOR)
    .fetch_one(pool)
    .await?;
    Ok((id, at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)))
}

/// The filter's audit row: `pp-admin user slur-log` lists it with the names it replaced.
async fn audit_flag(pool: &PgPool, uid: Uuid, id: i64, text: &str, rule: i64, late: bool) {
    let detail = serde_json::json!({"reason": "slur", "from": text, "line": id, "rule": rule, "late": late});
    if let Err(e) = store::audit(pool, FILTER_ACTOR, "chat.filtered", Some(&uid.to_string()), detail).await {
        tracing::error!("audit of a filtered chat line failed: {e}");
    }
}

/// `POST /v1/social/chat {text}` → `{line}`: a line to the global chat, from a launcher with its
/// social stream open. The text is cleaned as DMs are (at most 100 code points). `422 filtered`
/// when the name filter flags it: the launcher drops the line it showed.
pub async fn send(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ChatBody>,
) -> ApiResult<Json<ChatSent>> {
    let user = current_user(&state, &headers).await?;
    let text = common::chat::clean_text(body.text.as_bytes(), common::chat::MAX_TEXT_CODE_POINTS)
        .ok_or_else(|| ApiError::bad_request("invalid", "Invalid message."))?;
    let uid = user.uid.to_string();
    let member = state.social.chat_author(&uid, Instant::now())?;
    let muted = user.chat_muted_at.is_some();
    let screened = screen(&state, &text).await;
    if let Screen::Flagged(rule) = screened {
        let (id, _) = insert(&state.pool, user.uid, &text, muted, true).await?;
        audit_flag(&state.pool, user.uid, id, &text, rule, false).await;
        tracing::info!(%uid, line = id, rule, "global chat line filtered");
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "filtered", "Message not sent."));
    }
    let (id, at) = insert(&state.pool, user.uid, &text, muted, false).await?;
    let line = GlobalLine {
        id,
        uid,
        display_name: member.display_name,
        connect_code: member.connect_code,
        tag: member.tag,
        text,
        at,
    };
    state.social.chat_send(&line, muted);
    if let Screen::Late(check) = screened {
        let state = state.clone();
        let (author, text) = (user.uid, line.text.clone());
        tokio::spawn(async move {
            match check.await {
                Ok(Ok(Some(rule))) => {
                    let marked = sqlx::query(
                        "UPDATE global_chat_lines SET flagged = true,
                                deleted_at = COALESCE(deleted_at, now()), deleted_by = COALESCE(deleted_by, $2)
                          WHERE id = $1",
                    )
                    .bind(id)
                    .bind(FILTER_ACTOR)
                    .execute(&state.pool)
                    .await;
                    if let Err(e) = marked {
                        tracing::error!(line = id, "marking a filtered chat line failed: {e}");
                    }
                    audit_flag(&state.pool, author, id, &text, rule, true).await;
                    state.social.chat_delete(id);
                    tracing::info!(uid = %author, line = id, rule, "global chat line filtered late, deleted");
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => tracing::warn!("late slur check of a chat message failed: {e:#}"),
                Err(e) => tracing::warn!("late slur check of a chat message panicked: {e}"),
            }
        });
    }
    Ok(Json(ChatSent { line }))
}

/// `DELETE /v1/admin/chat/{id}` → 204: removes a global chat line for everyone (an admin only).
/// 404 `not_found` for a line that isn't kept (older than a week, or never sent).
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let admin = require_admin(&state, &headers).await?;
    let actor = format!("launcher:{}", admin.uid);
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE global_chat_lines SET deleted_at = COALESCE(deleted_at, now()), deleted_by = COALESCE(deleted_by, $2)
          WHERE id = $1 RETURNING uid, text",
    )
    .bind(id)
    .bind(&actor)
    .fetch_optional(&state.pool)
    .await?;
    let Some((author, text)) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "not_found", "That message is gone."));
    };
    store::audit(
        &state.pool,
        &actor,
        "chat.delete",
        Some(&author.to_string()),
        serde_json::json!({"line": id, "text": text}),
    )
    .await?;
    state.social.chat_delete(id);
    Ok(StatusCode::NO_CONTENT)
}

/// Up to `limit` lines everyone saw and nobody deleted, older than line `before` (none: the
/// newest), oldest first, each author named as they are now. Banned players' lines are left out.
pub async fn page(pool: &PgPool, before: Option<i64>, limit: i64) -> sqlx::Result<Vec<GlobalLine>> {
    type Row = (i64, Uuid, String, chrono::DateTime<chrono::Utc>, String, Option<String>);
    let mut rows: Vec<Row> = sqlx::query_as(
        "SELECT l.id, l.uid, l.text, l.created_at, u.display_name, u.connect_code
           FROM global_chat_lines l JOIN users u USING (uid)
          WHERE NOT l.muted AND NOT l.flagged AND l.deleted_at IS NULL
            AND ($1::bigint IS NULL OR l.id < $1)
            AND l.created_at > now() - make_interval(days => $2)
            AND (u.banned_until IS NULL OR u.banned_until < now())
          ORDER BY l.id DESC LIMIT $3",
    )
    .bind(before)
    .bind(KEEP_DAYS)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.reverse();
    let uids: Vec<Uuid> = rows.iter().map(|r| r.1).collect();
    let tags = crate::profile::name_tags(pool, &uids).await?;
    Ok(rows
        .into_iter()
        .map(|(id, uid, text, at, display_name, code)| GlobalLine {
            id,
            uid: uid.to_string(),
            display_name,
            connect_code: code.unwrap_or_default(),
            tag: tags.get(&uid).cloned().unwrap_or_default(),
            text,
            at: at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        })
        .collect())
}

#[derive(Debug, Deserialize)]
pub struct PageQuery {
    /// A line's id: the page before it.
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub lines: Vec<GlobalLine>,
    /// Older lines are kept.
    pub more: bool,
}

/// `GET /v1/social/chat?before=<id>&limit=` → `{lines, more}`: older lines, as the player scrolls
/// up (a logged-in account; at most [`PAGE`] a page, oldest first).
pub async fn history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PageQuery>,
) -> ApiResult<Json<Page>> {
    current_user(&state, &headers).await?;
    let limit = q.limit.unwrap_or(PAGE).clamp(1, PAGE);
    let mut lines = page(&state.pool, q.before, limit + 1).await?;
    let more = lines.len() as i64 > limit;
    if more {
        lines.remove(0);
    }
    Ok(Json(Page { lines, more }))
}

/// Reads the last lines back into the hub (at start-up).
pub async fn restore(state: &AppState) {
    match page(&state.pool, None, CHAT_HISTORY as i64).await {
        Ok(lines) => state.social.chat_restore(lines),
        Err(e) => tracing::error!("reading the global chat's last lines failed: {e:#}"),
    }
}

/// Forgets lines older than [`KEEP_DAYS`], at start-up and every few hours.
pub async fn pruner(pool: PgPool) {
    loop {
        let pruned = sqlx::query("DELETE FROM global_chat_lines WHERE created_at < now() - make_interval(days => $1)")
            .bind(KEEP_DAYS)
            .execute(&pool)
            .await;
        if let Err(e) = pruned {
            tracing::warn!("pruning old global chat lines failed: {e}");
        }
        tokio::time::sleep(PRUNE_EVERY).await;
    }
}
