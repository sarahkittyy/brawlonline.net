//! Signing a Wii in with a code (`accounts::wii_signin`): the console's start and poll, the website's approve with
//! the player's session, codes that no Wii shows, an account that can't play yet, a ban in between, and the limits.

use e2e::{Stack, StackOptions};
use serde_json::{json, Value};

async fn start(stack: &Stack) -> (String, String) {
    let (st, body) = stack.post("/v1/auth/wii/start", None, json!({})).await;
    assert_eq!(st, 200, "{body}");
    let part = |k: &str| body[k].as_str().unwrap().to_string();
    (part("code"), part("secret"))
}

async fn poll(stack: &Stack, secret: &str) -> (u16, Value) {
    stack.post("/v1/auth/wii/poll", None, json!({"secret": secret})).await
}

async fn approve(stack: &Stack, session: Option<&str>, code: &str) -> (u16, Value) {
    stack.post("/v1/auth/wii/approve", session, json!({"code": code})).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wii_signs_in_with_a_code() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, user) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let (other, _) = stack.create_player("tails@x.test", "Tails", "TAIL").await;
    let (code, secret) = start(&stack).await;
    let (_, idle) = start(&stack).await;
    assert_eq!(poll(&stack, &secret).await, (202, json!({"state": "waiting"})));

    // Only a logged-in player, and only a code some Wii shows.
    assert_eq!(approve(&stack, None, &code).await.0, 401);
    let (st, body) = approve(&stack, Some(&session), "12345").await;
    assert_eq!((st, body["error"]["code"].as_str()), (404, Some("wrong_code")), "{body}");
    assert_eq!(poll(&stack, &secret).await.0, 202);

    // As the TV shows it, with a space.
    let shown = format!("{} {}", &code[..3], &code[3..]);
    assert_eq!(approve(&stack, Some(&session), &shown).await.0, 204);
    assert_eq!(approve(&stack, Some(&other), &code).await.0, 404);
    // The profile is what the Wii reads from user-json today; the code itself brings nothing.
    let (st, body) = poll(&stack, &secret).await;
    assert_eq!((st, &body), (200, &serde_json::to_value(&user).unwrap()));
    assert_eq!(poll(&stack, &code).await.0, 404);
    assert_eq!(poll(&stack, &idle).await.0, 202); // another Wii's code is untouched
    let (st, body) = poll(&stack, "").await;
    assert_eq!((st, body["error"]["code"].as_str()), (404, Some("code_expired")), "{body}");

    // Banned between the code and the poll.
    let (code, secret) = start(&stack).await;
    assert_eq!(approve(&stack, Some(&other), &code).await.0, 204);
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE email = 'tails@x.test'")
        .execute(&stack.pool)
        .await
        .unwrap();
    assert_eq!(poll(&stack, &secret).await.0, 403);

    // An account without a connect code can't play yet.
    let new = json!({"email": "new@x.test", "password": "correct horse battery", "displayName": "New"});
    let (st, body) = stack.post("/v1/auth/signup", None, new).await;
    assert_eq!(st, 201, "{body}");
    let (code, _) = start(&stack).await;
    let (st, body) = approve(&stack, body["sessionToken"].as_str(), &code).await;
    assert_eq!((st, body["error"]["code"].as_str()), (409, Some("not_activated")), "{body}");
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codes_are_limited() {
    let stack = Stack::start(StackOptions { rate_limits: true, ..Default::default() }).await.unwrap();
    let (session, _) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    for _ in 0..5 {
        assert_eq!(approve(&stack, Some(&session), "000000x").await.0, 404);
    }
    assert_eq!(approve(&stack, Some(&session), "000000x").await.0, 429);
    let mut secret = String::new();
    for _ in 0..10 {
        secret = start(&stack).await.1;
    }
    assert_eq!(stack.post("/v1/auth/wii/start", None, json!({})).await.0, 429);
    // Asking whether the code was entered is not limited: a Wii does it every few seconds.
    for _ in 0..70 {
        assert_eq!(poll(&stack, &secret).await.0, 202);
    }
    stack.shutdown().await;
}
