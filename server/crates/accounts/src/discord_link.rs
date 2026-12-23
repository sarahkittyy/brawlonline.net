//! Discord connect (docs/design/coins-backend.md): players connect their Discord account through
//! Discord's own sign-in, so the Discord bot knows which Brawl Online account a Discord user is (its
//! coin commands, [`crate::coins`]). The profile shows the connected account. A Discord username
//! typed into the profile before (`profiles.discord`; anyone can type anyone's) stays there until
//! its player connects, which replaces it for good: disconnecting leaves no Discord on the profile.
//!
//! Connecting mirrors Twitch's ([`crate::twitch`]): OAuth2's authorization code flow with the
//! `identify` scope only. The launcher asks `POST /v1/me/discord/connect` for an address and opens
//! it in the browser; Discord sends the player back to `GET /v1/discord/callback` with a code and the
//! `state` that names the account; accounts trades the code for a token, reads who signed in
//! (`/users/@me`), revokes the token and keeps the Discord user id, username, display name and
//! avatar hash ([`store_link`]). The launcher sees it in `GET /v1/me/discord`.
//!
//! Without `DISCORD_CLIENT_ID` and `DISCORD_CLIENT_SECRET` connecting answers 503, except on a
//! staging server with `STAGING_FAKE_STATE`, where connecting links a made-up Discord account
//! without Discord ([`fake_user`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Html;
use axum::Json;
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::api::{current_user, limit};
use crate::error::{ApiError, ApiResult};
use crate::AppState;

/// How long a connect's `state` waits for Discord to send the player back.
const CONNECT_TTL: Duration = Duration::from_secs(15 * 60);
/// Pending connects kept at most (each is a few dozen bytes; old ones go first).
const MAX_CONNECTS: usize = 10_000;
/// One Discord call's time limit.
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Who signed in, as `/users/@me` answers (the fields kept).
#[derive(Debug, Clone, Deserialize)]
pub struct DiscordUser {
    pub id: String,
    pub username: String,
    #[serde(default)]
    pub global_name: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenAnswer {
    access_token: String,
}

/// The pending Discord connects of one accounts process.
pub struct DiscordHub {
    http: reqwest::Client,
    /// A connect's `state` -> the account and when it was asked.
    connects: Mutex<HashMap<String, (Uuid, Instant)>>,
}

impl Default for DiscordHub {
    fn default() -> Self {
        DiscordHub {
            // Discord asks API clients to name themselves.
            http: reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .user_agent(concat!("BrawlOnline-accounts (https://brawlonline.net, ", env!("CARGO_PKG_VERSION"), ")"))
                .build()
                .unwrap_or_default(),
            connects: Mutex::new(HashMap::new()),
        }
    }
}

impl DiscordHub {
    /// A new connect for `uid`: its `state`.
    fn start_connect(&self, uid: Uuid, now: Instant) -> String {
        let mut bytes = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut bytes);
        let state = hex::encode(bytes);
        let mut connects = self.connects.lock().unwrap();
        connects.retain(|_, (_, at)| now.duration_since(*at) < CONNECT_TTL);
        if connects.len() >= MAX_CONNECTS {
            if let Some(oldest) = connects.iter().min_by_key(|(_, (_, at))| *at).map(|(k, _)| k.clone()) {
                connects.remove(&oldest);
            }
        }
        connects.insert(state.clone(), (uid, now));
        state
    }

    /// The account a callback's `state` belongs to (once: the state is used up).
    fn finish_connect(&self, state: &str, now: Instant) -> Option<Uuid> {
        let (uid, at) = self.connects.lock().unwrap().remove(state)?;
        (now.duration_since(at) < CONNECT_TTL).then_some(uid)
    }
}

/// Whether this server talks to Discord (both keys set).
pub fn enabled(state: &AppState) -> bool {
    let d = &state.cfg.discord;
    d.discord_client_id.as_deref().is_some_and(|s| !s.is_empty())
        && d.discord_client_secret.as_ref().is_some_and(|s| !s.is_empty())
}

/// Connecting without Discord: only a staging server with its fake state, never production.
fn fake_connects(state: &AppState) -> bool {
    !enabled(state) && crate::staging_fake::active()
}

fn redirect_uri(state: &AppState) -> String {
    format!("{}/v1/discord/callback", state.cfg.public_base_url.trim_end_matches('/'))
}

/// `GET /v1/me/discord`: the account's connected Discord account, and whether this server can
/// connect one.
pub async fn me(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    let linked: Option<(String, String, Option<String>, Option<String>)> =
        sqlx::query_as("SELECT discord_id, username, global_name, avatar FROM discord_links WHERE uid = $1")
            .bind(user.uid)
            .fetch_optional(&state.pool)
            .await?;
    Ok(Json(json!({
        "available": enabled(&state) || fake_connects(&state),
        "linked": linked.map(|(id, username, global_name, avatar)| json!({
            "id": id, "username": username, "globalName": global_name, "avatar": avatar,
        })),
    })))
}

/// `POST /v1/me/discord/connect`: the Discord sign-in address for the launcher to open.
/// 403 `socials_locked` while an admin has locked the account's socials (`pp-admin user lock-socials`),
/// as for Twitch.
pub async fn connect(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<serde_json::Value>> {
    let user = current_user(&state, &headers).await?;
    if user.socials_locked_at.is_some() {
        return Err(ApiError::forbidden(
            "socials_locked",
            "Your social accounts can't be changed. Contact the admins.",
        ));
    }
    limit(&state, |l, now| l.profile_edit.check(&user.uid, now)).map_err(ApiError::rate_limited)?;
    let now = Instant::now();
    if fake_connects(&state) {
        let s = state.discord.start_connect(user.uid, now);
        let url = reqwest::Url::parse_with_params(&redirect_uri(&state), &[("code", "staging"), ("state", &s)])
            .map_err(ApiError::internal)?;
        return Ok(Json(json!({"url": url.as_str()})));
    }
    if !enabled(&state) {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "discord_off",
            "Discord isn't set up on this server.",
        ));
    }
    let s = state.discord.start_connect(user.uid, now);
    let d = &state.cfg.discord;
    let url = reqwest::Url::parse_with_params(
        &format!("{}/authorize", d.discord_auth_url.trim_end_matches('/')),
        &[
            ("client_id", d.discord_client_id.as_deref().unwrap_or("")),
            ("redirect_uri", &redirect_uri(&state)),
            ("response_type", "code"),
            ("scope", "identify"),
            ("state", &s),
            // Discord's consent screen every time, rather than straight back for a player who agreed before.
            ("prompt", "consent"),
        ],
    )
    .map_err(ApiError::internal)?;
    Ok(Json(json!({"url": url.as_str()})))
}

/// `DELETE /v1/me/discord`: the account's Discord account is no longer connected nor on its profile
/// (one an older launcher typed meanwhile goes too; the balance stays with the account).
pub async fn disconnect(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    let mut tx = state.pool.begin().await?;
    let gone = sqlx::query("DELETE FROM discord_links WHERE uid = $1").bind(user.uid).execute(&mut *tx).await?;
    if gone.rows_affected() > 0 {
        forget_typed(&mut tx, user.uid).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

/// `GET /v1/discord/callback`: where Discord sends the player back after its sign-in. A plain page;
/// the launcher notices the connection by itself.
pub async fn callback(State(state): State<AppState>, Query(q): Query<CallbackQuery>) -> (StatusCode, Html<String>) {
    const TITLE: &str = "Discord";
    let failed = |status: StatusCode| (status, crate::pages::page(TITLE, "<p>Not connected.</p>"));
    let Some(uid) = state.discord.finish_connect(&q.state, Instant::now()) else {
        return failed(StatusCode::BAD_REQUEST);
    };
    if !q.error.is_empty() || q.code.is_empty() {
        return failed(StatusCode::OK);
    }
    // Locked by an admin since the sign-in began.
    match crate::store::user_by_uid(&state.pool, uid).await {
        Ok(Some(u)) if u.socials_locked_at.is_none() => {}
        Ok(_) => return failed(StatusCode::FORBIDDEN),
        Err(e) => {
            tracing::warn!(%uid, "reading the account for a discord connect failed: {e}");
            return failed(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    let who =
        if fake_connects(&state) { fake_user(&state.pool, uid).await } else { sign_in_user(&state, &q.code).await };
    let who = match who {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!(%uid, "discord connect failed: {e:#}");
            return failed(StatusCode::BAD_GATEWAY);
        }
    };
    if let Err(e) = store_link(&state.pool, uid, &who).await {
        tracing::warn!(%uid, "storing the discord link failed: {e}");
        return failed(StatusCode::INTERNAL_SERVER_ERROR);
    }
    tracing::info!(%uid, discord = %who.id, "discord connected");
    (StatusCode::OK, crate::pages::page(TITLE, "<p>You're connected!</p>"))
}

/// The Discord account that signed in: the code traded for a token, `/users/@me`, the token revoked
/// (it is never kept).
async fn sign_in_user(state: &AppState, code: &str) -> anyhow::Result<DiscordUser> {
    let d = &state.cfg.discord;
    let client_id = d.discord_client_id.as_deref().unwrap_or("");
    let client_secret = d.discord_client_secret.as_ref().map(|s| s.expose()).unwrap_or("");
    let api = d.discord_api_url.trim_end_matches('/');
    let http = &state.discord.http;
    let token: TokenAnswer = http
        .post(format!("{api}/oauth2/token"))
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("code", code),
            ("grant_type", "authorization_code"),
            ("redirect_uri", &redirect_uri(state)),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let user: Result<DiscordUser, reqwest::Error> = async {
        http.get(format!("{api}/users/@me"))
            .bearer_auth(&token.access_token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
    }
    .await;
    let _ = http
        .post(format!("{api}/oauth2/token/revoke"))
        .form(&[
            ("client_id", client_id),
            ("client_secret", client_secret),
            ("token", &token.access_token),
            ("token_type_hint", "access_token"),
        ])
        .send()
        .await;
    let user = user?;
    anyhow::ensure!(
        !user.id.is_empty() && user.id.len() <= 32 && user.id.bytes().all(|b| b.is_ascii_digit()),
        "discord answered an odd user id {:?}",
        user.id
    );
    Ok(user)
}

/// Staging's stand-in for Discord's sign-in: the profile's typed Discord username (or the display
/// name) as the Discord account.
async fn fake_user(pool: &PgPool, uid: Uuid) -> anyhow::Result<DiscordUser> {
    let (name, handle): (String, Option<String>) = sqlx::query_as(
        "SELECT u.display_name, p.discord FROM users u LEFT JOIN profiles p ON p.uid = u.uid WHERE u.uid = $1",
    )
    .bind(uid)
    .fetch_one(pool)
    .await?;
    let username = handle
        .unwrap_or_else(|| name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.').collect())
        .to_lowercase();
    Ok(DiscordUser { id: format!("staging-{uid}"), username, global_name: Some(name), avatar: None })
}

/// Empties the profile's typed Discord username: the connection takes its place.
async fn forget_typed(tx: &mut sqlx::PgConnection, uid: Uuid) -> sqlx::Result<()> {
    sqlx::query("UPDATE profiles SET discord = NULL, updated_at = now() WHERE uid = $1 AND discord IS NOT NULL")
        .bind(uid)
        .execute(tx)
        .await?;
    Ok(())
}

/// Keeps `uid`'s Discord account (moved from another Brawl Online account that had it), in place of
/// the profile's typed Discord username.
pub async fn store_link(pool: &PgPool, uid: Uuid, who: &DiscordUser) -> sqlx::Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM discord_links WHERE discord_id = $1 AND uid <> $2")
        .bind(&who.id)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO discord_links (uid, discord_id, username, global_name, avatar) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (uid) DO UPDATE SET discord_id = $2, username = $3, global_name = $4, avatar = $5,
                                         linked_at = now()",
    )
    .bind(uid)
    .bind(&who.id)
    .bind(&who.username)
    .bind(&who.global_name)
    .bind(&who.avatar)
    .execute(&mut *tx)
    .await?;
    forget_typed(&mut tx, uid).await?;
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connect_state_is_used_once_and_runs_out() {
        let hub = DiscordHub::default();
        let uid = Uuid::new_v4();
        let now = Instant::now();
        let s = hub.start_connect(uid, now);
        assert_eq!(s.len(), 48);
        assert_eq!(hub.finish_connect(&s, now), Some(uid));
        assert_eq!(hub.finish_connect(&s, now), None, "used up");
        let s = hub.start_connect(uid, now);
        assert_eq!(hub.finish_connect(&s, now + CONNECT_TTL), None, "too late");
        assert_eq!(hub.finish_connect("nope", now), None);
    }
}
