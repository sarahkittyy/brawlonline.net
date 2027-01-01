//! A Brawl Online account's links to its accounts on the tournament platforms
//! (`docs/design/tournaments.md` §6.5, §21): start.gg by OAuth, and parry.gg, which has no login
//! to offer, by the account's own Yes to a request (a parry.gg user typed this account's connect
//! code when signing up for a tournament: `crate::tournaments::platform`).
//!
//! start.gg, from the launcher or the website's page (`brawlonline.net/link/`):
//!
//! 1. It asks for a link (`POST /v1/me/links/startgg`, session) and opens the address it gets in
//!    the browser: `GET /v1/link/startgg/start?t=<ticket>` on this service.
//! 2. That sets the ticket as a cookie and sends the browser to start.gg's consent page.
//! 3. start.gg sends the browser back to `GET /v1/link/startgg/callback?code=...` (the address the
//!    OAuth app is registered with). The ticket says whose link it is: from `state` when start.gg
//!    passes it back (its documentation does not say it does), else from the cookie.
//! 4. accounts trades the code for a token with the app's secret and asks start.gg who that is.
//!    It files nothing yet: it keeps the answer for ten minutes (`platform_link_pending`), gives
//!    the browser a key to it (a cookie) and sends it to the website's page.
//! 5. The page shows both accounts, start.gg's and ours, and asks (`GET`, `POST`, `DELETE
//!    /v1/link/startgg/pending`, known by that key alone: nobody need be logged in there). Approve
//!    files the link, and the launcher hears `{"type": "link", "platform": "startgg"}` on its
//!    social stream. An address someone else sent thus shows whose account it links to first.
//!
//! A link goes only when its account unlinks it. Only the tokens of someone who runs tournaments
//! (`manage`) are kept; a player's says who they are once and is dropped.
//!
//! The tokens are stored encrypted (XChaCha20-Poly1305) under a key derived from the app's
//! secret, which is only in accounts' environment: a copy of the database alone cannot act as
//! anyone on start.gg. An access token lasts a week; [`access_token`] renews one that is about to
//! run out.

use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::header::{COOKIE, LOCATION, SET_COOKIE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::api::current_user;
use crate::config::StartggConfig;
use crate::error::{ApiError, ApiResult};
use crate::pages::page;
use crate::AppState;

pub const STARTGG: &str = "startgg";
pub const PARRY: &str = "parry";
/// What a player grants: who they are on start.gg.
pub const SCOPE_IDENTITY: &str = "user.identity";
/// What someone who runs tournaments there grants on top: seeding and reporting.
pub const SCOPES_MANAGE: &str = "user.identity tournament.manager tournament.reporter";
/// How long the browser has to come back.
const TICKET_MINUTES: i64 = 10;
const COOKIE_NAME: &str = "pp_link";
/// The key to what start.gg said, for the browser that came back with it.
const KEY_COOKIE: &str = "pp_link_key";
/// start.gg would not renew a sign-in: it is asked again after this.
const RENEW_AGAIN_MINUTES: i64 = 15;
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

fn off() -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "link_unavailable", "Linking start.gg is not set up on this server.")
}

/// The app's id and secret, when linking is set up.
fn app(cfg: &StartggConfig) -> Option<(&str, &str)> {
    let secret = cfg.startgg_client_secret.as_ref().filter(|secret| !secret.is_empty())?;
    Some((cfg.startgg_client_id.as_deref().filter(|id| !id.is_empty())?, secret.expose()))
}

/// Where the link's pages are: `STARTGG_CALLBACK_BASE` when set, else `PUBLIC_BASE_URL`.
fn link_base(cfg: &crate::Config) -> &str {
    let base = cfg.startgg_callback_base.as_deref().filter(|base| !base.trim().is_empty());
    base.unwrap_or(&cfg.public_base_url).trim_end_matches('/')
}

/// The redirect URI: what the OAuth app has registered, to the character.
fn redirect_uri(state: &AppState) -> String {
    format!("{}/v1/link/startgg/callback", link_base(&state.cfg))
}

fn hashed(ticket: &str) -> String {
    hex::encode(Sha256::digest(ticket.as_bytes()))
}

fn cipher(secret: &str) -> XChaCha20Poly1305 {
    let key =
        Sha256::new().chain_update(b"brawlonline platform link tokens v1\0").chain_update(secret.as_bytes()).finalize();
    XChaCha20Poly1305::new(&key)
}

fn seal(secret: &str, token: &str) -> String {
    let mut nonce = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut nonce);
    let mut out = nonce.to_vec();
    // Encrypting a short string in memory cannot fail.
    out.extend(cipher(secret).encrypt(XNonce::from_slice(&nonce), token.as_bytes()).unwrap_or_default());
    base64::engine::general_purpose::STANDARD.encode(out)
}

fn open(secret: &str, sealed: &str) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(sealed).ok()?;
    let (nonce, text) = raw.split_at_checked(24)?;
    String::from_utf8(cipher(secret).decrypt(XNonce::from_slice(nonce), text).ok()?).ok()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkReq {
    /// Also ask for what running a tournament needs (seeding and reporting). A player leaves it
    /// out.
    #[serde(default)]
    pub manage: bool,
}

/// `POST /v1/me/links/startgg {manage?}`: `{url}`, the address the launcher opens in the browser
/// (good for ten minutes, once). 503 `link_unavailable` where the server has no start.gg app.
pub async fn start_startgg(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Option<Json<LinkReq>>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    app(&state.cfg.startgg).ok_or_else(off)?;
    let manage = body.is_some_and(|Json(req)| req.manage);
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let ticket = hex::encode(raw);
    let mut tx = state.pool.begin().await?;
    // One link at a time for an account, and the dead ones go.
    sqlx::query(
        "DELETE FROM platform_link_tickets
         WHERE (uid = $1 AND platform = $2) OR created_at < now() - make_interval(mins => $3)",
    )
    .bind(user.uid)
    .bind(STARTGG)
    .bind(TICKET_MINUTES as i32)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO platform_link_tickets (ticket, uid, platform, scopes) VALUES ($1, $2, $3, $4)")
        .bind(hashed(&ticket))
        .bind(user.uid)
        .bind(STARTGG)
        .bind(if manage { SCOPES_MANAGE } else { SCOPE_IDENTITY })
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // On the callback's address, so the cookie set there comes back with start.gg's answer.
    let base = link_base(&state.cfg);
    Ok(Json(json!({ "url": format!("{base}/v1/link/startgg/start?t={ticket}") })))
}

/// Whose link a ticket is for, and its scopes.
async fn ticket_of(state: &AppState, ticket: &str) -> sqlx::Result<Option<(Uuid, String)>> {
    sqlx::query_as(
        "SELECT uid, scopes FROM platform_link_tickets
         WHERE ticket = $1 AND platform = $2 AND created_at > now() - make_interval(mins => $3)",
    )
    .bind(hashed(ticket))
    .bind(STARTGG)
    .bind(TICKET_MINUTES as i32)
    .fetch_optional(&state.pool)
    .await
}

/// A cookie of the link's own addresses, for as long as the browser has; empty: gone.
fn set_cookie(state: &AppState, name: &str, value: &str) -> String {
    let secure = if link_base(&state.cfg).starts_with("https://") { "; Secure" } else { "" };
    let age = if value.is_empty() { 0 } else { TICKET_MINUTES * 60 };
    format!("{name}={value}; Path=/v1/link/startgg; Max-Age={age}; HttpOnly; SameSite=Lax{secure}")
}

fn cookie_of(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('=').map(str::to_string))
}

fn failed(status: StatusCode, why: &str) -> Response {
    (status, page("start.gg was not linked", &format!("<p>{}</p>", crate::pages::esc(why)))).into_response()
}

const EXPIRED: &str = "This link is invalid, already used or expired. Ask the launcher for a new one.";
const TRY_LATER: &str = "Something went wrong. Try again later.";
const TAKEN: &str = "That start.gg account is linked to another Brawl Online account.";

#[derive(Debug, Deserialize)]
pub struct StartQuery {
    #[serde(default)]
    t: String,
}

/// `GET /v1/link/startgg/start?t=<ticket>`: sends the browser to start.gg's consent page.
pub async fn startgg_start(State(state): State<AppState>, Query(q): Query<StartQuery>) -> Response {
    let Some((client_id, _)) = app(&state.cfg.startgg) else {
        return failed(StatusCode::SERVICE_UNAVAILABLE, TRY_LATER);
    };
    let ticket = q.t.trim();
    let scopes = match ticket_of(&state, ticket).await {
        Ok(Some((_, scopes))) if ticket.len() == 48 && ticket.bytes().all(|b| b.is_ascii_hexdigit()) => scopes,
        Ok(_) => return failed(StatusCode::BAD_REQUEST, EXPIRED),
        Err(e) => {
            tracing::error!("start.gg link: {e}");
            return failed(StatusCode::INTERNAL_SERVER_ERROR, TRY_LATER);
        }
    };
    let Ok(mut url) = reqwest::Url::parse(&state.cfg.startgg.startgg_authorize_url) else {
        return failed(StatusCode::INTERNAL_SERVER_ERROR, TRY_LATER);
    };
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("scope", &scopes)
        .append_pair("redirect_uri", &redirect_uri(&state))
        .append_pair("state", ticket);
    let cookie = set_cookie(&state, COOKIE_NAME, ticket);
    let mut response = StatusCode::FOUND.into_response();
    let headers = response.headers_mut();
    if let (Ok(to), Ok(cookie)) = (HeaderValue::from_str(url.as_str()), HeaderValue::from_str(&cookie)) {
        headers.insert(LOCATION, to);
        headers.insert(SET_COOKIE, cookie);
    }
    response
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

#[derive(Debug, Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_in: i64,
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().timeout(HTTP_TIMEOUT).build().unwrap_or_default()
}

/// Who a token is on start.gg: (id, gamer tag, slug).
async fn who(cfg: &StartggConfig, token: &str) -> anyhow::Result<(String, String, String)> {
    let query = json!({ "query": "query { currentUser { id slug player { gamerTag } } }" });
    let answer: Value = http()
        .post(&cfg.startgg_api_url)
        .bearer_auth(token)
        .json(&query)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let user = &answer["data"]["currentUser"];
    let id = match &user["id"] {
        Value::Number(n) => n.to_string(),
        Value::String(s) if !s.is_empty() => s.clone(),
        _ => anyhow::bail!("start.gg named no user: {answer}"),
    };
    let text = |v: &Value| v.as_str().unwrap_or_default().chars().take(100).collect::<String>();
    Ok((id, text(&user["player"]["gamerTag"]), text(&user["slug"])))
}

/// `GET /v1/link/startgg/callback?code=...`: where start.gg sends the browser back. Keeps what it
/// said for the browser's own Approve ([`pending_startgg`]) and sends it to the page that asks.
pub async fn startgg_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> Response {
    let Some((client_id, secret)) = app(&state.cfg.startgg) else {
        return failed(StatusCode::SERVICE_UNAVAILABLE, TRY_LATER);
    };
    // Whose link: start.gg's `state` when it comes back, else this browser's cookie.
    let ticket =
        if q.state.is_empty() { cookie_of(&headers, COOKIE_NAME).unwrap_or_default() } else { q.state.clone() };
    let (uid, scopes) = match ticket_of(&state, &ticket).await {
        Ok(Some(found)) if !ticket.is_empty() => found,
        Ok(_) => return failed(StatusCode::BAD_REQUEST, EXPIRED),
        Err(e) => {
            tracing::error!("start.gg link: {e}");
            return failed(StatusCode::INTERNAL_SERVER_ERROR, TRY_LATER);
        }
    };
    // Used, whatever comes of it.
    if let Err(e) = sqlx::query("DELETE FROM platform_link_tickets WHERE ticket = $1")
        .bind(hashed(&ticket))
        .execute(&state.pool)
        .await
    {
        tracing::error!("start.gg link: {e}");
    }
    if q.code.is_empty() {
        // They said no on start.gg (`error=access_denied`), or came here some other way.
        tracing::info!(%uid, error = %q.error, "start.gg link: no code");
        return failed(StatusCode::BAD_REQUEST, EXPIRED);
    }
    let asked = json!({
        "grant_type": "authorization_code", "client_secret": secret, "code": q.code, "scope": scopes,
        "client_id": client_id, "redirect_uri": redirect_uri(&state),
    });
    let linked: anyhow::Result<(Tokens, (String, String, String))> = async {
        let tokens: Tokens = http()
            .post(&state.cfg.startgg.startgg_token_url)
            .json(&asked)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let user = who(&state.cfg.startgg, &tokens.access_token).await?;
        Ok((tokens, user))
    }
    .await;
    let (tokens, (id, name, slug)) = match linked {
        Ok(linked) => linked,
        Err(e) => {
            // Never the request (it carries the secret): reqwest's errors name the address only.
            tracing::warn!(%uid, "start.gg link: {}", e.without_url());
            return failed(StatusCode::BAD_GATEWAY, TRY_LATER);
        }
    };
    let expires = Utc::now() + chrono::Duration::seconds(tokens.expires_in.clamp(60, 366 * 86400));
    // Who they are is all that was asked of a player: their token has done its work.
    let keep = scopes != SCOPE_IDENTITY;
    let sealed = |token: &str| if keep { seal(secret, token) } else { String::new() };
    let mut raw = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut raw);
    let key = hex::encode(raw);
    let kept = sqlx::query(
        "INSERT INTO platform_link_pending
            (uid, platform, platform_user_id, name, slug, scopes, access_token, refresh_token, expires_at, browser)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (uid, platform) DO UPDATE SET
            platform_user_id = EXCLUDED.platform_user_id, name = EXCLUDED.name, slug = EXCLUDED.slug,
            scopes = EXCLUDED.scopes, access_token = EXCLUDED.access_token, refresh_token = EXCLUDED.refresh_token,
            expires_at = EXCLUDED.expires_at, browser = EXCLUDED.browser, created_at = now()",
    )
    .bind(uid)
    .bind(STARTGG)
    .bind(&id)
    .bind(&name)
    .bind(&slug)
    .bind(&scopes)
    .bind(sealed(&tokens.access_token))
    .bind(sealed(&tokens.refresh_token))
    .bind(expires)
    .bind(hashed(&key))
    .execute(&state.pool)
    .await;
    if let Err(e) = kept {
        tracing::error!("start.gg link: {e}");
        return failed(StatusCode::INTERNAL_SERVER_ERROR, TRY_LATER);
    }
    // On this address, where the key's cookie is.
    let to = format!("{}/link/", link_base(&state.cfg));
    let mut response = StatusCode::FOUND.into_response();
    if let Ok(to) = HeaderValue::from_str(&to) {
        response.headers_mut().insert(LOCATION, to);
    }
    // The ticket's cookie has done its work.
    for cookie in [set_cookie(&state, COOKIE_NAME, ""), set_cookie(&state, KEY_COOKIE, &key)] {
        if let Ok(cookie) = HeaderValue::from_str(&cookie) {
            response.headers_mut().append(SET_COOKIE, cookie);
        }
    }
    response
}

/// A link waiting for the Approve: the start.gg user's id, name and slug, the scopes, the two
/// sealed tokens and when the access token runs out.
#[derive(sqlx::FromRow)]
struct Found {
    uid: Uuid,
    #[sqlx(rename = "platform_user_id")]
    id: String,
    name: String,
    slug: String,
    scopes: String,
    #[sqlx(rename = "access_token")]
    access: String,
    #[sqlx(rename = "refresh_token")]
    refresh: String,
    #[sqlx(rename = "expires_at")]
    expires: DateTime<Utc>,
}

/// A request: its id, the platform, its user's id and name, the tournament's code and name, when,
/// and its state.
type AskedRow = (i64, String, String, String, Option<String>, Option<String>, DateTime<Utc>, String);

/// Files an account's start.gg link and tells its launcher.
///
/// The same start.gg account linked again as a player keeps what its organizer granted before.
async fn file_startgg(state: &AppState, found: &Found) -> sqlx::Result<()> {
    let uid = found.uid;
    sqlx::query(
        "INSERT INTO platform_links
            (uid, platform, platform_user_id, name, slug, scopes, access_token, refresh_token, expires_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (uid, platform) DO UPDATE SET
            name = EXCLUDED.name, slug = EXCLUDED.slug, linked_at = now(),
            (platform_user_id, scopes, access_token, refresh_token, expires_at, renew_after) = (
                SELECT EXCLUDED.platform_user_id, EXCLUDED.scopes, EXCLUDED.access_token, EXCLUDED.refresh_token,
                       EXCLUDED.expires_at, NULL::timestamptz
                WHERE EXCLUDED.access_token <> '' OR platform_links.platform_user_id <> EXCLUDED.platform_user_id
                UNION ALL
                SELECT platform_links.platform_user_id, platform_links.scopes, platform_links.access_token,
                       platform_links.refresh_token, platform_links.expires_at, platform_links.renew_after
                WHERE EXCLUDED.access_token = '' AND platform_links.platform_user_id = EXCLUDED.platform_user_id
            )",
    )
    .bind(uid)
    .bind(STARTGG)
    .bind(&found.id)
    .bind(&found.name)
    .bind(&found.slug)
    .bind(&found.scopes)
    .bind(&found.access)
    .bind(&found.refresh)
    .bind(found.expires)
    .execute(&state.pool)
    .await?;
    tracing::info!(%uid, startgg = %found.id, scopes = %found.scopes, "start.gg linked");
    changed(state, uid, STARTGG);
    crate::tournaments::platform::read_owned(state, uid);
    Ok(())
}

/// Tells an account's launcher that its links, or the requests to it, changed.
pub fn changed(state: &AppState, uid: Uuid, platform: &str) {
    state.social.notify(&uid.to_string(), json!({"type": "link", "platform": platform}).to_string());
}

fn no_pending() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "no_pending", EXPIRED)
}

/// What [`pending_startgg`] and [`approve_startgg`] answer: both accounts.
async fn both(state: &AppState, found: &Found) -> ApiResult<Json<Value>> {
    let user = crate::store::user_by_uid(&state.pool, found.uid).await?.ok_or_else(no_pending)?;
    Ok(Json(json!({
        "startgg": {"id": found.id, "name": found.name, "url": profile_url(STARTGG, &found.id, &found.slug)},
        "account": {"displayName": user.display_name, "connectCode": user.connect_code},
    })))
}

/// The link this browser came back from start.gg with, by its key; `SELECT` or `DELETE`.
async fn pending(state: &AppState, headers: &HeaderMap, take: bool) -> ApiResult<Found> {
    let key = cookie_of(headers, KEY_COOKIE).filter(|key| !key.is_empty()).ok_or_else(no_pending)?;
    const COLUMNS: &str =
        "uid, platform_user_id, name, slug, scopes, access_token, refresh_token, expires_at";
    const WHERE: &str = "browser = $1 AND platform = $2 AND created_at > now() - make_interval(mins => $3)";
    let sql = if take {
        format!("DELETE FROM platform_link_pending WHERE {WHERE} RETURNING {COLUMNS}")
    } else {
        format!("SELECT {COLUMNS} FROM platform_link_pending WHERE {WHERE}")
    };
    let found: Option<Found> = sqlx::query_as(&sql)
        .bind(hashed(&key))
        .bind(STARTGG)
        .bind(TICKET_MINUTES as i32)
        .fetch_optional(&state.pool)
        .await?;
    found.ok_or_else(no_pending)
}

/// `GET /v1/link/startgg/pending`: `{startgg: {id, name, url}, account: {displayName,
/// connectCode}}`, the two accounts the link waiting in this browser joins. 404 `no_pending`
/// without one (ten minutes passed, or it never went to start.gg).
pub async fn pending_startgg(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    both(&state, &pending(&state, &headers, false).await?).await
}

/// `POST /v1/link/startgg/pending`: Approve. The same answer; 404 `no_pending`, 409 `taken` when
/// that start.gg account is another account's. The key's cookie is only sent from the site's own
/// pages (`SameSite`).
pub async fn approve_startgg(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    app(&state.cfg.startgg).ok_or_else(off)?;
    let found = pending(&state, &headers, true).await?;
    match file_startgg(&state, &found).await {
        Ok(()) => both(&state, &found).await,
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            tracing::info!(uid = %found.uid, startgg = %found.id, "start.gg link: that account is linked to another");
            Err(ApiError::new(StatusCode::CONFLICT, "taken", TAKEN))
        }
        Err(e) => Err(e.into()),
    }
}

/// `DELETE /v1/link/startgg/pending`: Cancel.
pub async fn cancel_startgg(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<StatusCode> {
    match pending(&state, &headers, true).await {
        Ok(_) => Ok(StatusCode::NO_CONTENT),
        Err(e) if e.code == "no_pending" => Ok(StatusCode::NO_CONTENT),
        Err(e) => Err(e),
    }
}

trait WithoutUrl {
    fn without_url(self) -> String;
}

impl WithoutUrl for anyhow::Error {
    fn without_url(self) -> String {
        match self.downcast::<reqwest::Error>() {
            Ok(e) => e.without_url().to_string(),
            Err(e) => e.to_string(),
        }
    }
}

/// `GET /link` -> `/link/`, the website's connect page (nginx does this itself in production).
pub async fn link_redirect() -> axum::response::Redirect {
    axum::response::Redirect::permanent("/link/")
}

/// A user's page on a platform: start.gg's by its slug (`user/1a2b3c4d`), parry.gg's by its id.
pub fn profile_url(platform: &str, id: &str, slug: &str) -> String {
    match platform {
        PARRY => format!("https://parry.gg/profile/{id}"),
        _ if slug.is_empty() => String::new(),
        _ => format!("https://www.start.gg/{slug}"),
    }
}

/// `GET /v1/me/links`:
/// `{available, links: [{platform, id, name, slug, url, manage, linkedAt}],
///   requests: [{id, platform, userId, name, url, tournament: {code, name}?, at}], declined}`.
///
/// - `available`: the platforms that can be linked from here by a button (start.gg where the
///   server has its app; never parry.gg, which is linked by a sign-up there).
/// - `requests`: the parry.gg users who say they are this account, each waiting for its Yes or
///   No; none while the account has a parry.gg link.
/// - `declined`: how many it said No to (they are not asked about again until it resets them).
pub async fn list(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    Ok(Json(links_of(&state, user.uid).await?))
}

pub async fn links_of(state: &AppState, uid: Uuid) -> ApiResult<Value> {
    let rows: Vec<(String, String, String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT platform, platform_user_id, name, slug, scopes, linked_at FROM platform_links
         WHERE uid = $1 ORDER BY platform",
    )
    .bind(uid)
    .fetch_all(&state.pool)
    .await?;
    let has_parry = rows.iter().any(|row| row.0 == PARRY);
    let links: Vec<Value> = rows
        .into_iter()
        .map(|(platform, id, name, slug, scopes, linked_at)| {
            let manage = scopes.split(' ').any(|scope| scope == "tournament.manager");
            let url = profile_url(&platform, &id, &slug);
            json!({"platform": platform, "id": id, "name": name, "slug": slug, "url": url, "manage": manage, "linkedAt": linked_at})
        })
        .collect();
    let asked: Vec<AskedRow> = sqlx::query_as(
        "SELECT r.id, r.platform, r.platform_user_id, r.name, r.code, t.name, r.created_at, r.state
             FROM platform_link_requests r LEFT JOIN tournaments t ON t.code = r.code
             WHERE r.uid = $1 ORDER BY r.created_at, r.id",
    )
    .bind(uid)
    .fetch_all(&state.pool)
    .await?;
    let declined = asked.iter().filter(|row| row.7 == "declined").count();
    let requests: Vec<Value> = asked
        .into_iter()
        .filter(|row| row.7 == "open" && !has_parry)
        .map(|(id, platform, user, name, code, tournament, at, _)| {
            let tournament = match (code, tournament) {
                (Some(code), Some(name)) => json!({"code": code, "name": name}),
                _ => Value::Null,
            };
            let url = profile_url(&platform, &user, "");
            json!({"id": id, "platform": platform, "userId": user, "name": name, "url": url, "tournament": tournament, "at": at})
        })
        .collect();
    let available: Vec<&str> = app(&state.cfg.startgg).map(|_| STARTGG).into_iter().collect();
    Ok(json!({
        "available": available, "links": links, "requests": requests, "declined": declined,
    }))
}

/// `DELETE /v1/me/links/startgg`: forgets the link and its tokens (start.gg keeps the grant
/// until the user removes the app there).
pub async fn unlink_startgg(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    unlink(state, headers, STARTGG).await
}

/// `DELETE /v1/me/links/parry`: forgets which parry.gg user the account is. The requests it has
/// not answered show again.
pub async fn unlink_parry(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    unlink(state, headers, PARRY).await
}

async fn unlink(state: AppState, headers: HeaderMap, platform: &str) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    sqlx::query("DELETE FROM platform_links WHERE uid = $1 AND platform = $2")
        .bind(user.uid)
        .bind(platform)
        .execute(&state.pool)
        .await?;
    tracing::info!(uid = %user.uid, platform, "platform unlinked");
    changed(&state, user.uid, platform);
    list(State(state), headers).await
}

/// A parry.gg user says they are this account (`crate::tournaments::platform`: they typed its
/// connect code at a sign-up). Files the request and tells the account's launcher, unless there
/// is nothing to ask: the pair is linked, that user or this account is linked to another, or the
/// account already has this request, answered or not. True when a request was filed.
pub async fn ask(state: &AppState, uid: Uuid, parry_user: &str, name: &str, code: &str) -> sqlx::Result<bool> {
    let filed = sqlx::query(
        "INSERT INTO platform_link_requests (uid, platform, platform_user_id, name, code)
         SELECT $1, $2, $3, $4, $5
         WHERE NOT EXISTS (SELECT 1 FROM platform_links
                           WHERE platform = $2 AND (uid = $1 OR platform_user_id = $3))
         ON CONFLICT (uid, platform, platform_user_id) DO NOTHING",
    )
    .bind(uid)
    .bind(PARRY)
    .bind(parry_user)
    .bind(name.chars().take(100).collect::<String>())
    .bind(code)
    .execute(&state.pool)
    .await?
    .rows_affected()
        > 0;
    if filed {
        tracing::info!(%uid, parry = %parry_user, code, "parry.gg link asked");
        changed(state, uid, PARRY);
    }
    Ok(filed)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerReq {
    pub yes: bool,
}

/// `POST /v1/me/links/requests/<id> {yes}`: the account's answer to "Is this you?".
///
/// - Yes links the account to that parry.gg user for good: 409 `taken` when that user became
///   another account's meanwhile, 409 `linked` when this account has a parry.gg link already.
/// - No keeps the request as declined: that user is not asked about again until
///   `POST /v1/me/links/parry/reset`.
///
/// 404 `no_request` for a request that is not this account's or no longer open.
pub async fn answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(id): axum::extract::Path<i64>,
    Json(req): Json<AnswerReq>,
) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    let mut tx = state.pool.begin().await?;
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT platform_user_id, name FROM platform_link_requests
         WHERE id = $1 AND uid = $2 AND platform = $3 AND state = 'open' FOR UPDATE",
    )
    .bind(id)
    .bind(user.uid)
    .bind(PARRY)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((parry_user, name)) = row else {
        return Err(ApiError::new(StatusCode::NOT_FOUND, "no_request", "That request is no longer there."));
    };
    if req.yes {
        let has: Option<(String,)> =
            sqlx::query_as("SELECT platform_user_id FROM platform_links WHERE uid = $1 AND platform = $2")
                .bind(user.uid)
                .bind(PARRY)
                .fetch_optional(&mut *tx)
                .await?;
        if has.is_some() {
            return Err(ApiError::new(StatusCode::CONFLICT, "linked", "This account has a parry.gg link already."));
        }
        let stored = sqlx::query(
            "INSERT INTO platform_links (uid, platform, platform_user_id, name, access_token, expires_at)
             VALUES ($1, $2, $3, $4, '', 'infinity')",
        )
        .bind(user.uid)
        .bind(PARRY)
        .bind(&parry_user)
        .bind(&name)
        .execute(&mut *tx)
        .await;
        match stored {
            Ok(_) => {}
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                return Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "taken",
                    "That parry.gg account is linked to another Brawl Online account.",
                ));
            }
            Err(e) => return Err(e.into()),
        }
        // It is answered; the others to this account have nothing left to ask.
        sqlx::query("DELETE FROM platform_link_requests WHERE id = $1").bind(id).execute(&mut *tx).await?;
        tracing::info!(uid = %user.uid, parry = %parry_user, "parry.gg linked");
    } else {
        sqlx::query("UPDATE platform_link_requests SET state = 'declined', answered_at = now() WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tracing::info!(uid = %user.uid, parry = %parry_user, "parry.gg link declined");
    }
    tx.commit().await?;
    changed(&state, user.uid, PARRY);
    list(State(state), headers).await
}

/// `POST /v1/me/links/parry/reset`: the requests the account said No to are asked again.
pub async fn reset_parry(State(state): State<AppState>, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = current_user(&state, &headers).await?;
    sqlx::query(
        "UPDATE platform_link_requests SET state = 'open', answered_at = NULL
         WHERE uid = $1 AND platform = $2 AND state = 'declined'",
    )
    .bind(user.uid)
    .bind(PARRY)
    .execute(&state.pool)
    .await?;
    changed(&state, user.uid, PARRY);
    list(State(state), headers).await
}

/// What [`access_token`] reads: the two sealed tokens, the scopes, when the access token runs out,
/// and until when it is not to be renewed.
type TokenRow = (String, String, String, DateTime<Utc>, Option<DateTime<Utc>>);

/// One renewal at a time: start.gg hands out a new refresh token with each, so of two at once the
/// later would come with a used one.
static RENEWING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// An account's start.gg access token, renewed when it is within a day of running out. None
/// without one (a player's link has none, and a server without the start.gg app).
///
/// start.gg may refuse to renew it: the user took the app's access away, or it has a bad day. The
/// link stays whatever it says: the token is used for as long as it lasts, then there is none, and
/// start.gg is asked again every [`RENEW_AGAIN_MINUTES`].
pub async fn access_token(state: &AppState, uid: Uuid) -> anyhow::Result<Option<String>> {
    let Some((client_id, secret)) = app(&state.cfg.startgg) else { return Ok(None) };
    let fresh = |expires: DateTime<Utc>| expires > Utc::now() + chrono::Duration::days(1);
    let Some((access, _, _, expires, _)) = tokens_of(state, uid).await? else { return Ok(None) };
    if fresh(expires) {
        return Ok(open(secret, &access));
    }
    let _one = RENEWING.lock().await;
    let Some((access, refresh, scopes, expires, renew_after)) = tokens_of(state, uid).await? else { return Ok(None) };
    let access = open(secret, &access).filter(|_| expires > Utc::now());
    if fresh(expires) || renew_after.is_some_and(|after| after > Utc::now()) {
        return Ok(access);
    }
    let Some(refresh) = open(secret, &refresh).filter(|token| !token.is_empty()) else { return Ok(access) };
    let asked = json!({
        "grant_type": "refresh_token", "refresh_token": refresh, "scope": scopes,
        "client_id": client_id, "client_secret": secret, "redirect_uri": redirect_uri(state),
    });
    let renewed: Result<Tokens, reqwest::Error> = async {
        let answer = http().post(&state.cfg.startgg.startgg_refresh_url).json(&asked).send().await?;
        answer.error_for_status()?.json().await
    }
    .await;
    let tokens = match renewed {
        Ok(tokens) => tokens,
        Err(e) => {
            tracing::warn!(%uid, "start.gg did not renew a sign-in: {}", e.without_url());
            sqlx::query("UPDATE platform_links SET renew_after = $3 WHERE uid = $1 AND platform = $2")
                .bind(uid)
                .bind(STARTGG)
                .bind(Utc::now() + chrono::Duration::minutes(RENEW_AGAIN_MINUTES))
                .execute(&state.pool)
                .await?;
            return Ok(access);
        }
    };
    let expires = Utc::now() + chrono::Duration::seconds(tokens.expires_in.clamp(60, 366 * 86400));
    // start.gg may or may not hand out a new refresh token with it.
    let next = if tokens.refresh_token.is_empty() { refresh } else { tokens.refresh_token.clone() };
    sqlx::query(
        "UPDATE platform_links SET access_token = $3, refresh_token = $4, expires_at = $5, renew_after = NULL
         WHERE uid = $1 AND platform = $2",
    )
    .bind(uid)
    .bind(STARTGG)
    .bind(seal(secret, &tokens.access_token))
    .bind(seal(secret, &next))
    .bind(expires)
    .execute(&state.pool)
    .await?;
    Ok(Some(tokens.access_token))
}

/// An account's start.gg tokens, where its link has any.
async fn tokens_of(state: &AppState, uid: Uuid) -> sqlx::Result<Option<TokenRow>> {
    sqlx::query_as(
        "SELECT access_token, refresh_token, scopes, expires_at, renew_after FROM platform_links
         WHERE uid = $1 AND platform = $2 AND access_token <> ''",
    )
    .bind(uid)
    .bind(STARTGG)
    .fetch_optional(&state.pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_sealed_under_the_apps_secret() {
        let sealed = seal("app secret", "4eeFpL20Adsbf6h12sd8mdfwEzF");
        assert!(!sealed.contains("4eeFpL20"));
        assert_ne!(sealed, seal("app secret", "4eeFpL20Adsbf6h12sd8mdfwEzF"), "a nonce of its own each time");
        assert_eq!(open("app secret", &sealed).as_deref(), Some("4eeFpL20Adsbf6h12sd8mdfwEzF"));
        assert_eq!(open("another secret", &sealed), None);
        assert_eq!(open("app secret", "not sealed"), None);
        assert_eq!(open("app secret", &seal("app secret", "")).as_deref(), Some(""));
    }

    #[test]
    fn the_link_pages_are_on_the_callback_base_when_there_is_one() {
        let mut cfg = crate::Config::for_tests("unused");
        cfg.public_base_url = "http://192.168.1.20:18180/".into();
        assert_eq!(link_base(&cfg), "http://192.168.1.20:18180");
        cfg.startgg_callback_base = Some("  ".into());
        assert_eq!(link_base(&cfg), "http://192.168.1.20:18180");
        cfg.startgg_callback_base = Some("http://localhost:18180/".into());
        assert_eq!(link_base(&cfg), "http://localhost:18180");
    }
}
