//! Signing a Wii in with a code (docs/wii.md, "Signing in"): the console shows 6 digits and a QR code, its player
//! enters them at `/wii/signin/` on a phone or PC where they log in, and the console gets their profile. The password
//! is never typed on the Wii and never reaches it.
//!
//! 1. The Wii asks `POST /v1/auth/wii/start`: a `code` for the TV and a `secret` that only this Wii knows.
//! 2. The player, logged in on the website, sends the code to `POST /v1/auth/wii/approve`.
//! 3. The Wii asks `POST /v1/auth/wii/poll` with its secret every few seconds: 202 until then, after it what
//!    `GET /v1/me/user-json` answers.
//!
//! Knowing a code gives nothing: only the secret brings the profile, so a code read off a stream or guessed can at
//! most sign that Wii in to the guesser's own account. What is left is a player talked into entering somebody else's
//! code, which the page warns about before its button.
//!
//! The codes are in memory: accounts starting again ends them, and the Wii then asks for another.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use common::net::ip_key;
use rand::{Rng, RngCore};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::api::{client_ip, current_user, limit, me, rate_limit};
use crate::error::{ApiError, ApiResult};
use crate::{store, AppState};

/// How long a code can be entered.
const CODE_TTL: Duration = Duration::from_secs(10 * 60);
/// How long the profile can be fetched again once a Wii got it: its answer may be lost on the way.
const DELIVERED_TTL: Duration = Duration::from_secs(60);
/// Codes at once at most: guessing stays hopeless and memory small.
const MAX_CODES: usize = 5_000;

struct Pairing {
    code: String,
    until: Instant,
    /// Who approved it.
    uid: Option<Uuid>,
    delivered: bool,
}

/// What a Wii's secret stands for now.
#[derive(Debug, PartialEq, Eq)]
enum Polled {
    Waiting,
    Approved(Uuid),
    Gone,
}

/// The codes waiting on some TV, by their Wii's secret.
#[derive(Default)]
pub struct WiiBook {
    pairings: Mutex<HashMap<String, Pairing>>,
}

impl WiiBook {
    /// A new (code, secret). `None`: too many are waiting.
    fn start(&self, now: Instant) -> Option<(String, String)> {
        let mut pairings = self.pairings.lock().unwrap();
        pairings.retain(|_, p| now < p.until);
        if pairings.len() >= MAX_CODES {
            return None;
        }
        let mut rng = rand::thread_rng();
        let code = loop {
            let code = format!("{:06}", rng.gen_range(0..1_000_000));
            if pairings.values().all(|p| p.code != code) {
                break code;
            }
        };
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        let secret = hex::encode(bytes);
        pairings.insert(secret.clone(), Pairing { code: code.clone(), until: now + CODE_TTL, uid: None, delivered: false });
        Some((code, secret))
    }

    /// Signs the Wii that shows `code` in as `uid`. False: no Wii shows it (or somebody else approved it). The same
    /// player again is fine: their first answer may have been lost.
    fn approve(&self, code: &str, uid: Uuid, now: Instant) -> bool {
        let mut pairings = self.pairings.lock().unwrap();
        let Some(p) = pairings.values_mut().find(|p| p.code == code && now < p.until) else { return false };
        *p.uid.get_or_insert(uid) == uid
    }

    fn poll(&self, secret: &str, now: Instant) -> Polled {
        let mut pairings = self.pairings.lock().unwrap();
        let Some(p) = pairings.get_mut(secret).filter(|p| now < p.until) else { return Polled::Gone };
        let Some(uid) = p.uid else { return Polled::Waiting };
        if !p.delivered {
            p.delivered = true;
            p.until = now + DELIVERED_TTL;
        }
        Polled::Approved(uid)
    }
}

pub async fn start(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> ApiResult<Json<Value>> {
    let ip = ip_key(client_ip(&state, &headers, peer));
    limit(&state, |l, now| l.wii_code_ip.check(&ip, now)).map_err(ApiError::rate_limited)?;
    let (code, secret) = state.wii.start(Instant::now()).ok_or_else(|| {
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
    if !state.wii.approve(&code, user.uid, Instant::now()) {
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
    let uid = match state.wii.poll(&req.secret, Instant::now()) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_approved_by_one_player_and_fetched_with_the_secret() {
        let book = WiiBook::default();
        let t = Instant::now();
        let (code, secret) = book.start(t).unwrap();
        assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()), "{code}");
        assert_eq!(book.poll(&secret, t), Polled::Waiting);
        assert_eq!(book.poll(&code, t), Polled::Gone); // the code alone brings nothing
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(book.approve(&code, a, t));
        assert!(book.approve(&code, a, t)); // again: the first answer was lost
        assert!(!book.approve(&code, b, t));
        assert_eq!(book.poll(&secret, t), Polled::Approved(a));
        // Once more for a lost answer, then it is over.
        assert_eq!(book.poll(&secret, t + Duration::from_secs(50)), Polled::Approved(a));
        assert_eq!(book.poll(&secret, t + DELIVERED_TTL), Polled::Gone);
    }

    #[test]
    fn a_code_runs_out() {
        let book = WiiBook::default();
        let t = Instant::now();
        let (code, secret) = book.start(t).unwrap();
        assert!(!book.approve(&code, Uuid::new_v4(), t + CODE_TTL));
        assert_eq!(book.poll(&secret, t + CODE_TTL), Polled::Gone);
        book.start(t + CODE_TTL).unwrap();
        assert_eq!(book.pairings.lock().unwrap().len(), 1); // the old one is forgotten
    }

    #[test]
    fn codes_at_once_differ_and_are_capped() {
        let book = WiiBook::default();
        let t = Instant::now();
        let codes: std::collections::HashSet<String> = (0..MAX_CODES).map(|_| book.start(t).unwrap().0).collect();
        assert_eq!(codes.len(), MAX_CODES);
        assert!(book.start(t).is_none());
    }
}
