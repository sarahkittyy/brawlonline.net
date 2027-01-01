//! Notifications an admin sends to every launcher, or to one player's (`docs/social-protocol.md` §11): `pp-admin
//! notify` and the launcher's Admin window (`POST /v1/admin/notices`) write one to `notices`; [`watcher`] reads the
//! table every [`POLL`] and the social hub sends what is new as `notice {notice}` and what was withdrawn as
//! `notice-gone {id}`. A launcher that connects within [`SHOW_FOR_HOURS`] of one ([`PLAYER_SHOW_FOR_HOURS`] of its
//! player's own) gets it in its `welcome`, so players who open the launcher later see it too, but not accounts made
//! after it was sent. The launcher shows each until its player closes it (and remembers which were closed) or its time
//! is over (`notice-gone` too).

use std::time::Duration;

use axum::extract::State;
use axum::http::HeaderMap;
use axum::Json;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::admin::{actor, require_admin};
use crate::error::{ApiError, ApiResult};
use crate::store;
use crate::AppState;

/// Longest text, in code points.
pub const MAX_CHARS: usize = 1000;
/// How long after it was sent launchers show one, and those that open get it.
pub const SHOW_FOR_HOURS: i32 = 24;
/// The same for a notification to one player, who may not be on every day.
pub const PLAYER_SHOW_FOR_HOURS: i32 = 7 * 24;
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
    /// RFC 3339: when it goes from every launcher.
    pub until: String,
    /// `at`, to compare with when an account was made.
    #[serde(skip)]
    pub sent: DateTime<Utc>,
    /// The one player whose launcher gets it (not told to launchers); `None`: everyone's.
    #[serde(skip)]
    pub to: Option<Uuid>,
}

impl Notice {
    /// Whether the launcher of `uid`, an account made at `created`, gets it.
    pub fn is_for(&self, uid: &str, created: DateTime<Utc>) -> bool {
        match self.to {
            Some(to) => to.to_string() == uid,
            None => created <= self.sent,
        }
    }
}

type Row = (i64, String, bool, DateTime<Utc>, DateTime<Utc>, Option<Uuid>);

const COLUMNS: &str = "id, text, sound, created_at, show_until, to_uid";

fn notice((id, text, sound, at, until, to): Row) -> Notice {
    let time = |t: DateTime<Utc>| t.to_rfc3339_opts(SecondsFormat::Millis, true);
    Notice { id, text, sound, at: time(at), until: time(until), sent: at, to }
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

/// Sends a notification ([`clean`]ed text) to every launcher, or to the player `to`'s alone; audit `notice.send`.
/// accounts picks it up within [`POLL`].
pub async fn send(pool: &PgPool, actor: &str, text: &str, sound: bool, to: Option<Uuid>) -> sqlx::Result<Notice> {
    let row: Row = sqlx::query_as(&format!(
        "INSERT INTO notices (text, sound, show_until, sent_by, to_uid)
         VALUES ($1, $2, now() + make_interval(hours => $3), $4, $5) RETURNING {COLUMNS}"
    ))
    .bind(text)
    .bind(sound)
    .bind(if to.is_some() { PLAYER_SHOW_FOR_HOURS } else { SHOW_FOR_HOURS })
    .bind(actor)
    .bind(to)
    .fetch_one(pool)
    .await?;
    let mut detail = serde_json::json!({"text": text, "sound": sound});
    if let Some(to) = to {
        detail["to"] = serde_json::json!(to);
    }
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

/// The notifications launchers that connect now get (each only those [for it](Notice::is_for)), oldest first.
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
    /// Only this player's launcher (their uid); none: everyone's.
    #[serde(default)]
    pub to: Option<Uuid>,
}

#[derive(Debug, Serialize)]
pub struct Sent {
    pub notice: Notice,
}

/// `POST /v1/admin/notices {text, sound?, to?}` → `{notice}`: a notification to every launcher, or to the player `to`'s
/// (a uid), from an admin's launcher (403 `not_admin` for anyone else, the Discord bot too). 400 `invalid` for an empty
/// or too long text, 404 `not_found` for a uid that is nobody's.
pub async fn post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SendReq>,
) -> ApiResult<Json<Sent>> {
    let admin = require_admin(&state, &headers).await?;
    let text = clean(&req.text).map_err(|e| ApiError::bad_request("invalid", e))?;
    if let Some(to) = req.to {
        if store::user_by_uid(&state.pool, to).await?.is_none() {
            return Err(ApiError::not_found());
        }
    }
    let notice = send(&state.pool, &actor(&admin), &text, req.sound, req.to).await?;
    tracing::info!(uid = %admin.uid, id = notice.id, sound = notice.sound, to = ?notice.to, "notification sent");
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
            Ok(Ok(notices)) => state.social.update_notices(notices),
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
