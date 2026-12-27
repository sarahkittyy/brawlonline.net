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

/// The game's own sign-in screen: its code comes from mm, the website approves it, and the account comes back sealed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wii_signs_in_inside_the_game() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, user) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let own = common::chat::random_secret();
    let kx: String = common::chat::kx_public(&own).iter().map(|b| format!("{b:02x}")).collect();
    let ask = json!({"type": "wii-signin", "kx": kx});
    let wait = std::time::Duration::from_secs(10);
    let server = stack.mm_addr;
    let open = move |ask: Value| {
        let mut wii = mmclient::room::OnlineClient::dial(server).unwrap();
        wii.send_json(&ask);
        let shown = wii.wait_for(wait, |m| m["type"] == "wii-signin-code").unwrap();
        (wii, shown["code"].as_str().unwrap().to_string())
    };
    let ask2 = ask.clone();
    let (mut wii, code) = tokio::task::spawn_blocking(move || open(ask2)).await.unwrap();
    assert!(code.len() == 6 && code.bytes().all(|b| b.is_ascii_digit()), "{code}");
    assert_eq!(approve(&stack, Some(&session), &code).await.0, 204);
    let account = tokio::task::spawn_blocking(move || wii.wait_for(wait, |m| m["type"] == "wii-signin-account"));
    let account = account.await.unwrap().unwrap();
    assert!(!account.to_string().contains(&user.play_key));
    let (kx, sealed) = (account["kx"].as_str().unwrap(), account["box"].as_str().unwrap());
    let opened = common::wii_signin::open_account(&own, kx, sealed).unwrap();
    assert_eq!(opened, [user.uid.clone(), user.play_key.clone(), user.connect_code.clone(), user.display_name.clone()]);
    // What it got plays.
    let creds = e2e::creds(&user);
    let hello = tokio::task::spawn_blocking(move || mmclient::room::OnlineClient::connect(server, &creds, "9.9.9"));
    assert!(hello.await.unwrap().unwrap().1["error"].is_null());

    // A code that ran out is followed by the next one, and a closed screen takes its code with it.
    let (mut wii, first) = tokio::task::spawn_blocking(move || open(ask)).await.unwrap();
    sqlx::query("UPDATE wii_signins SET expires_at = now()").execute(&stack.pool).await.unwrap();
    let next = tokio::task::spawn_blocking(move || {
        let m = wii.wait_for(wait, |m| m["type"] == "wii-signin-code").unwrap();
        (wii, m["code"].as_str().unwrap().to_string())
    });
    let (wii, second) = next.await.unwrap();
    assert_eq!(approve(&stack, Some(&session), &first).await.0, 404);
    tokio::task::spawn_blocking(move || wii.close()).await.unwrap();
    let mut left = 1i64;
    for _ in 0..50 {
        left = sqlx::query_scalar("SELECT count(*) FROM wii_signins WHERE code = $1")
            .bind(&second)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
        if left == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(left, 0);
    stack.shutdown().await;
}

/// How long a code and an approved profile last (`common::wii_signin`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codes_run_out() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (session, _) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let seconds_left = || async {
        let left: f64 = sqlx::query_scalar("SELECT extract(epoch FROM expires_at - now())::float8 FROM wii_signins")
            .fetch_one(&stack.pool)
            .await
            .unwrap();
        left
    };
    let (code, secret) = start(&stack).await;
    assert!((590.0..=600.0).contains(&seconds_left().await));
    assert_eq!(approve(&stack, Some(&session), &code).await.0, 204);
    assert_eq!(approve(&stack, Some(&session), &code).await.0, 204); // again: the first answer was lost
                                                                     // The first poll starts the minute in which a lost answer can be had again; the next ones do not.
    assert_eq!(poll(&stack, &secret).await.0, 200);
    assert!((50.0..=60.0).contains(&seconds_left().await));
    sqlx::query("UPDATE wii_signins SET expires_at = now() + interval '5 seconds'").execute(&stack.pool).await.unwrap();
    assert_eq!(poll(&stack, &secret).await.0, 200);
    assert!(seconds_left().await <= 5.0);
    sqlx::query("UPDATE wii_signins SET expires_at = now()").execute(&stack.pool).await.unwrap();
    assert_eq!(poll(&stack, &secret).await.0, 404);
    // The next start forgets the ones that ran out, and no more than so many wait at once.
    start(&stack).await;
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM wii_signins").fetch_one(&stack.pool).await.unwrap();
    assert_eq!(rows, 1);
    sqlx::query(
        "INSERT INTO wii_signins (secret_hash, code, expires_at)
         SELECT decode(md5(i::text), 'hex'), 'x' || i, now() + interval '1 hour' FROM generate_series(1, $1) i",
    )
    .bind(common::wii_signin::MAX_CODES as i32)
    .execute(&stack.pool)
    .await
    .unwrap();
    assert_eq!(stack.post("/v1/auth/wii/start", None, json!({})).await.0, 429);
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
