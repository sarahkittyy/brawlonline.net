//! The accounts side of signing a Wii in with a code (`common::wii_signin`): what the app asks, and the website's
//! approval, which the game's own sign-in screen (`mm::wii_signin`) waits for too.
//!
//! 1. The Wii asks `POST /v1/auth/wii/start`: a `code` for the TV and a `secret` that only this Wii knows.
//! 2. The player, logged in on the website, sends the code to `POST /v1/auth/wii/approve`.
//! 3. The Wii asks `POST /v1/auth/wii/poll` with its secret every few seconds: 202 until then, after it what
//!    `GET /v1/me/user-json` answers.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use common::net::ip_key;
use common::wii_signin::{self as codes, Polled, CODE_TTL, DELIVERED_TTL};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{client_ip, current_user, limit, me, rate_limit};
use crate::error::{ApiError, ApiResult};
use crate::{store, AppState};

pub async fn start(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let ip = ip_key(client_ip(&state, &headers, peer));
    limit(&state, |l, now| l.wii_code_ip.check(&ip, now)).map_err(ApiError::rate_limited)?;
    let (code, secret) = codes::start(&state.pool).await?.ok_or_else(|| {
        tracing::warn!("too many Wii sign-in codes at once");
        ApiError::rate_limited(DELIVERED_TTL)
    })?;
    Ok(Json(json!({"code": code, "secret": secret, "expiresInSec": CODE_TTL.as_secs()})))
}

#[derive(Deserialize)]
pub struct ApproveReq {
    code: String,
}

pub async fn approve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<ApproveReq>,
) -> ApiResult<StatusCode> {
    let user = current_user(&state, &headers).await?;
    rate_limit(&state, format!("wii-approve:{}", user.uid))?;
    if me(&state, &user).user_json.is_none() {
        return Err(not_activated());
    }
    // As typed: "123 456" is how the TV shows it.
    let code: String = req.code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    if !codes::approve(&state.pool, &code, user.uid).await? {
        return Err(ApiError::new(
            StatusCode::NOT_FOUND,
            "wrong_code",
            "No Wii shows this code. Check the digits, or whether your Wii has a new code.",
        ));
    }
    tracing::info!(uid = %user.uid, "signed in on a Wii with a code");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct PollReq {
    secret: String,
}

pub async fn poll(State(state): State<AppState>, Json(req): Json<PollReq>) -> ApiResult<Response> {
    let uid = match codes::poll(&state.pool, &req.secret).await? {
        Polled::Approved(uid) => uid,
        Polled::Waiting => return Ok((StatusCode::ACCEPTED, Json(json!({"state": "waiting"}))).into_response()),
        Polled::Gone => {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "code_expired", "This code ran out. Get a new one."))
        }
    };
    // Read now, not when it was approved: the play key may have changed since, or the player been banned.
    let user = store::user_by_uid(&state.pool, uid).await?.ok_or_else(ApiError::not_found)?;
    if user.is_banned() {
        return Err(ApiError::forbidden("banned", user.ban_message()));
    }
    Ok(Json(me(&state, &user).user_json.ok_or_else(not_activated)?).into_response())
}

fn not_activated() -> ApiError {
    ApiError::conflict("not_activated", "Verify your email and pick a connect code first")
}
