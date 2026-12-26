//! End-to-end: the launchers' global chat (`docs/design/global-chat.md`). Postgres + accounts
//! (HTTP, the social stream) + a stand-in for DeepInfra, with launchers made of reqwest.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx, sign_message};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(8);

struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

async fn connect(stack: &Stack, session: &str, user: &UserJson) -> Launcher {
    connect_seeded(stack, session, user, random_secret()).await
}

async fn connect_seeded(stack: &Stack, session: &str, user: &UserJson, id_seed: [u8; 32]) -> Launcher {
    let kx = kx_public(&random_secret());
    let sig = sign_kx(&id_seed, &format!("dm-{}", user.uid), &kx);
    let resp = stack
        .http
        .get(stack.url("/v1/social/stream"))
        .bearer_auth(session)
        .header("x-chat-key", hex(&identity_public(&id_seed)))
        .header("x-chat-kx", hex(&kx))
        .header("x-chat-kx-sig", hex(&sig))
        .send()
        .await
        .expect("stream");
    assert_eq!(resp.status(), 200);
    Launcher { resp, buf: String::new() }
}

impl Launcher {
    /// The next event within `wait` (keep-alive comments skipped), or none.
    async fn next_within(&mut self, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                if !data.is_empty() {
                    return Some(serde_json::from_str(&data).unwrap());
                }
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.ok()?.unwrap();
            self.buf.push_str(std::str::from_utf8(&chunk.expect("stream still open")).unwrap());
        }
    }

    /// The next chat event (`chat` or `chat-delete`), other events skipped.
    async fn next_chat(&mut self) -> Value {
        self.next_chat_within(WAIT).await.expect("a chat event in time")
    }

    async fn next_chat_within(&mut self, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        loop {
            let ev = self.next_within(deadline.saturating_duration_since(Instant::now())).await?;
            if ev["type"] == "chat" || ev["type"] == "chat-delete" {
                return Some(ev);
            }
        }
    }
}

/// A stand-in for DeepInfra: YES for texts with "badword", after 3 s for ones with "slowbad"
/// (the line goes out unchecked and is deleted when the answer comes), NO otherwise.
async fn fake_deepinfra() -> String {
    use axum::{routing::post, Json, Router};
    async fn chat(Json(body): Json<Value>) -> Json<Value> {
        let text = body["messages"][1]["content"].as_str().unwrap_or_default().to_string();
        assert!(text.starts_with("chat message: "), "{text}");
        if text.contains("slowbad") {
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        let word = if text.contains("badword") || text.contains("slowbad") { "YES" } else { "NO" };
        Json(json!({"choices": [{"message": {"role": "assistant", "content": word}}]}))
    }
    let app = Router::new().route("/chat", post(chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}/chat")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn global_chat_lines_filter_mute_and_admin_delete() {
    let url = fake_deepinfra().await;
    let stack = Stack::start(StackOptions { slur_filter_url: Some(url), ..Default::default() }).await.unwrap();
    let (sa, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (sb, bob) = stack.create_player("bob@example.test", "bob", "bo").await;
    let (sc, carol) = stack.create_player("carol@example.test", "carol", "car").await;

    // Only a launcher with its stream open may chat.
    let (st, body) = stack.post("/v1/social/chat", Some(&sa), json!({"text": "hi"})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (409, Some("not_connected")), "{body}");

    let mut a = connect(&stack, &sa, &alice).await;
    assert_eq!(a.next_within(WAIT).await.unwrap()["chat"], json!([]));
    let mut b = connect(&stack, &sb, &bob).await;

    // A line reaches everyone, its author too, named as the online list names them.
    let (st, body) = stack.post("/v1/social/chat", Some(&sa), json!({"text": "  hello\u{200b} everyone "})).await;
    assert_eq!(st, 200, "{body}");
    let hello = body["line"]["id"].as_i64().unwrap();
    assert_eq!(body["line"]["text"], "hello everyone");
    for l in [&mut a, &mut b] {
        let ev = l.next_chat().await;
        assert_eq!(ev["line"]["id"].as_i64(), Some(hello));
        assert_eq!(ev["line"]["displayName"], "alice");
        assert_eq!(ev["line"]["connectCode"], alice.connect_code.as_str());
        assert_eq!(ev["line"]["uid"], alice.uid.as_str());
    }

    // A flagged line goes nowhere: the author's launcher is told to drop it.
    let (st, body) = stack.post("/v1/social/chat", Some(&sb), json!({"text": "you badword"})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (422, Some("filtered")), "{body}");

    // A muted author's line reaches only them.
    sqlx::query("UPDATE users SET chat_muted_at = now() WHERE uid = $1::uuid")
        .bind(&bob.uid)
        .execute(&stack.pool)
        .await
        .unwrap();
    let (st, body) = stack.post("/v1/social/chat", Some(&sb), json!({"text": "psst"})).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(b.next_chat().await["line"]["text"], "psst");
    assert!(a.next_chat_within(Duration::from_millis(500)).await.is_none(), "alice must not get bob's muted line");

    // The model is slow: the line goes out, then is deleted for everyone when it says YES.
    let started = Instant::now();
    let (st, body) = stack.post("/v1/social/chat", Some(&sa), json!({"text": "a slowbad one"})).await;
    assert_eq!(st, 200, "{body}");
    assert!(started.elapsed() < Duration::from_millis(2500), "the line waited {:?}", started.elapsed());
    let slow = body["line"]["id"].as_i64().unwrap();
    assert_eq!(a.next_chat().await["line"]["id"].as_i64(), Some(slow));
    assert_eq!(b.next_chat().await["line"]["id"].as_i64(), Some(slow));
    for l in [&mut a, &mut b] {
        assert_eq!(l.next_chat().await, json!({"type": "chat-delete", "id": slow}));
    }

    // An admin deletes a line for everyone; nobody else may.
    let (st, _) = stack.delete(&format!("/v1/admin/chat/{hello}"), Some(&sb)).await;
    assert_eq!(st, 403);
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'alice@example.test'")
        .execute(&stack.pool)
        .await
        .unwrap();
    let (st, body) = stack.delete(&format!("/v1/admin/chat/{hello}"), Some(&sa)).await;
    assert_eq!(st, 204, "{body}");
    for l in [&mut a, &mut b] {
        assert_eq!(l.next_chat().await, json!({"type": "chat-delete", "id": hello}));
    }
    let (st, _) = stack.delete("/v1/admin/chat/999999", Some(&sa)).await;
    assert_eq!(st, 404);

    // A new launcher's welcome has only what everyone still sees.
    let (st, _) = stack.post("/v1/social/chat", Some(&sa), json!({"text": "still here"})).await;
    assert_eq!(st, 200);
    let mut c = connect(&stack, &sc, &carol).await;
    let w = c.next_within(WAIT).await.unwrap();
    let texts: Vec<&str> = w["chat"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["still here"]);

    // Scrolling up reads older lines a page at a time: only what everyone saw.
    for i in 0..3 {
        let (st, _) = stack.post("/v1/social/chat", Some(&sc), json!({"text": format!("carol {i}")})).await;
        assert_eq!(st, 200);
    }
    let (st, p1) = stack.get("/v1/social/chat?limit=2", Some(&sb)).await;
    assert_eq!(st, 200, "{p1}");
    let texts = |p: &Value| {
        p["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!((texts(&p1), p1["more"].as_bool()), (vec!["carol 1".to_string(), "carol 2".to_string()], Some(true)));
    let first = p1["lines"][0]["id"].as_i64().unwrap();
    let (_, p2) = stack.get(&format!("/v1/social/chat?before={first}&limit=2"), Some(&sb)).await;
    assert_eq!(
        (texts(&p2), p2["more"].as_bool()),
        (vec!["still here".to_string(), "carol 0".to_string()], Some(false))
    );
    let (st, _) = stack.get("/v1/social/chat", None).await;
    assert_eq!(st, 401);

    // Everything is kept for moderation, with the filter's and the admin's audit rows.
    let rows: Vec<(String, bool, bool, Option<String>)> =
        sqlx::query_as("SELECT text, muted, flagged, deleted_by FROM global_chat_lines ORDER BY id")
            .fetch_all(&stack.pool)
            .await
            .unwrap();
    let admin = format!("launcher:{}", alice.uid);
    assert_eq!(
        rows,
        [
            ("hello everyone".to_string(), false, false, Some(admin.clone())),
            ("you badword".to_string(), false, true, Some("slur-filter".to_string())),
            ("psst".to_string(), true, false, None),
            ("a slowbad one".to_string(), false, true, Some("slur-filter".to_string())),
            ("still here".to_string(), false, false, None),
            ("carol 0".to_string(), false, false, None),
            ("carol 1".to_string(), false, false, None),
            ("carol 2".to_string(), false, false, None),
        ]
    );
    let audit: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, action FROM audit_log WHERE action LIKE 'chat.%' ORDER BY id")
            .fetch_all(&stack.pool)
            .await
            .unwrap();
    assert_eq!(
        audit,
        [
            ("slur-filter".to_string(), "chat.filtered".to_string()),
            ("slur-filter".to_string(), "chat.filtered".to_string()),
            (admin, "chat.delete".to_string()),
        ]
    );

    // The Discord bot's feed: every line, the muted and filtered ones too, and the deletions with
    // who made them. Only with its key; anyone else gets 404.
    let (st, _) = stack.get("/v1/bot/chat?after=0", Some(&sa)).await;
    assert_eq!(st, 404);
    let (st, _) = stack.get("/v1/bot/chat?after=0", Some("wrong")).await;
    assert_eq!(st, 404);
    // A line is in the feed once it's 2 s old (so the bot's cursor never skips one).
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let (st, first) = stack.get("/v1/bot/chat", Some(e2e::BOT_FEED_TOKEN)).await;
    assert_eq!(st, 200, "{first}");
    assert_eq!((first["lines"].as_array().unwrap().len(), first["deleted"].as_array().unwrap().len()), (0, 0));
    let last = first["lastId"].as_i64().unwrap();
    let (_, feed) =
        stack.get("/v1/bot/chat?after=0&deletedSince=2000-01-01T00:00:00Z", Some(e2e::BOT_FEED_TOKEN)).await;
    let lines = feed["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 8, "{feed}");
    assert_eq!(lines.last().unwrap()["id"].as_i64(), Some(last));
    let marks = |l: &Value| {
        (
            l["text"].as_str().unwrap().to_string(),
            l["muted"].as_bool().unwrap(),
            l["flagged"].as_bool().unwrap(),
            l["deletedBy"].as_str().map(str::to_string),
        )
    };
    assert_eq!(marks(&lines[0]), ("hello everyone".into(), false, false, Some("alice".into())));
    assert_eq!(lines[0]["displayName"], "alice");
    assert_eq!(lines[0]["connectCode"], alice.connect_code.as_str());
    assert_eq!(marks(&lines[1]), ("you badword".into(), false, true, Some("slur-filter".into())));
    assert_eq!(marks(&lines[2]), ("psst".into(), true, false, None));
    let deleted: Vec<&str> = feed["deleted"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(deleted, ["you badword", "a slowbad one", "hello everyone"]);
    let (_, feed) = stack.get(&format!("/v1/bot/chat?after={}", last - 2), Some(e2e::BOT_FEED_TOKEN)).await;
    let texts: Vec<&str> = feed["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["carol 1", "carol 2"]);
    let (_, feed) = stack.get(&format!("/v1/bot/chat?after={last}"), Some(e2e::BOT_FEED_TOKEN)).await;
    assert_eq!(feed["lines"], json!([]));

    // Alice is an admin now: her lines are not filtered.
    let (st, body) = stack.post("/v1/social/chat", Some(&sa), json!({"text": "you badword"})).await;
    assert_eq!((st, body["line"]["text"].as_str()), (200, Some("you badword")), "{body}");
    stack.shutdown().await;
}

/// The Discord bot's mod tools (Sarah's board, 2026-12-04): with its key and a moderator's name it
/// uses the admin endpoints (looks players up, reads their last lines, mutes, renames, locks, bans
/// and deletes lines), each change audit-logged as `discord:<name>`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn discord_bot_moderates() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let mut a = connect(&stack, &sa, &alice).await;
    assert_eq!(a.next_within(WAIT).await.unwrap()["chat"], json!([]));
    let mut ids = Vec::new();
    for i in 0..3 {
        let (st, body) = stack.post("/v1/social/chat", Some(&sa), json!({"text": format!("line {i}")})).await;
        assert_eq!(st, 200, "{body}");
        ids.push(body["line"]["id"].as_i64().unwrap());
        a.next_chat().await;
    }
    let bot = |req: reqwest::RequestBuilder| req.bearer_auth(e2e::BOT_FEED_TOKEN).header("x-moderator", "modder");
    let send = |req: reqwest::RequestBuilder| async move {
        let resp = req.send().await.unwrap();
        let st = resp.status().as_u16();
        (st, resp.json::<Value>().await.unwrap_or(Value::Null))
    };

    // The key alone isn't enough: the bot says which moderator it acts for.
    let (st, _) = stack.get("/v1/admin/players?q=ALIC", Some(e2e::BOT_FEED_TOKEN)).await;
    assert_eq!(st, 400);
    // A search by code or name.
    let (st, body) = send(bot(stack.http.get(stack.url("/v1/admin/players?q=alic%23")))).await;
    assert_eq!(st, 200, "{body}");
    assert_eq!(body["players"][0]["uid"], alice.uid.as_str());
    let user = |path: &str| stack.url(&format!("/v1/admin/users/{}{path}", alice.uid));
    let (_, lines) = send(bot(stack.http.get(user("/chat?limit=2")))).await;
    let texts: Vec<&str> = lines["lines"].as_array().unwrap().iter().map(|l| l["text"].as_str().unwrap()).collect();
    assert_eq!(texts, ["line 2", "line 1"]);

    // Toggles, and a rename with the name locked.
    let (st, u) = send(bot(stack.http.put(user("/muted"))).json(&json!({"muted": true}))).await;
    assert_eq!((st, u["muted"].as_bool()), (200, Some(true)), "{u}");
    let (st, u) =
        send(bot(stack.http.put(user(""))).json(&json!({"displayName": "renamed", "nameLocked": true}))).await;
    assert_eq!((st, u["displayName"].as_str(), u["nameLocked"].as_bool()), (200, Some("renamed"), Some(true)), "{u}");
    let (st, u) = send(bot(stack.http.put(user(""))).json(&json!({"socialsLocked": true, "clearSocials": true}))).await;
    assert_eq!((st, u["socialsLocked"].as_bool()), (200, Some(true)), "{u}");

    // A line deleted in #logs goes for everyone.
    let (st, _) = send(bot(stack.http.delete(stack.url(&format!("/v1/admin/chat/{}", ids[0]))))).await;
    assert_eq!(st, 204);
    assert_eq!(a.next_chat().await, json!({"type": "chat-delete", "id": ids[0]}));
    let (_, lines) = send(bot(stack.http.get(user("/chat")))).await;
    assert_eq!(lines["lines"][2]["deletedBy"], "discord:modder");

    let (st, u) = send(bot(stack.http.put(user("/banned"))).json(&json!({"banned": true}))).await;
    assert_eq!((st, u["banned"].as_bool()), (200, Some(true)), "{u}");

    let audit: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, action FROM audit_log WHERE target = $1 OR action = 'chat.delete' ORDER BY id")
            .bind(&alice.uid)
            .fetch_all(&stack.pool)
            .await
            .unwrap();
    let actions: Vec<&str> = audit.iter().map(|(_, a)| a.as_str()).collect();
    assert_eq!(
        actions,
        [
            "user.mute",
            "user.rename",
            "user.lock_name",
            "user.lock_socials",
            "user.clear_socials",
            "chat.delete",
            "user.ban"
        ]
    );
    assert!(audit.iter().all(|(actor, _)| actor == "discord:modder"), "{audit:?}");
    stack.shutdown().await;
}

/// Report message (Sarah's board, 2026-12-04): a global chat line (with the lines before it, from
/// accounts' own copy) and a launcher's DMs (each signature checked against the sender's identity
/// keys) go to `chat_reports`, which `admin chat-reports` and the board read.
#[tokio::test]
async fn players_report_global_lines_and_dms() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (sb, bob) = stack.create_player("bob@example.test", "bob", "bo").await;
    let alice_seed = random_secret();
    let mut a = connect_seeded(&stack, &sa, &alice, alice_seed).await;
    let mut b = connect(&stack, &sb, &bob).await;
    a.next_within(WAIT).await.unwrap();
    b.next_within(WAIT).await.unwrap();

    let mut ids = Vec::new();
    for (session, text) in [(&sa, "one"), (&sb, "two"), (&sa, "three")] {
        let (st, body) = stack.post("/v1/social/chat", Some(session), json!({ "text": text })).await;
        assert_eq!(st, 200, "{body}");
        ids.push(body["line"]["id"].as_i64().unwrap());
    }

    // A line: it and the lines before it, everyone's, all verified.
    let (st, body) = stack.post(&format!("/v1/social/chat/{}/report", ids[2]), Some(&sb), json!({})).await;
    assert_eq!(st, 204, "{body}");
    let (group, reporter, reported, messages, verified, total): (String, String, String, Value, i32, i32) =
        sqlx::query_as(
            "SELECT group_id, reporter::text, reported::text, messages, verified, total FROM chat_reports ORDER BY id DESC LIMIT 1",
        )
        .fetch_one(&stack.pool)
        .await
        .unwrap();
    assert_eq!((group.as_str(), reporter, reported), ("global-chat", bob.uid.clone(), alice.uid.clone()));
    let texts: Vec<&str> = messages.as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect();
    let code = |u: &UserJson| u.connect_code.clone();
    assert_eq!(
        texts,
        [
            format!("alice ({}): one", code(&alice)),
            format!("bob ({}): two", code(&bob)),
            format!("alice ({}): three", code(&alice))
        ]
    );
    assert_eq!((verified, total), (3, 3));
    // Not one's own line, nor one that isn't kept.
    let (st, _) = stack.post(&format!("/v1/social/chat/{}/report", ids[1]), Some(&sb), json!({})).await;
    assert_eq!(st, 400);
    let (st, _) = stack.post("/v1/social/chat/999999/report", Some(&sb), json!({})).await;
    assert_eq!(st, 404);

    // DMs: the signatures alice's key made in her conversation with bob verify; a forged one doesn't.
    let deadline = Instant::now() + WAIT;
    while common::db::fetch_chat_keys(&stack.pool, alice.uid.parse().unwrap()).await.unwrap().is_empty() {
        assert!(Instant::now() < deadline, "alice's chat key was never recorded");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let group = if alice.uid < bob.uid {
        format!("dm-{}-{}", alice.uid, bob.uid)
    } else {
        format!("dm-{}-{}", bob.uid, alice.uid)
    };
    let genuine = sign_message(&alice_seed, &group, &alice.uid, 1, b"you're bad");
    let forged = sign_message(&random_secret(), &group, &alice.uid, 2, b"i cheat");
    let elsewhere = sign_message(&alice_seed, "room-ABCD-1", &alice.uid, 3, b"other group");
    let msgs = json!([
        {"seq": 1, "text": "you're bad", "sig": hex(&genuine)},
        {"seq": 2, "text": "i cheat", "sig": hex(&forged)},
        {"seq": 3, "text": "other group", "sig": hex(&elsewhere)},
    ]);
    let (st, body) = stack.post("/v1/social/dm/report", Some(&sb), json!({"from": alice.uid, "messages": msgs})).await;
    assert_eq!(st, 204, "{body}");
    let (got_group, reported, messages, verified, total): (String, String, Value, i32, i32) = sqlx::query_as(
        "SELECT group_id, reported::text, messages, verified, total FROM chat_reports ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&stack.pool)
    .await
    .unwrap();
    assert_eq!((got_group, reported), (group, alice.uid.clone()));
    assert_eq!((verified, total), (1, 3));
    assert_eq!(messages[0]["verified"], true);
    assert_eq!(messages[0]["text"], "you're bad");
    // Not about oneself, nor malformed.
    let (st, _) = stack.post("/v1/social/dm/report", Some(&sb), json!({"from": bob.uid, "messages": []})).await;
    assert_eq!(st, 400);
    let (st, _) =
        stack.post("/v1/social/dm/report", Some(&sb), json!({"from": alice.uid, "messages": [{"seq": 1}]})).await;
    assert_eq!(st, 400);
    stack.shutdown().await;
}
