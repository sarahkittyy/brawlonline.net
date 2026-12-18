//! The launchers' global chat (`docs/design/global-chat.md`): one room-wide chat under the
//! launcher's online list. Lines are plaintext (not end-to-end encrypted, like spectator chat),
//! sent with `POST /v1/social/chat` and delivered on every launcher's social stream as
//! `chat {line}`; `chat-delete {id}` takes one back. The hub ([`crate::social::SocialHub`]) keeps
//! the last [`CHAT_HISTORY`] lines for a new stream's `welcome`; `global_chat_lines` keeps every
//! line a week (no endless history), for moderation and for `GET /v1/social/chat?before=`, which
//! a launcher reads as its player scrolls up.
//!
//! Moderation (2026-12-02):
//! - Every line goes through the name filter ([`crate::slur_filter`], [`What::ChatMessage`])
//!   before anyone sees it, for at most [`FILTER_WAIT`]. A flagged line goes nowhere and the
//!   author's launcher drops it too (`422 filtered`). When the model is slower than that, the
//!   line goes out and is deleted for everyone if the answer comes back flagged. Nobody is ever
//!   muted for it.
//! - A muted author (`pp-admin mute`, the launcher's Mute) is shadow-muted: only their own
//!   launcher gets their lines.
//! - An admin deletes any line (`DELETE /v1/admin/chat/{id}`): it disappears for everyone. So does
//!   a Discord moderator, by deleting the line's message in #logs (the bot calls the same endpoint,
//!   2026-12-04).

use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use common::ratelimit::Window;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::admin::require_moderator;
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

/// `DELETE /v1/admin/chat/{id}` → 204: removes a global chat line for everyone (an admin, or the
/// Discord bot for a moderator). 404 `not_found` for a line that isn't kept (older than a week, or
/// never sent).
pub async fn delete(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    let actor = require_moderator(&state, &headers).await?;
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

#[derive(Debug, Deserialize)]
pub struct ReportBody {
    #[serde(default)]
    pub reason: String,
}

/// `POST /v1/social/chat/{id}/report {reason?}` → 204: a player reports a line (2026-12-04;
/// DMs have their own report, both go to the board's Chat reports).
/// Stored in `chat_reports` as group `global-chat`, the line with up to
/// [`crate::live::REPORT_CONTEXT`] lines everyone saw before it, from accounts' own copy (so every
/// line counts as verified, as for spectator chat), named "name (code): text"; `admin
/// chat-reports` and the board's Chat reports list it. 404 `not_found` for a line that isn't kept
/// or that only its author saw (muted, filtered); 400 for the player's own line.
pub async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<ReportBody>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let gone = || ApiError::new(StatusCode::NOT_FOUND, "not_found", "That message is gone.");
    let author: Option<Uuid> = sqlx::query_scalar(
        "SELECT uid FROM global_chat_lines
          WHERE id = $1 AND NOT muted AND NOT flagged AND created_at > now() - make_interval(days => $2)",
    )
    .bind(id)
    .bind(KEEP_DAYS)
    .fetch_optional(&state.pool)
    .await?;
    let author = author.ok_or_else(gone)?;
    if author == user.uid {
        return Err(crate::social::SocialError::ToSelf.into());
    }
    state.social.report_check(&user.uid.to_string(), Instant::now())?;
    let mut lines: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT l.id, l.text, u.display_name, u.connect_code
           FROM global_chat_lines l JOIN users u USING (uid)
          WHERE l.id <= $1 AND NOT l.muted AND NOT l.flagged AND l.created_at > now() - make_interval(days => $2)
          ORDER BY l.id DESC LIMIT $3",
    )
    .bind(id)
    .bind(KEEP_DAYS)
    .bind(crate::live::REPORT_CONTEXT as i64 + 1)
    .fetch_all(&state.pool)
    .await?;
    lines.reverse();
    let messages: Vec<serde_json::Value> = lines
        .iter()
        .map(|(line, text, name, code)| {
            serde_json::json!({
                "seq": line,
                "text": format!("{name} ({}): {text}", code.as_deref().unwrap_or("-")),
                "raw": hex::encode(text.as_bytes()),
                "sig": "",
                "verified": true,
            })
        })
        .collect();
    let n = messages.len() as i32;
    let row = common::db::NewChatReport {
        reporter: user.uid,
        reported: author,
        group_id: "global-chat".into(),
        reason: common::chat::clean_text(body.reason.as_bytes(), common::chat::MAX_REASON_BYTES).unwrap_or_default(),
        messages: serde_json::Value::Array(messages),
        verified: n,
        total: n,
    };
    common::db::insert_chat_report(&state.pool, &row).await.map_err(|e| {
        tracing::error!("storing a global chat report failed: {e}");
        ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "Couldn't send the report. Try again later.")
    })?;
    tracing::info!(reporter = %user.uid, reported = %author, line = id, "global chat report stored");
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

/// Lines per `GET /v1/bot/chat` (both lists).
const BOT_PAGE: i64 = 100;
/// A line newer than this isn't in the bot's feed yet, so one whose insert commits a moment after
/// a later id's is never skipped by the bot's `after` cursor.
const BOT_SETTLE_SECS: f64 = 2.0;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BotQuery {
    /// Lines with a greater id (none: only the cursors, no lines; the bot's first call).
    pub after: Option<i64>,
    /// Deletions at or after this time (RFC 3339; none: no deletions).
    pub deleted_since: Option<chrono::DateTime<chrono::Utc>>,
}

/// A line as the bot logs it: every line, the muted, flagged and deleted ones too.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BotLine {
    pub id: i64,
    pub uid: String,
    pub display_name: String,
    pub connect_code: String,
    pub text: String,
    pub at: String,
    pub muted: bool,
    pub flagged: bool,
    pub deleted_at: Option<String>,
    /// `slur-filter`, the admin's display name (`launcher:<uid>` when that account is gone), or
    /// `discord:<username>` for a Discord moderator.
    pub deleted_by: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BotFeed {
    /// New lines, oldest first.
    pub lines: Vec<BotLine>,
    /// Lines deleted at or after `deletedSince`, oldest deletion first.
    pub deleted: Vec<BotLine>,
    /// The newest settled line's id: the bot's `after` on its first call.
    pub last_id: i64,
    /// The server's clock, the bot's `deletedSince` on its first call.
    pub now: String,
}

fn rfc3339(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

type BotRow = (
    i64,
    Uuid,
    String,
    chrono::DateTime<chrono::Utc>,
    bool,
    bool,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
);

const BOT_SELECT: &str = "SELECT l.id, l.uid, l.text, l.created_at, l.muted, l.flagged, l.deleted_at, l.deleted_by,
                                 u.display_name, u.connect_code, d.display_name
                            FROM global_chat_lines l JOIN users u USING (uid)
                            LEFT JOIN users d ON l.deleted_by LIKE 'launcher:%'
                                             AND d.uid::text = substr(l.deleted_by, 10)";

fn bot_line(r: BotRow) -> BotLine {
    let (id, uid, text, at, muted, flagged, deleted_at, deleted_by, display_name, code, deleter) = r;
    BotLine {
        id,
        uid: uid.to_string(),
        display_name,
        connect_code: code.unwrap_or_default(),
        text,
        at: rfc3339(at),
        muted,
        flagged,
        deleted_at: deleted_at.map(rfc3339),
        deleted_by: deleter.or(deleted_by),
    }
}

/// Whether `headers` carry the bot's key (`Authorization: Bearer <BOT_FEED_TOKEN>`).
pub(crate) fn is_bot(state: &AppState, headers: &HeaderMap) -> bool {
    bearer_is(state.cfg.bot_feed_token.as_ref(), headers)
}

/// Whether the request's `Authorization: Bearer <key>` is `key` (compared in constant time); false
/// when `key` is unset or empty. The bot's key and the tournament API's token (`crate::tournament`).
pub(crate) fn bearer_is(key: Option<&crate::config::Secret>, headers: &HeaderMap) -> bool {
    use subtle::ConstantTimeEq;
    let Some(key) = key.filter(|k| !k.is_empty()) else {
        return false;
    };
    let given = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or("");
    bool::from(key.expose().as_bytes().ct_eq(given.as_bytes()))
}

/// `GET /v1/bot/chat?after=<id>&deletedSince=<time>` → [`BotFeed`]: the global chat for the
/// Discord bot, which logs every line in #logs (Sarah's board, 2026-12-03). Unlike the
/// launchers' history it has the muted and filtered lines, and deletions with who made them.
/// Only with `BOT_FEED_TOKEN`; 404 for anyone else (and when it is unset).
pub async fn bot_feed(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<BotQuery>,
) -> ApiResult<Json<BotFeed>> {
    if !is_bot(&state, &headers) {
        return Err(ApiError::not_found());
    }
    let (now,): (chrono::DateTime<chrono::Utc>,) = sqlx::query_as("SELECT now()").fetch_one(&state.pool).await?;
    let (last_id,): (i64,) = sqlx::query_as(
        "SELECT COALESCE(max(id), 0) FROM global_chat_lines WHERE created_at < now() - make_interval(secs => $1)",
    )
    .bind(BOT_SETTLE_SECS)
    .fetch_one(&state.pool)
    .await?;
    let lines: Vec<BotRow> = match q.after {
        Some(after) => {
            sqlx::query_as(&format!("{BOT_SELECT} WHERE l.id > $1 AND l.id <= $2 ORDER BY l.id LIMIT {BOT_PAGE}"))
                .bind(after)
                .bind(last_id)
                .fetch_all(&state.pool)
                .await?
        }
        None => Vec::new(),
    };
    let deleted: Vec<BotRow> = match q.deleted_since {
        Some(since) => {
            sqlx::query_as(&format!(
                "{BOT_SELECT} WHERE l.deleted_at >= $1 ORDER BY l.deleted_at, l.id LIMIT {BOT_PAGE}"
            ))
            .bind(since)
            .fetch_all(&state.pool)
            .await?
        }
        None => Vec::new(),
    };
    Ok(Json(BotFeed {
        lines: lines.into_iter().map(bot_line).collect(),
        deleted: deleted.into_iter().map(bot_line).collect(),
        last_id,
        now: rfc3339(now),
    }))
}

/// Lines per `GET /v1/admin/users/{uid}/chat` at most.
const USER_LINES_MAX: i64 = 50;

#[derive(Debug, Deserialize)]
pub struct UserLinesQuery {
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct UserLines {
    /// Newest first.
    pub lines: Vec<BotLine>,
}

/// `GET /v1/admin/users/{uid}/chat?limit=10` → `{lines}`: the account's last global chat lines
/// (kept a week), newest first, the muted, filtered and deleted ones too, as the bot's feed has
/// them (the Discord bot's `/lookup`; an admin or the bot). 404 for a uid that isn't one.
pub async fn user_lines(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(uid): Path<String>,
    Query(q): Query<UserLinesQuery>,
) -> ApiResult<Json<UserLines>> {
    require_moderator(&state, &headers).await?;
    let uid = Uuid::parse_str(&uid).map_err(|_| ApiError::not_found())?;
    let limit = q.limit.unwrap_or(10).clamp(1, USER_LINES_MAX);
    let rows: Vec<BotRow> = sqlx::query_as(&format!("{BOT_SELECT} WHERE l.uid = $1 ORDER BY l.id DESC LIMIT $2"))
        .bind(uid)
        .bind(limit)
        .fetch_all(&state.pool)
        .await?;
    Ok(Json(UserLines { lines: rows.into_iter().map(bot_line).collect() }))
}
