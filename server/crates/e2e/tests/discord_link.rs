//! Discord connect (docs/design/coins-backend.md) against a stand-in for Discord: the sign-in
//! address, connecting through the code, the token revoked, a refused sign-in, a state used once,
//! moving a Discord account to another Brawl Online account, the profile showing the connected
//! account in place of a typed username (which stays until then), disconnecting, and 503 without
//! Discord's keys.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Form, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use e2e::{Stack, StackOptions};
use serde_json::{json, Value};

/// What the stand-in saw: tokens revoked.
#[derive(Default)]
struct Seen {
    revoked: Vec<String>,
}

type Shared = Arc<Mutex<Seen>>;

/// Discord's token endpoint: a user token per code ("good" and "other" sign in two Discord users).
async fn token(Form(f): Form<HashMap<String, String>>) -> (StatusCode, Json<Value>) {
    if f.get("client_id").map(String::as_str) != Some("e2e-discord")
        || f.get("client_secret").map(String::as_str) != Some("e2e-discord-secret")
    {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "invalid_client"})));
    }
    assert_eq!(f.get("grant_type").map(String::as_str), Some("authorization_code"), "{f:?}");
    assert!(f["redirect_uri"].ends_with("/v1/discord/callback"), "{f:?}");
    match f.get("code").map(String::as_str) {
        Some("good") => {
            (StatusCode::OK, Json(json!({"access_token": "user-a", "token_type": "Bearer", "scope": "identify"})))
        }
        Some("other") => {
            (StatusCode::OK, Json(json!({"access_token": "user-b", "token_type": "Bearer", "scope": "identify"})))
        }
        _ => (StatusCode::BAD_REQUEST, Json(json!({"error": "invalid_grant"}))),
    }
}

async fn revoke(State(seen): State<Shared>, Form(f): Form<HashMap<String, String>>) -> StatusCode {
    assert_eq!(f.get("client_secret").map(String::as_str), Some("e2e-discord-secret"));
    seen.lock().unwrap().revoked.push(f.get("token").cloned().unwrap_or_default());
    StatusCode::OK
}

async fn me(headers: HeaderMap) -> (StatusCode, Json<Value>) {
    match headers.get("authorization").and_then(|v| v.to_str().ok()) {
        Some("Bearer user-a") => (
            StatusCode::OK,
            Json(json!({"id": "80351110224678912", "username": "knuckles", "global_name": "Knuckles",
                        "avatar": "8342729096ea3675442027381ff50dfe", "discriminator": "0"})),
        ),
        Some("Bearer user-b") => (
            StatusCode::OK,
            Json(json!({"id": "90351110224678913", "username": "tails", "global_name": null, "avatar": null,
                        "discriminator": "0"})),
        ),
        _ => (StatusCode::UNAUTHORIZED, Json(json!({"message": "401: Unauthorized", "code": 0}))),
    }
}

async fn fake_discord() -> (String, Shared) {
    let seen = Shared::default();
    let app = Router::new()
        .route("/api/oauth2/token", post(token))
        .route("/api/oauth2/token/revoke", post(revoke))
        .route("/api/users/@me", get(me))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

/// The Discord username `uid`'s profile shows (" (unverified)" after a typed one), null for none.
async fn shown(stack: &Stack, uid: &str) -> Value {
    let (st, p) = stack.get(&format!("/v1/profiles/{uid}"), None).await;
    assert_eq!(st, 200, "{p}");
    let socials = p["socials"].as_array().unwrap();
    socials.iter().find(|s| s["platform"] == "discord").map_or(Value::Null, |s| {
        let unverified = if s["unverified"] == true { " (unverified)" } else { "" };
        json!(format!("{}{unverified}", s["handle"].as_str().unwrap()))
    })
}

/// A fresh connect's `state` for `session`.
async fn connect_state(stack: &Stack, session: &str) -> String {
    let (st, body) = stack.post("/v1/me/discord/connect", Some(session), json!({})).await;
    assert_eq!(st, 200, "{body}");
    let url = reqwest::Url::parse(body["url"].as_str().unwrap()).unwrap();
    let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
    q["state"].clone()
}

async fn callback(stack: &Stack, state: &str, code: &str, error: &str) -> (u16, String) {
    let url = stack.url(&format!("/v1/discord/callback?state={state}&code={code}&error={error}"));
    let r = stack.http.get(url).send().await.unwrap();
    (r.status().as_u16(), r.text().await.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_player_connects_their_discord_account() {
    let (discord, seen) = fake_discord().await;
    let stack = Stack::start(StackOptions { discord_url: Some(discord.clone()), ..Default::default() }).await.unwrap();
    let (session, user) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    // A Discord username typed on the profile, which stays until its player connects.
    let (st, body) = stack.put("/v1/me/profile", Some(&session), json!({"socials": {"discord": "typed.knux"}})).await;
    assert_eq!(st, 200, "{body}");
    let (st, me) = stack.get("/v1/me/discord", Some(&session)).await;
    assert_eq!(st, 200);
    assert_eq!(me, json!({"available": true, "linked": null}));
    assert_eq!(stack.get("/v1/me/discord", None).await.0, 401);

    // The sign-in address: Discord's page, our client, our callback, identify only, a state.
    let (st, body) = stack.post("/v1/me/discord/connect", Some(&session), json!({})).await;
    assert_eq!(st, 200, "{body}");
    let url = reqwest::Url::parse(body["url"].as_str().unwrap()).unwrap();
    assert_eq!(url.as_str().split('?').next().unwrap(), format!("{discord}/oauth2/authorize"));
    let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["client_id"], "e2e-discord");
    assert_eq!(q["redirect_uri"], stack.url("/v1/discord/callback"));
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["scope"], "identify");
    let state = q["state"].clone();

    // A refused sign-in connects nothing and uses its state up.
    let refused = connect_state(&stack, &session).await;
    let (st, text) = callback(&stack, &refused, "", "access_denied").await;
    assert_eq!(st, 200);
    assert!(text.contains("Not connected."), "{text}");
    assert_eq!(callback(&stack, &refused, "good", "").await.0, 400, "a state works once");
    // A code Discord refuses: not connected (and the state is gone).
    let bad = connect_state(&stack, &session).await;
    assert_eq!(callback(&stack, &bad, "nope", "").await.0, 502);
    assert_eq!(callback(&stack, "made-up", "good", "").await.0, 400);
    assert_eq!(stack.get("/v1/me/discord", Some(&session)).await.1["linked"], Value::Null);
    let (st, _) = stack.delete("/v1/me/discord", Some(&session)).await;
    assert_eq!(st, 204);
    assert_eq!(shown(&stack, &user.uid).await, "typed.knux (unverified)", "not connected: the typed username stays");

    // Discord sends the player back with the code: connected, once, the token revoked.
    let (st, text) = callback(&stack, &state, "good", "").await;
    assert_eq!(st, 200, "{text}");
    assert!(text.contains("You're connected!"), "{text}");
    assert_eq!(callback(&stack, &state, "good", "").await.0, 400, "a state works once");
    assert_eq!(seen.lock().unwrap().revoked, vec!["user-a".to_string()], "the user token is not kept");
    let (_, me) = stack.get("/v1/me/discord", Some(&session)).await;
    assert_eq!(
        me["linked"],
        json!({"id": "80351110224678912", "username": "knuckles", "globalName": "Knuckles",
               "avatar": "8342729096ea3675442027381ff50dfe"})
    );
    assert_eq!(shown(&stack, &user.uid).await, "knuckles", "the connected account, not the typed username");

    // Connecting again with another Discord account replaces the first.
    let s = connect_state(&stack, &session).await;
    assert_eq!(callback(&stack, &s, "other", "").await.0, 200);
    let (_, me) = stack.get("/v1/me/discord", Some(&session)).await;
    assert_eq!(me["linked"]["id"], "90351110224678913");
    assert_eq!(me["linked"]["globalName"], Value::Null);
    assert_eq!(shown(&stack, &user.uid).await, "tails");

    // The same Discord account connected from another Brawl Online account moves there.
    let (session2, user2) = stack.create_player("tails@x.test", "Tails", "TAIL").await;
    let s = connect_state(&stack, &session2).await;
    assert_eq!(callback(&stack, &s, "other", "").await.0, 200);
    assert_eq!(stack.get("/v1/me/discord", Some(&session2)).await.1["linked"]["username"], "tails");
    assert_eq!(stack.get("/v1/me/discord", Some(&session)).await.1["linked"], Value::Null, "moved away");
    assert_eq!(shown(&stack, &user2.uid).await, "tails");
    assert_eq!(shown(&stack, &user.uid).await, Value::Null, "moved away, and the typed username is gone");
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM discord_links").fetch_one(&stack.pool).await.unwrap();
    assert_eq!(n, 1);

    // Socials locked by an admin: no connect, and a sign-in begun before the lock doesn't land.
    let s = connect_state(&stack, &session).await;
    sqlx::query("UPDATE users SET socials_locked_at = now() WHERE email = 'knux@x.test'")
        .execute(&stack.pool)
        .await
        .unwrap();
    let (st, body) = stack.post("/v1/me/discord/connect", Some(&session), json!({})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (403, Some("socials_locked")), "{body}");
    assert_eq!(callback(&stack, &s, "good", "").await.0, 403);
    assert_eq!(stack.get("/v1/me/discord", Some(&session)).await.1["linked"], Value::Null);

    // Disconnected: gone from the profile too, with a username an older launcher typed meanwhile.
    let (st, body) = stack.put("/v1/me/profile", Some(&session2), json!({"socials": {"discord": "typed.tails"}})).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(shown(&stack, &user2.uid).await, "tails", "the connection is what shows");
    let (st, _) = stack.delete("/v1/me/discord", Some(&session2)).await;
    assert_eq!(st, 204);
    assert_eq!(stack.get("/v1/me/discord", Some(&session2)).await.1["linked"], Value::Null);
    assert_eq!(shown(&stack, &user2.uid).await, Value::Null);
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_discord_keys_connecting_is_off() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, _) = stack.create_player("amy@x.test", "Amy", "AMY").await;
    assert_eq!(stack.get("/v1/me/discord", Some(&session)).await.1, json!({"available": false, "linked": null}));
    let (st, body) = stack.post("/v1/me/discord/connect", Some(&session), json!({})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (503, Some("discord_off")), "{body}");
    stack.shutdown().await;
}
