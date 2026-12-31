//! Notifications an admin sends to every launcher (`docs/social-protocol.md` §11): `pp-admin notify` and the
//! launcher's Admin window (`POST /v1/admin/notices`) write one to `notices`; [`watcher`] reads the table every
//! [`POLL`] and the social hub sends what is new as `notice {notice}` and what was withdrawn as `notice-gone {id}`.
//! A launcher that connects within [`SHOW_FOR_HOURS`] of one gets it in its `welcome`, so players who open the
//! launcher later see it too. The launcher shows each until its player closes it, and remembers which were closed.

use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::admin::{actor, require_admin};
use crate::error::{ApiError, ApiResult};
use crate::store;
use crate::AppState;

/// Longest text, in code points.
pub const MAX_CHARS: usize = 1000;
/// Launchers that open this long after one was sent still get it.
pub const SHOW_FOR_HOURS: i32 = 12;
/// How often [`watcher`] reads the table.
pub const POLL: Duration = Duration::from_secs(2);

/// A notification, as launchers get it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Notice {
    pub id: i64,
    pub text: String,
    pub sound: bool,
    /// RFC 3339.
    pub at: String,
    /// RFC 3339: a `welcome` after this no longer lists it. One missing from a `welcome` before this was withdrawn.
    pub until: String,
}

type Row = (i64, String, bool, DateTime<Utc>, DateTime<Utc>);

const COLUMNS: &str = "id, text, sound, created_at, show_until";

fn notice((id, text, sound, at, until): Row) -> Notice {
    let time = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Millis, true);
    Notice { id, text, sound, at: time(at), until: time(until) }
}

/// The text as it is sent: no spaces around it, no control characters but line breaks, none that turn the text's
/// direction around. `Err` (to show) when nothing is left or it is too long.
pub fn clean(text: &str) -> Result<String, String> {
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')))
        .collect();
    let text = text.trim();
    let visible = |c: char| !c.is_whitespace() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}');
    if !text.chars().any(visible) {
        return Err("The notification is empty.".into());
    }
    let n = text.chars().count();
    if n > MAX_CHARS {
        return Err(format!("The notification is too long ({n} characters, at most {MAX_CHARS})."));
    }
    Ok(text.to_string())
}

/// Sends a notification ([`clean`]ed text) to every launcher; audit `notice.send`. accounts picks it up within [`POLL`].
pub async fn send(pool: &PgPool, actor: &str, text: &str, sound: bool) -> sqlx::Result<Notice> {
    let row: Row = sqlx::query_as(&format!(
        "INSERT INTO notices (text, sound, show_until, sent_by)
         VALUES ($1, $2, now() + make_interval(hours => $3), $4) RETURNING {COLUMNS}"
    ))
    .bind(text)
    .bind(sound)
    .bind(SHOW_FOR_HOURS)
    .bind(actor)
    .fetch_one(pool)
    .await?;
    let detail = serde_json::json!({"text": text, "sound": sound});
    store::audit(pool, actor, "notice.send", Some(&row.0.to_string()), detail).await?;
    Ok(notice(row))
}

/// Takes a notification back from every launcher; audit `notice.withdraw`. Its text, or `None` when there is no such
/// one (or it was withdrawn before).
pub async fn withdraw(pool: &PgPool, actor: &str, id: i64) -> sqlx::Result<Option<String>> {
    let text: Option<String> = sqlx::query_scalar(
        "UPDATE notices SET withdrawn_at = now() WHERE id = $1 AND withdrawn_at IS NULL RETURNING text",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    if text.is_some() {
        store::audit(pool, actor, "notice.withdraw", Some(&id.to_string()), serde_json::json!({})).await?;
    }
    Ok(text)
}

/// The notifications a launcher that connects now gets, oldest first.
pub async fn current(pool: &PgPool) -> sqlx::Result<Vec<Notice>> {
    let rows: Vec<Row> = sqlx::query_as(&format!(
        "SELECT {COLUMNS} FROM notices WHERE withdrawn_at IS NULL AND show_until > now() ORDER BY id"
    ))
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(notice).collect())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendReq {
    pub text: String,
    #[serde(default)]
    pub sound: bool,
}

#[derive(Debug, Serialize)]
pub struct Sent {
    pub notice: Notice,
}

/// `POST /v1/admin/notices {text, sound?}` → `{notice}`: a notification to every launcher, from an admin's launcher
/// (403 `not_admin` for anyone else, the Discord bot too). 400 `invalid` for an empty or too long text.
pub async fn post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SendReq>,
) -> ApiResult<Json<Sent>> {
    let admin = require_admin(&state, &headers).await?;
    let text = clean(&req.text).map_err(|e| ApiError::bad_request("invalid", e))?;
    let notice = send(&state.pool, &actor(&admin), &text, req.sound).await?;
    tracing::info!(uid = %admin.uid, id = notice.id, sound = notice.sound, "notification sent to every launcher");
    Ok(Json(Sent { notice }))
}

/// The current ones for the first launchers' `welcome`, before accounts serves: a restart sends nobody an old one anew.
pub async fn restore(state: &AppState) {
    match current(&state.pool).await {
        Ok(notices) => state.social.restore_notices(notices),
        Err(e) => tracing::warn!("reading the notifications failed: {e}"),
    }
}

/// Reads the table every [`POLL`] and passes what changed to the launchers.
pub async fn watcher(state: AppState) {
    loop {
        tokio::time::sleep(POLL).await;
        match tokio::time::timeout(Duration::from_secs(10), current(&state.pool)).await {
            Ok(Ok(notices)) => state.social.update_notices(notices, Utc::now()),
            Ok(Err(e)) => tracing::warn!("reading the notifications failed: {e}"),
            Err(_) => tracing::warn!("reading the notifications timed out"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed_and_never_empty() {
        assert_eq!(
            clean("  Bracket at 6!\r\nhttps://brawlonline.net/r/KFQBTR \n").unwrap(),
            "Bracket at 6!\nhttps://brawlonline.net/r/KFQBTR"
        );
        assert_eq!(clean("a\u{7}b\u{202e}c").unwrap(), "abc");
        for empty in ["", "  \n\t ", "\u{200b}", "\u{7}"] {
            assert!(clean(empty).is_err(), "{empty:?}");
        }
        assert!(clean(&"é".repeat(MAX_CHARS)).is_ok());
        assert!(clean(&"é".repeat(MAX_CHARS + 1)).is_err());
    }
}
