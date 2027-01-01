//! End-to-end: notifications to every launcher (`docs/social-protocol.md` §11): an admin's `POST /v1/admin/notices`
//! and pp-admin's write to the table reach open launchers, a launcher that opens later gets them in its `welcome`, and
//! a withdrawn one goes from both, as one whose time is over does. Accounts made after one don't get it.

use std::time::{Duration, Instant};

use accounts::notices;
use common::chat::{identity_public, kx_public, random_secret, sign_kx};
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
    let id = random_secret();
    let kx = kx_public(&random_secret());
    let resp = stack
        .http
        .get(stack.url("/v1/social/stream"))
        .bearer_auth(session)
        .header("x-chat-key", hex(&identity_public(&id)))
        .header("x-chat-kx", hex(&kx))
        .header("x-chat-kx-sig", hex(&sign_kx(&id, &format!("dm-{}", user.uid), &kx)))
        .send()
        .await
        .expect("stream");
    assert_eq!(resp.status(), 200);
    Launcher { resp, buf: String::new() }
}

impl Launcher {
    /// The next event of `kind`, others skipped.
    async fn next(&mut self, kind: &str) -> Value {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).collect();
                if !data.is_empty() {
                    let ev: Value = serde_json::from_str(&data).unwrap();
                    if ev["type"] == kind {
                        return ev;
                    }
                }
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.expect("an event in time").unwrap();
            self.buf.push_str(std::str::from_utf8(&chunk.expect("stream still open")).unwrap());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notification_reaches_every_launcher_until_it_is_withdrawn() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (sb, bob) = stack.create_player("bob@example.test", "bob", "bo").await;
    let mut a = connect(&stack, &sa, &alice).await;
    assert_eq!(a.next("welcome").await["notices"], json!([]));

    // Admins only, and never empty.
    let (st, body) = stack.post("/v1/admin/notices", Some(&sa), json!({"text": "hi"})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (403, Some("not_admin")), "{body}");
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'alice@example.test'")
        .execute(&stack.pool)
        .await
        .unwrap();
    let (st, body) = stack.post("/v1/admin/notices", Some(&sa), json!({"text": " \n "})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (400, Some("invalid")), "{body}");

    let text = "Cashbox starts at 6!\nhttps://brawlonline.net/r/KFQBTR";
    let (st, body) = stack.post("/v1/admin/notices", Some(&sa), json!({"text": text, "sound": true})).await;
    assert_eq!(st, 200, "{body}");
    let first = body["notice"].clone();
    assert_eq!((first["text"].as_str(), first["sound"].as_bool()), (Some(text), Some(true)));
    assert_eq!(a.next("notice").await["notice"], first);

    // pp-admin's, which only writes the table.
    let second = notices::send(&stack.pool, "admin-cli:test", "Second", false, None).await.unwrap();
    assert_eq!(a.next("notice").await["notice"], json!(second));

    // A launcher opened later has both.
    let mut b = connect(&stack, &sb, &bob).await;
    assert_eq!(b.next("welcome").await["notices"], json!([first, second]));

    let id = first["id"].as_i64().unwrap();
    assert_eq!(notices::withdraw(&stack.pool, "admin-cli:test", id).await.unwrap().as_deref(), Some(text));
    assert_eq!(notices::withdraw(&stack.pool, "admin-cli:test", id).await.unwrap(), None);
    for l in [&mut a, &mut b] {
        assert_eq!(l.next("notice-gone").await, json!({"type": "notice-gone", "id": id}));
    }
    let mut again = connect(&stack, &sb, &bob).await;
    assert_eq!(again.next("welcome").await["notices"], json!([second]));

    // An account made after it was sent doesn't get it, only what comes next.
    let (sc, carol) = stack.create_player("carol@example.test", "carol", "caro").await;
    let mut c = connect(&stack, &sc, &carol).await;
    assert_eq!(c.next("welcome").await["notices"], json!([]));
    let third = notices::send(&stack.pool, "admin-cli:test", "Third", false, None).await.unwrap();
    assert_eq!(c.next("notice").await["notice"], json!(third));

    // A day after it was sent it goes from open launchers too.
    let day: bool =
        sqlx::query_scalar("SELECT show_until = created_at + interval '24 hours' FROM notices WHERE id = $1")
            .bind(second.id)
            .fetch_one(&stack.pool)
            .await
            .unwrap();
    assert!(day);
    sqlx::query("UPDATE notices SET show_until = now() WHERE id = $1")
        .bind(second.id)
        .execute(&stack.pool)
        .await
        .unwrap();
    for l in [&mut a, &mut again] {
        assert_eq!(l.next("notice-gone").await["id"], json!(second.id));
    }

    let audits: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE action LIKE 'notice.%' ORDER BY id")
            .fetch_all(&stack.pool)
            .await
            .unwrap();
    assert_eq!(audits, ["notice.send", "notice.send", "notice.withdraw", "notice.send"]);
    stack.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notification_to_one_player_reaches_only_their_launcher() {
    let stack = Stack::start(StackOptions::default()).await.unwrap();
    let (sa, alice) = stack.create_player("alice@example.test", "alice", "alic").await;
    let (sb, bob) = stack.create_player("bob@example.test", "bob", "bo").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE email = 'alice@example.test'")
        .execute(&stack.pool)
        .await
        .unwrap();
    let mut a = connect(&stack, &sa, &alice).await;
    let mut b = connect(&stack, &sb, &bob).await;
    a.next("welcome").await;
    b.next("welcome").await;

    let nobody = "00000000-0000-4000-8000-000000000000";
    let (st, body) = stack.post("/v1/admin/notices", Some(&sa), json!({"text": "hi", "to": nobody})).await;
    assert_eq!((st, body["error"]["code"].as_str()), (404, Some("not_found")), "{body}");

    // To Bob, to the admin herself, then to everyone: each launcher's events are only its own, in order.
    let send = |text: &'static str, to: Value| {
        let (stack, sa) = (&stack, &sa);
        async move {
            let (st, body) = stack.post("/v1/admin/notices", Some(sa), json!({"text": text, "to": to})).await;
            assert_eq!(st, 200, "{body}");
            body["notice"].clone()
        }
    };
    let for_bob = send("For Bob", json!(bob.uid)).await;
    let for_alice = send("For Alice", json!(alice.uid)).await;
    let for_all = send("For all", Value::Null).await;
    for (l, own) in [(&mut a, &for_alice), (&mut b, &for_bob)] {
        assert_eq!(l.next("notice").await["notice"], *own);
        assert_eq!(l.next("notice").await["notice"], for_all);
    }
    let mut again = connect(&stack, &sa, &alice).await;
    assert_eq!(again.next("welcome").await["notices"], json!([for_alice, for_all]));

    // Withdrawn: only Bob's launcher is told.
    let id = for_bob["id"].as_i64().unwrap();
    notices::withdraw(&stack.pool, "admin-cli:test", id).await.unwrap();
    assert_eq!(b.next("notice-gone").await["id"], json!(id));
    let all = for_all["id"].as_i64().unwrap();
    notices::withdraw(&stack.pool, "admin-cli:test", all).await.unwrap();
    assert_eq!(again.next("notice-gone").await["id"], json!(all));
    stack.shutdown().await;
}
