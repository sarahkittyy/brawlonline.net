//! Coins (docs/design/coins-backend.md): admin grants and revokes, launcher and Discord bot
//! payments with their guards (balance, self, amount, key, bans), idempotent retries, payments both
//! ways at once, the bot's top list, the bot's key, the launcher's rate limit and the ledger's
//! append-only rule.

use accounts::coins;
use accounts::discord_link::{store_link, DiscordUser};
use e2e::{Stack, StackOptions, BOT_FEED_TOKEN};
use serde_json::{json, Value};
use uuid::Uuid;

async fn link(stack: &Stack, uid: &str, discord_id: &str, username: &str) {
    let who = DiscordUser { id: discord_id.into(), username: username.into(), global_name: None, avatar: None };
    store_link(&stack.pool, uid.parse().unwrap(), &who).await.unwrap();
}

/// A bot call (`token` None: without the key).
async fn bot(stack: &Stack, method: &str, path: &str, token: Option<&str>, body: Value) -> (u16, Value) {
    let url = stack.url(path);
    let mut req = match method {
        "GET" => stack.http.get(url),
        _ => stack.http.post(url).json(&body),
    };
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let r = req.send().await.unwrap();
    let status = r.status().as_u16();
    (status, serde_json::from_str(&r.text().await.unwrap()).unwrap_or(Value::Null))
}

async fn balance_of(stack: &Stack, session: &str) -> i64 {
    let (st, body) = stack.get("/v1/me/coins", Some(session)).await;
    assert_eq!(st, 200, "{body}");
    body["balance"].as_i64().unwrap()
}

fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or("")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn grants_payments_and_the_bot() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, a) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let (sb, b) = stack.create_player("tails@x.test", "Tails", "TAIL").await;
    let (_sc, c) = stack.create_player("amy@x.test", "Amy", "AMY").await;
    let (a_uid, b_uid, c_uid): (Uuid, Uuid, Uuid) =
        (a.uid.parse().unwrap(), b.uid.parse().unwrap(), c.uid.parse().unwrap());
    link(&stack, &a.uid, "111", "knux").await;
    link(&stack, &b.uid, "222", "tails").await;

    assert_eq!(stack.get("/v1/me/coins", None).await.0, 401);
    assert_eq!(stack.get("/v1/me/coins", Some(&sa)).await.1, json!({"balance": 0, "history": []}));

    // An admin's grant (pp-admin coins grant), audit-logged; the note stays out of the player's view.
    let (id, bal) = coins::grant(&stack.pool, a_uid, 1000, "admin-cli:test", Some("event prize")).await.unwrap();
    assert_eq!(bal, 1000);
    let (_, me) = stack.get("/v1/me/coins", Some(&sa)).await;
    assert_eq!(me["balance"], 1000);
    assert_eq!(me["history"][0]["id"], id);
    assert_eq!(me["history"][0]["kind"], "grant");
    assert_eq!(me["history"][0]["counterparty"], Value::Null);
    assert!(me["history"][0].get("note").is_none() && me["history"][0].get("actor").is_none(), "{me}");
    let audit: Vec<(String, String, Value)> =
        sqlx::query_as("SELECT actor, target, detail FROM audit_log WHERE action = 'coins.grant'")
            .fetch_all(&stack.pool)
            .await
            .unwrap();
    assert_eq!(audit.len(), 1);
    assert_eq!((audit[0].0.as_str(), audit[0].1.as_str()), ("admin-cli:test", a.uid.as_str()));
    assert_eq!(audit[0].2["amount"], 1000);
    assert_eq!(audit[0].2["note"], "event prize");
    assert!(matches!(coins::grant(&stack.pool, a_uid, 0, "t", None).await, Err(coins::CoinError::BadAmount)));

    // The launcher pays by connect code (any case).
    let pay = |to: &str, amount: i64, key: &str| json!({"to": to, "amount": amount, "key": key});
    let (st, body) = stack.post("/v1/me/coins/pay", Some(&sa), pay(&b.connect_code.to_lowercase(), 300, "k1")).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!((body["amount"].as_i64(), body["balance"].as_i64()), (Some(300), Some(700)));
    assert_eq!(body["repeated"], false);
    assert_eq!(body["to"]["connectCode"], b.connect_code.as_str());
    assert_eq!(body["to"]["displayName"], "Tails");
    assert!(body["to"].get("discordId").is_none(), "{body}");
    let (_, me_b) = stack.get("/v1/me/coins", Some(&sb)).await;
    assert_eq!(me_b["balance"], 300);
    assert_eq!(me_b["history"][0]["kind"], "pay_in");
    assert_eq!(me_b["history"][0]["delta"], 300);
    assert_eq!(me_b["history"][0]["counterparty"]["connectCode"], a.connect_code.as_str());
    let (_, me) = stack.get("/v1/me/coins", Some(&sa)).await;
    assert_eq!(me["history"][0]["kind"], "pay_out");
    assert_eq!(
        (me["history"][0]["delta"].as_i64(), me["history"][0]["balanceAfter"].as_i64()),
        (Some(-300), Some(700))
    );

    // A retry with the same key pays nothing more and answers the first payment.
    let (st, again) = stack.post("/v1/me/coins/pay", Some(&sa), pay(&b.connect_code, 300, "k1")).await;
    assert_eq!(st, 200, "{again}");
    assert_eq!(again["repeated"], true);
    assert_eq!((again["id"].clone(), again["balance"].as_i64()), (body["id"].clone(), Some(700)));
    assert_eq!((balance_of(&stack, &sa).await, balance_of(&stack, &sb).await), (700, 300));
    // The same key for another payment: refused.
    let (st, r) = stack.post("/v1/me/coins/pay", Some(&sa), pay(&b.connect_code, 301, "k1")).await;
    assert_eq!((st, code(&r)), (409, "key_reused"));
    let (st, r) = stack.post("/v1/me/coins/pay", Some(&sa), pay(&c.connect_code, 300, "k1")).await;
    assert_eq!((st, code(&r)), (409, "key_reused"));
    // Another payer may use the same key.
    let (st, r) = stack.post("/v1/me/coins/pay", Some(&sb), pay(&a.connect_code, 1, "k1")).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(r["repeated"], false);

    // Refusals, nothing moved.
    for (to, amount, key, want) in [
        (b.connect_code.as_str(), 10_000, "k2", (409, "insufficient_funds")),
        (a.connect_code.as_str(), 5, "k3", (400, "self_pay")),
        (b.connect_code.as_str(), 0, "k4", (400, "invalid_amount")),
        (b.connect_code.as_str(), -5, "k5", (400, "invalid_amount")),
        (b.connect_code.as_str(), coins::MAX_MOVE + 1, "k6", (400, "invalid_amount")),
        (b.connect_code.as_str(), 5, "", (400, "invalid_key")),
        (b.connect_code.as_str(), 5, "has space", (400, "invalid_key")),
        ("ZZZZ#9999", 5, "k7", (404, "no_player")),
        ("nonsense", 5, "k8", (404, "no_player")),
    ] {
        let (st, r) = stack.post("/v1/me/coins/pay", Some(&sa), pay(to, amount, key)).await;
        assert_eq!((st, code(&r)), want, "{to} {amount} {key:?}: {r}");
    }
    assert_eq!((balance_of(&stack, &sa).await, balance_of(&stack, &sb).await), (701, 299));

    // A banned recipient can't be paid; a banned payer can't pay through the bot.
    sqlx::query("UPDATE users SET banned_until = now() + interval '1 day' WHERE uid = $1")
        .bind(b_uid)
        .execute(&stack.pool)
        .await
        .unwrap();
    let (st, r) = stack.post("/v1/me/coins/pay", Some(&sa), pay(&b.connect_code, 5, "k9")).await;
    assert_eq!((st, code(&r)), (403, "recipient_banned"));
    let bot_pay = |from: &str, to: Value, amount: i64, key: &str| {
        let mut body = json!({"fromDiscord": from, "amount": amount, "key": key});
        body.as_object_mut().unwrap().extend(to.as_object().unwrap().clone());
        body
    };
    let (st, r) = bot(
        &stack,
        "POST",
        "/v1/bot/coins/pay",
        Some(BOT_FEED_TOKEN),
        bot_pay("222", json!({"toDiscord": "111"}), 5, "i0"),
    )
    .await;
    assert_eq!((st, code(&r)), (403, "banned"));
    let (_, r) = bot(&stack, "GET", "/v1/bot/coins/222", Some(BOT_FEED_TOKEN), Value::Null).await;
    assert_eq!(r["banned"], true);
    sqlx::query("UPDATE users SET banned_until = NULL WHERE uid = $1").bind(b_uid).execute(&stack.pool).await.unwrap();

    // The bot's endpoints: 404 without the key (or with a wrong one).
    for token in [None, Some("wrong"), Some(sa.as_str())] {
        assert_eq!(bot(&stack, "GET", "/v1/bot/coins/111", token, Value::Null).await.0, 404);
        assert_eq!(bot(&stack, "GET", "/v1/bot/coins/top", token, Value::Null).await.0, 404);
        let body = bot_pay("111", json!({"toDiscord": "222"}), 5, "i1");
        assert_eq!(bot(&stack, "POST", "/v1/bot/coins/pay", token, body).await.0, 404);
    }
    let key = Some(BOT_FEED_TOKEN);
    let (st, r) = bot(&stack, "GET", "/v1/bot/coins/111", key, Value::Null).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(
        r,
        json!({"uid": a.uid, "displayName": "Knuckles", "connectCode": a.connect_code, "discordId": "111",
               "balance": 701, "banned": false})
    );
    let (st, r) = bot(&stack, "GET", "/v1/bot/coins/333", key, Value::Null).await;
    assert_eq!((st, code(&r)), (404, "not_linked"));

    // The bot pays Discord user to Discord user, once per interaction.
    let (st, r) =
        bot(&stack, "POST", "/v1/bot/coins/pay", key, bot_pay("111", json!({"toDiscord": "222"}), 50, "i1")).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!((r["balance"].as_i64(), r["repeated"].as_bool()), (Some(651), Some(false)));
    assert_eq!(r["to"]["discordId"], "222");
    let (_, r) =
        bot(&stack, "POST", "/v1/bot/coins/pay", key, bot_pay("111", json!({"toDiscord": "222"}), 50, "i1")).await;
    assert_eq!((r["balance"].as_i64(), r["repeated"].as_bool()), (Some(651), Some(true)));
    let actor: String =
        sqlx::query_scalar("SELECT actor FROM coin_ledger WHERE idem_key = 'i1'").fetch_one(&stack.pool).await.unwrap();
    assert_eq!(actor, "discord:111");
    // ... and to a connect code (Amy has no Discord connected).
    let (st, r) =
        bot(&stack, "POST", "/v1/bot/coins/pay", key, bot_pay("111", json!({"toCode": c.connect_code}), 25, "i2"))
            .await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(r["to"]["displayName"], "Amy");
    for (body, want) in [
        (bot_pay("333", json!({"toDiscord": "222"}), 5, "i3"), (404, "not_linked")),
        (bot_pay("111", json!({"toDiscord": "333"}), 5, "i4"), (404, "not_linked")),
        (bot_pay("111", json!({"toDiscord": "222", "toCode": c.connect_code}), 5, "i5"), (400, "invalid")),
        (bot_pay("111", json!({}), 5, "i6"), (400, "invalid")),
        (bot_pay("111", json!({"toDiscord": "111"}), 5, "i7"), (400, "self_pay")),
        (bot_pay("222", json!({"toDiscord": "111"}), 100_000, "i8"), (409, "insufficient_funds")),
    ] {
        let (st, r) = bot(&stack, "POST", "/v1/bot/coins/pay", key, body.clone()).await;
        assert_eq!((st, code(&r)), want, "{body}: {r}");
    }

    // The top list: connected accounts with a balance only (Amy's 25 isn't listed), largest first.
    let (st, top) = bot(&stack, "GET", "/v1/bot/coins/top", key, Value::Null).await;
    assert_eq!(st, 200, "{top}");
    let rows: Vec<(i64, String, i64)> = top["players"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (p["rank"].as_i64().unwrap(), p["discordId"].as_str().unwrap().to_string(), p["balance"].as_i64().unwrap())
        })
        .collect();
    assert_eq!(rows, vec![(1, "111".to_string(), 626), (2, "222".to_string(), 349)]);
    let (_, top) = bot(&stack, "GET", "/v1/bot/coins/top?limit=1", key, Value::Null).await;
    assert_eq!(top["players"].as_array().unwrap().len(), 1);
    assert_eq!(top["players"][0]["connectCode"], a.connect_code.as_str());

    // Revokes: never below zero.
    assert!(matches!(
        coins::revoke(&stack.pool, c_uid, 26, "admin-cli:test", None).await,
        Err(coins::CoinError::Insufficient { balance: 25 })
    ));
    assert_eq!(coins::revoke(&stack.pool, c_uid, 20, "admin-cli:test", Some("oops")).await.unwrap().1, 5);
    assert_eq!(coins::balance(&stack.pool, c_uid).await.unwrap(), 5);

    // Every balance is its ledger's sum.
    let off: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM coin_balances b
          WHERE b.balance <> COALESCE((SELECT sum(delta) FROM coin_ledger l WHERE l.uid = b.uid), 0)",
    )
    .fetch_one(&stack.pool)
    .await
    .unwrap();
    assert_eq!(off, 0);

    // The ledger is append-only, but an account's deletion takes its rows and blanks it elsewhere.
    assert!(sqlx::query("UPDATE coin_ledger SET delta = 1000000").execute(&stack.pool).await.is_err());
    assert!(sqlx::query("DELETE FROM coin_ledger").execute(&stack.pool).await.is_err());
    assert!(accounts::store::delete_user(&stack.pool, c_uid).await.unwrap());
    let (_, me) = stack.get("/v1/me/coins", Some(&sa)).await;
    let to_amy = me["history"].as_array().unwrap().iter().find(|h| h["delta"] == -25).unwrap().clone();
    assert_eq!(to_amy["counterparty"], Value::Null, "{me}");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM coin_ledger WHERE uid = $1")
        .bind(c_uid)
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn payments_both_ways_at_once_neither_deadlock_nor_overdraw() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, a) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let (sb, b) = stack.create_player("tails@x.test", "Tails", "TAIL").await;
    coins::grant(&stack.pool, a.uid.parse().unwrap(), 100, "test", None).await.unwrap();
    coins::grant(&stack.pool, b.uid.parse().unwrap(), 100, "test", None).await.unwrap();
    let mut tasks = Vec::new();
    for i in 0..40 {
        for (session, to) in [(sa.clone(), b.connect_code.clone()), (sb.clone(), a.connect_code.clone())] {
            let http = stack.http.clone();
            let url = stack.url("/v1/me/coins/pay");
            tasks.push(tokio::spawn(async move {
                let r = http
                    .post(url)
                    .bearer_auth(&session)
                    .json(&json!({"to": to, "amount": 30, "key": format!("race-{i}")}))
                    .send()
                    .await
                    .unwrap();
                let st = r.status().as_u16();
                (st, r.text().await.unwrap())
            }));
        }
    }
    let mut paid = 0;
    for t in tasks {
        let (st, text) = t.await.unwrap();
        match st {
            200 => paid += 1,
            409 => assert!(text.contains("insufficient_funds"), "{text}"),
            _ => panic!("{st}: {text}"),
        }
    }
    assert!(paid > 0);
    let (ba, bb) = (balance_of(&stack, &sa).await, balance_of(&stack, &sb).await);
    assert!(ba >= 0 && bb >= 0);
    assert_eq!(ba + bb, 200, "nothing made or lost");
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM coin_ledger WHERE kind = 'pay_out'")
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    assert_eq!(rows, paid);
    // Each side's balance is 100 minus what it paid plus what it got.
    let sums: Vec<(String, i64)> = sqlx::query_as(
        "SELECT u.connect_code, b.balance - COALESCE(sum(l.delta), 0)::bigint
           FROM coin_balances b JOIN users u ON u.uid = b.uid LEFT JOIN coin_ledger l ON l.uid = b.uid
          GROUP BY u.connect_code, b.balance",
    )
    .fetch_all(&stack.pool)
    .await
    .unwrap();
    assert!(sums.iter().all(|(_, off)| *off == 0), "{sums:?}");
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn launcher_payments_are_rate_limited() {
    let stack = Stack::start(StackOptions { rate_limits: true, ..Default::default() }).await.unwrap();
    let (sa, _) = stack.create_player("knux@x.test", "Knuckles", "KNUX").await;
    let (_, b) = stack.create_player("tails@x.test", "Tails", "TAIL").await;
    for i in 0..10 {
        let (st, r) = stack
            .post("/v1/me/coins/pay", Some(&sa), json!({"to": b.connect_code, "amount": 1, "key": format!("r{i}")}))
            .await;
        assert_eq!((st, code(&r)), (409, "insufficient_funds"), "{r}");
    }
    let (st, r) =
        stack.post("/v1/me/coins/pay", Some(&sa), json!({"to": b.connect_code, "amount": 1, "key": "r10"})).await;
    assert_eq!((st, code(&r)), (429, "rate_limited"));
    stack.shutdown().await;
}
