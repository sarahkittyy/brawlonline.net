//! The social client against a fake accounts server (a real HTTP server on this computer,
//! tests/common), and what it sends against the recorded requests (tests/golden/wire.json).

mod common;

use common::*;
use ppo_social::chat_history::{ChatHistory, ChatHistoryOptions};
use ppo_social::crypto::*;
use ppo_social::shared_files::{
    read_hidden, read_hidden_file, synced_hidden_file, write_hidden, HIDDEN_FILE, IDENTITY_FILE,
};
use ppo_social::social_client::{SocialClient, SocialClientDeps};
use ppo_social::types::*;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A player on the other end, with real keys.
struct FakePeer {
    uid: String,
    seed: [u8; 32],
    kx_secret: [u8; 32],
    seq: u64,
    member: Value,
}

fn fake_peer(uid: &str, name: &str, code: &str) -> FakePeer {
    let seed = random_secret();
    let kx_secret = random_secret();
    let kx = kx_public(&kx_secret);
    let member = json!({
        "uid": uid,
        "displayName": name,
        "connectCode": code,
        "idKey": to_hex(&identity_public(&seed)),
        "kx": to_hex(&kx),
        "kxSig": to_hex(&sign_kx(&seed, &session_group(uid), &kx)),
    });
    FakePeer { uid: uid.to_owned(), seed, kx_secret, seq: 0, member }
}

/// `{ ...base, ...over }`
fn with(base: &Value, over: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in over.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

fn to_json<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

/// `Math.random`, which a test can pin.
type Draws = Arc<Mutex<Option<VecDeque<f64>>>>;

struct Fixture {
    dir: PathBuf,
    server: Server,
    client: SocialClient,
    events: Arc<Mutex<Vec<SocialEvent>>>,
    bob: FakePeer,
    history: Option<Arc<ChatHistory>>,
    draws: Draws,
}

fn new_client(server: &Server, dir: &Path, history: Option<Arc<ChatHistory>>, draws: &Draws) -> SocialClient {
    let (online_dir, draws) = (dir.to_owned(), draws.clone());
    SocialClient::new(SocialClientDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        online_dir: Arc::new(move || Ok(online_dir.clone())),
        history,
        http: Some(server.http()),
        now: None,
        sleep: Some(Arc::new(|_, _| Box::pin(async {}))),
        random: Some(Arc::new(move || match draws.lock().unwrap().as_mut() {
            Some(draws) => draws.pop_front().unwrap_or(0.99),
            None => ppo_social::js::math_random(),
        })),
    })
}

impl Fixture {
    /// The `beforeEach` of "social client".
    async fn new() -> Fixture {
        let dir = temp_dir("social-");
        let server = Server::start().await;
        let history = Arc::new(ChatHistory::new(dir.join("chat-history"), ChatHistoryOptions::default()));
        let draws: Draws = Arc::default();
        let client = new_client(&server, &dir, Some(history.clone()), &draws);
        let events: Arc<Mutex<Vec<SocialEvent>>> = Arc::default();
        let seen = events.clone();
        let _ = client.on_event(move |e| seen.lock().unwrap().push(e.clone()));
        let bob = fake_peer(BOB, "bob", "BO#7");
        let fx = Fixture { dir, server, client, events, bob, history: Some(history), draws };
        fx.connect(json!({ "type": "welcome", "you": ME, "online": [fx.bob.member], "room": null })).await;
        fx
    }

    /// The `start` of "friends and the account's ignore list": connects with the server's answers in
    /// place before the welcome.
    async fn start(routes: Vec<(String, Route)>, file: Option<&[&str]>, synced: Option<&[&str]>) -> Fixture {
        let dir = temp_dir("social-friends-");
        let uids = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        if let Some(file) = file {
            write_hidden(&dir, &uids(file), HIDDEN_FILE).await.unwrap();
        }
        if let Some(synced) = synced {
            write_hidden(&dir, &uids(synced), &synced_hidden_file(ME)).await.unwrap();
        }
        let server = Server::start().await;
        for (key, route) in routes {
            server.route(&key, move |body| route(body));
        }
        let draws: Draws = Arc::default();
        let client = new_client(&server, &dir, None, &draws);
        let events: Arc<Mutex<Vec<SocialEvent>>> = Arc::default();
        let seen = events.clone();
        let _ = client.on_event(move |e| seen.lock().unwrap().push(e.clone()));
        let bob = fake_peer(BOB, "bob", "BO#7");
        let fx = Fixture { dir, server, client, events, bob, history: None, draws };
        fx.connect(json!({ "type": "welcome", "you": ME, "online": [], "room": null })).await;
        fx
    }

    /// Connects and waits for all the welcome sets off (a request is counted when the server reads it).
    async fn connect(&self, welcome: Value) {
        let streams = self.server.streams();
        self.client.connect(ME).await.unwrap();
        self.until(|s| s.status == SocialStatus::Connecting).await;
        tick().await;
        // The welcome is for this connection's stream: after a disconnect the server may not have seen yet that
        // the stream before it is gone.
        until(|| self.server.streams() > streams).await;
        self.server.welcome(welcome).await;
        self.until(|s| s.status == SocialStatus::Online).await;
    }

    /// The `afterEach`.
    async fn finish(self) {
        self.client.disconnect();
        if let Some(history) = &self.history {
            history.flush().await;
        }
        // The client's last file writes may still be on their way.
        tick().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn state(&self) -> SocialState {
        (*self.client.get_state()).clone()
    }

    /// The state as the page gets it.
    fn json(&self) -> Value {
        to_json(&self.state())
    }

    async fn until(&self, pred: impl Fn(&SocialState) -> bool) {
        until(|| self.client.with_state(&pred)).await
    }

    fn events(&self) -> Vec<Value> {
        self.events.lock().unwrap().iter().map(to_json).collect()
    }

    fn events_of(&self, kind: &str) -> Vec<Value> {
        self.events().into_iter().filter(|e| e["type"] == kind).collect()
    }

    fn lines(&self, uid: &str) -> Vec<ChatLine> {
        self.state().conversations.get(uid).map(|c| c.lines.clone()).unwrap_or_default()
    }
}

/// A DM from `peer`, sealed to the client's session key.
fn dm_from(server: &Server, peer: &mut FakePeer, text: &str, seq: Option<u64>, tamper: bool) -> Value {
    let group = dm_group(ME, &peer.uid);
    let seq = seq.unwrap_or_else(|| {
        peer.seq += 1;
        peer.seq
    });
    let bytes = text.as_bytes();
    let sig = sign_message(&peer.seed, &group, &peer.uid, seq, bytes);
    let key = pair_key(&group, &peer.kx_secret, &server.my_kx()).unwrap();
    let mut sealed = seal(&key, &random_nonce(), &box_ad(&group, &peer.uid, ME), &encode_plaintext(seq, &sig, bytes));
    if tamper {
        *sealed.last_mut().unwrap() ^= 1;
    }
    json!({ "type": "dm", "from": peer.uid, "kx": peer.member["kx"], "box": to_hex(&sealed) })
}

fn refused(message: &str) -> SendResult {
    SendResult::refused(message)
}

// -------------------------------------------------------------------- social client: global chat

fn chat_line(id: i64, uid: &str, name: &str, text: &str) -> Value {
    json!({
        "id": id,
        "uid": uid,
        "displayName": name,
        "connectCode": if name == "me" { "ME#1" } else { "BO#7" },
        "main": "fox",
        "text": text,
        "at": "2026-12-02T20:00:00Z",
    })
}

fn texts(fx: &Fixture) -> Vec<String> {
    let chat = fx.state().global_chat.unwrap_or_default();
    chat.lines.iter().map(|l| format!("{}{}", l.text, if l.is_pending() { "?" } else { "" })).collect()
}

async fn welcome(fx: &Fixture, chat: Vec<Value>, shown: Option<usize>) {
    let shown = shown.unwrap_or(chat.len());
    // Waits for the welcome's requests too: none of them is on its way any more when the test makes its own.
    // (Else the welcome's last request, for the feeds, can go out after the test's.)
    fx.server
        .welcome(json!({
            "type": "welcome",
            "you": ME,
            "online": [fx.bob.member],
            "room": null,
            "chat": chat,
            "self": { "uid": ME, "displayName": "me", "connectCode": "ME#1", "main": "marth" },
        }))
        .await;
    fx.until(|s| s.global_chat.as_ref().map(|g| g.lines.len()) == Some(shown)).await;
}

#[tokio::test]
async fn global_chat_keeps_the_welcomes_lines_adds_new_ones_and_drops_deleted_ones() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![chat_line(1, BOB, "bob", "first"), json!({ "id": 2, "text": "no author" })], Some(1)).await;
    assert_eq!(texts(&fx), ["first"]);
    let author = fx.state().global_chat.unwrap().lines[0].author.clone();
    assert_eq!((author.display_name.as_str(), author.main.as_deref()), ("bob", Some("fox")));
    fx.server.send(json!({ "type": "chat", "line": chat_line(3, BOB, "bob", "second") })).await;
    fx.server.send(json!({ "type": "chat", "line": chat_line(3, BOB, "bob", "second") })).await;
    until(|| texts(&fx).len() == 2).await;
    fx.server.send(json!({ "type": "chat-delete", "id": 1 })).await;
    until(|| texts(&fx).len() == 1).await;
    assert_eq!(texts(&fx), ["second"]);
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_shows_the_players_own_line_at_once_then_the_servers_in_its_place() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![], None).await;
    fx.server.route("POST /v1/social/chat", |_| json!({ "line": chat_line(9, ME, "me", "hi all") }));
    // The call runs to its first wait at its first poll.
    let mut sent = Box::pin(fx.client.send_global("  hi   all "));
    assert!(futures::poll!(&mut sent).is_pending());
    assert_eq!(texts(&fx), ["hi all?"]);
    assert_eq!(fx.state().global_chat.unwrap().lines[0].author.main.as_deref(), Some("marth"));
    assert_eq!(sent.await, SendResult::Ok);
    assert_eq!(texts(&fx), ["hi all"]);
    let last = fx.server.calls().pop().unwrap();
    assert_eq!((last.method.as_str(), last.path.as_str()), ("POST", "/v1/social/chat"));
    ppo_common::assert_json_eq!(last.body, Some(json!({ "text": "hi all" })));
    // The event for it comes too: it isn't shown twice.
    fx.server.send(json!({ "type": "chat", "line": chat_line(9, ME, "me", "hi all") })).await;
    tick().await;
    assert_eq!(texts(&fx), ["hi all"]);
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_lets_the_streams_copy_of_the_players_own_line_take_the_pending_ones_place() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![], None).await;
    let server = fx.server.clone();
    fx.server.route("POST /v1/social/chat", move |_| {
        server.send_now(&json!({ "type": "chat", "line": chat_line(4, ME, "me", "quick") }));
        json!({ "line": chat_line(4, ME, "me", "quick") })
    });
    fx.client.send_global("quick").await;
    tick().await;
    assert_eq!(texts(&fx), ["quick"]);
    fx.finish().await;
}

/// The server's answer to a line and the stream's copy of it come in either order, among other players' lines: once
/// shown, the player's line is in every list the page gets, once, and the page gets the last one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn global_chat_keeps_the_players_own_line_in_every_list_whichever_copy_comes_first() {
    use std::sync::atomic::{AtomicI64, Ordering};
    let fx = Fixture::new().await;
    welcome(&fx, vec![], None).await;
    let told: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let seen = told.clone();
    let _ = fx.client.on_state(move |s| {
        let lines = s.global_chat.as_ref().map(|g| g.lines.clone()).unwrap_or_default();
        seen.lock().unwrap().push(lines.iter().map(|l| l.text.clone()).collect());
    });
    let ids = Arc::new(AtomicI64::new(1));
    let server = fx.server.clone();
    fx.server.route("POST /v1/social/chat", move |body| {
        let text = body["text"].as_str().unwrap().to_owned();
        let n: u64 = text.rsplit(' ').next().unwrap().parse().unwrap();
        let id = ids.fetch_add(2, Ordering::Relaxed);
        let line = chat_line(id, ME, "me", &text);
        let (server, copy) = (server.clone(), json!({ "type": "chat", "line": line }));
        let other = json!({ "type": "chat", "line": chat_line(id + 1, BOB, "bob", &format!("other {n}")) });
        let wait = std::time::Duration::from_millis(n % 4 * 3);
        if n % 2 == 0 {
            server.send_now(&copy);
            server.send_now(&other);
            std::thread::sleep(wait);
        } else {
            std::thread::spawn(move || {
                server.send_now(&other);
                std::thread::sleep(wait);
                server.send_now(&copy);
            });
        }
        json!({ "line": line })
    });
    const SENDS: usize = 120;
    for batch in 0..SENDS / 4 {
        let texts: Vec<String> = (0..4).map(|i| format!("mine {}", batch * 4 + i)).collect();
        futures::future::join_all(texts.iter().map(|t| fx.client.send_global(t))).await;
    }
    fx.until(|s| s.global_chat.as_ref().is_some_and(|g| g.lines.len() == 2 * SENDS && g.lines.iter().all(|l| l.id > 0))).await;
    until(|| told.lock().unwrap().last() == Some(&texts(&fx))).await;
    let told = told.lock().unwrap();
    for n in 0..SENDS {
        let mine = format!("mine {n}");
        let first = told.iter().position(|lines| lines.contains(&mine)).unwrap();
        for (i, lines) in told.iter().enumerate().skip(first) {
            assert_eq!(lines.iter().filter(|l| **l == mine).count(), 1, "{mine} in list {i}, first in {first}");
        }
    }
    drop(told);
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_drops_a_line_the_filter_flags_without_a_word_and_one_the_server_refuses_with_its_reason() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![chat_line(1, BOB, "bob", "first")], None).await;
    fx.server.route("POST /v1/social/chat", |_| {
        json!({ "__reply": { "status": 422, "body": { "error": { "code": "filtered", "message": "Message not sent." } } } })
    });
    assert_eq!(fx.client.send_global("something bad").await, SendResult::Ok);
    assert_eq!(texts(&fx), ["first"]);
    fx.server.route("POST /v1/social/chat", |_| {
        json!({ "__reply": {
            "status": 429,
            "body": { "error": { "code": "rate_limited", "message": "You're sending messages too fast." } },
        } })
    });
    assert_eq!(fx.client.send_global("again").await, refused("You're sending messages too fast."));
    assert_eq!(texts(&fx), ["first"]);
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_reads_older_pages_before_the_first_line_while_the_server_has_more() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![chat_line(10, BOB, "bob", "ten")], None).await;
    fx.server.route("GET /v1/social/chat", |_| {
        json!({
            "lines": [chat_line(8, BOB, "bob", "eight"), chat_line(9, BOB, "bob", "nine"), chat_line(10, BOB, "bob", "ten")],
            "more": false,
        })
    });
    fx.client.load_older_global().await;
    assert_eq!(texts(&fx), ["eight", "nine", "ten"]);
    assert!(!fx.state().global_chat.unwrap().more);
    let reads = || fx.server.calls().iter().filter(|c| c.path == "/v1/social/chat" && c.method == "GET").count();
    let before = reads();
    fx.client.load_older_global().await;
    assert_eq!(reads(), before);
    // The page asked for is the one before the first line.
    assert!(fx.server.requests().iter().any(|r| r.line == "GET /v1/social/chat?limit=50&before=10 HTTP/1.1"));
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_deletes_a_line_for_an_admin() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![chat_line(1, BOB, "bob", "first"), chat_line(2, BOB, "bob", "second")], None).await;
    fx.server.route("DELETE /v1/admin/chat/1", |_| Value::Null);
    assert_eq!(fx.client.delete_global(Some(1)).await, SendResult::Ok);
    assert_eq!(texts(&fx), ["second"]);
    fx.finish().await;
}

#[tokio::test]
async fn notices_come_with_the_welcome_and_live_and_go_when_withdrawn() {
    let notice = |id: i64, text: &str, until: &str, sound: bool| {
        json!({ "id": id, "text": text, "sound": sound, "at": "2020-01-01T00:00:00Z", "until": until })
    };
    let (old, later) = ("2020-01-01T12:00:00Z", "2999-01-01T00:00:00Z");
    let hello = |notices: Value| {
        json!({
            "type": "welcome", "you": ME, "online": [], "room": null, "chat": [],
            "self": { "uid": ME, "displayName": "me", "connectCode": "ME#1" }, "notices": notices,
        })
    };
    let ids = |fx: &Fixture| fx.state().notices.map(|l| l.iter().map(|n| n.id).collect::<Vec<_>>());
    let fx = Fixture::new().await;
    // Nothing yet: the state has no `notices` (as from an older server).
    fx.server.welcome(hello(json!([]))).await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    assert_eq!(ids(&fx), None);

    // Live, with its sound told; the same one again is not a new one.
    let first = notice(1, "Bracket at 6!\nhttps://brawlonline.net/r/KFQBTR", old, true);
    fx.server.send(json!({ "type": "notice", "notice": first })).await;
    fx.server.send(json!({ "type": "notice", "notice": first })).await;
    fx.server.send(json!({ "type": "notice", "notice": notice(2, "Second", later, false) })).await;
    fx.server.send(json!({ "type": "notice", "notice": notice(3, "  ", later, true) })).await;
    until(|| ids(&fx) == Some(vec![1, 2])).await;
    ppo_common::assert_json_eq!(
        fx.events_of("notice"),
        json!([{ "type": "notice", "sound": true }, { "type": "notice", "sound": false }])
    );
    ppo_common::assert_json_eq!(
        fx.json()["notices"][0],
        json!({ "id": 1, "text": "Bracket at 6!\nhttps://brawlonline.net/r/KFQBTR", "at": 1577836800000_i64 })
    );

    // A new welcome: 1 was only past its time (it stays), 2 was withdrawn while the stream was away.
    fx.server.welcome(hello(json!([notice(4, "Fourth", later, true)]))).await;
    until(|| ids(&fx) == Some(vec![1, 4])).await;
    assert_eq!(fx.events_of("notice").len(), 2);

    fx.server.send(json!({ "type": "notice-gone", "id": 1 })).await;
    until(|| ids(&fx) == Some(vec![4])).await;
    fx.finish().await;
}

#[tokio::test]
async fn an_admin_sends_a_notice() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![], None).await;
    for (to, body) in [
        (None, json!({ "text": "Bracket at 6!", "sound": true })),
        (Some(BOB), json!({ "text": "Bracket at 6!", "sound": true, "to": BOB })),
    ] {
        assert_eq!(fx.client.send_notice("Bracket at 6!", true, to).await, SendResult::Ok);
        let last = fx.server.posts().pop().unwrap();
        ppo_common::assert_json_eq!((last.path.as_str(), last.body), ("/v1/admin/notices", Some(body)));
    }
    fx.finish().await;
}

#[tokio::test]
async fn global_chat_reports_a_line() {
    let fx = Fixture::new().await;
    welcome(&fx, vec![chat_line(1, BOB, "bob", "first")], None).await;
    assert_eq!(fx.client.report_global(Some(1)).await, SendResult::Ok);
    let last = fx.server.posts().pop().unwrap();
    ppo_common::assert_json_eq!((last.path.as_str(), last.body), ("/v1/social/chat/1/report", Some(json!({}))));
    assert_eq!(fx.client.report_global(Some(0)).await, refused("Invalid message."));
    fx.finish().await;
}

// -------------------------------------------------------------------- social client: feeds

fn feed_posts(fx: &Fixture) -> Vec<Value> {
    fx.server.posts().into_iter().filter(|p| p.path == "/v1/social/feeds").map(|p| p.body.unwrap()).collect()
}

fn room(code: &str) -> Value {
    json!({ "code": code, "players": 1 })
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn feeds_asks_for_the_room_list_after_the_welcome_and_follows_its_changes() {
    let fx = Fixture::new().await;
    until(|| feed_posts(&fx).len() == 1).await;
    ppo_common::assert_json_eq!(feed_posts(&fx)[0], json!({ "rooms": true, "live": false }));
    ppo_common::assert_json_eq!(fx.json()["feeds"], json!({ "rooms": false, "live": false }));
    fx.server
        .send(json!({
            "type": "rooms",
            "full": { "online": 2, "rooms": [room("BBBB")], "friendRooms": [room("FFFF")], "updatedAt": "x" },
        }))
        .await;
    until(|| fx.events_of("feed").len() == 1).await;
    ppo_common::assert_json_eq!(fx.json()["feeds"], json!({ "rooms": true, "live": false }));
    ppo_common::assert_json_eq!(
        fx.events_of("feed")[0],
        json!({
            "type": "feed",
            "feed": "rooms",
            "full": { "online": 2, "rooms": [room("BBBB")], "friendRooms": [room("FFFF")], "updatedAt": "x" },
        })
    );
    // Changes reach the renderer FEED_EMIT_MS after the last send, as one patch from the list it has.
    fx.server
        .send(json!({ "type": "rooms", "patch": { "online": 3, "rooms": { "insert": [{ "at": 1, "item": room("CCCC") }] } } }))
        .await;
    fx.server.send(json!({ "type": "rooms", "patch": { "online": 4 } })).await;
    until(|| fx.events_of("feed").len() == 2).await;
    ppo_common::assert_json_eq!(
        fx.events_of("feed")[1],
        json!({
            "type": "feed",
            "feed": "rooms",
            "patch": { "online": 4, "rooms": { "insert": [{ "at": 1, "item": room("CCCC") }] } },
        })
    );
    // The server's whole list every minute, unchanged but for its time: nothing goes to the renderer.
    let again = json!({ "online": 4, "rooms": [room("BBBB"), room("CCCC")], "friendRooms": [room("FFFF")], "updatedAt": "y" });
    fx.server.send(json!({ "type": "rooms", "full": again })).await;
    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
    assert_eq!(fx.events_of("feed").len(), 2);
    // A renderer that asks for a feed that is on gets its whole list again.
    fx.client.set_feeds([Some(json!(true)), None]);
    until(|| fx.events_of("feed").len() == 3).await;
    ppo_common::assert_json_eq!(fx.events_of("feed")[2], json!({ "type": "feed", "feed": "rooms", "full": again }));
    fx.finish().await;
}

#[tokio::test]
async fn feeds_asks_for_the_live_games_while_wanted_and_drops_them_when_not() {
    let fx = Fixture::new().await;
    until(|| feed_posts(&fx).len() == 1).await;
    fx.client.set_feeds([None, Some(json!(true))]);
    until(|| feed_posts(&fx).len() == 2).await;
    ppo_common::assert_json_eq!(feed_posts(&fx)[1], json!({ "rooms": true, "live": true }));
    fx.server.send(json!({ "type": "live", "full": { "games": [{ "id": "a" }] } })).await;
    fx.until(|s| s.feeds.is_some_and(|f| f.live)).await;
    ppo_common::assert_json_eq!(
        fx.events_of("feed").pop().unwrap(),
        json!({ "type": "feed", "feed": "live", "full": { "games": [{ "id": "a" }] } })
    );
    fx.client.set_feeds([None, Some(json!(false))]);
    assert_eq!(fx.state().feeds.map(|f| f.live), Some(false));
    until(|| feed_posts(&fx).len() == 3).await;
    ppo_common::assert_json_eq!(feed_posts(&fx)[2], json!({ "rooms": true, "live": false }));
    // A patch still on its way when it was turned off is dropped.
    let before = fx.events_of("feed").len();
    fx.server.send(json!({ "type": "live", "patch": { "games": { "remove": ["a"] } } })).await;
    tick().await;
    assert_eq!(fx.events_of("feed").len(), before);
    fx.finish().await;
}

#[tokio::test]
async fn feeds_forgets_the_feeds_when_the_stream_ends_and_asks_again_after_the_next_welcome() {
    let fx = Fixture::new().await;
    until(|| feed_posts(&fx).len() == 1).await;
    fx.server.send(json!({ "type": "rooms", "full": { "online": 1, "rooms": [] } })).await;
    fx.until(|s| s.feeds.is_some_and(|f| f.rooms)).await;
    fx.server.close();
    fx.until(|s| matches!(s.status, SocialStatus::Reconnecting | SocialStatus::Connecting)).await;
    assert_eq!(fx.state().feeds, None);
    // A patch with no list to apply to does nothing.
    assert_eq!(fx.client.handle(&json!({ "type": "rooms", "patch": { "online": 2 } })), Ok(()));
    tick().await;
    fx.server.send(json!({ "type": "welcome", "you": ME, "online": [], "room": null })).await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    until(|| feed_posts(&fx).len() == 2).await;
    fx.finish().await;
}

// -------------------------------------------------------------------- social client

#[tokio::test]
async fn lists_players_and_signs_its_session_key_with_the_identity_key_it_stored() {
    let fx = Fixture::new().await;
    ppo_common::assert_json_eq!(fx.json()["online"], json!([{ "uid": BOB, "displayName": "bob", "connectCode": "BO#7" }]));
    let stored = std::fs::read_to_string(fx.dir.join(IDENTITY_FILE)).unwrap();
    let seed: [u8; 32] = from_hex(stored.trim(), Some(32)).unwrap().try_into().unwrap();
    assert_eq!(to_hex(&identity_public(&seed)), to_hex(&fx.server.my_id_key()));
    let carol = fake_peer(CAROL, "carol", "CA#1");
    fx.server.send(json!({ "type": "online", "member": carol.member })).await;
    fx.until(|s| s.online.len() == 2).await;
    let mut names: Vec<String> = fx.state().online.iter().map(|p| p.display_name.clone()).collect();
    names.sort();
    assert_eq!(names, ["bob", "carol"]);
    fx.server.send(json!({ "type": "offline", "uid": BOB })).await;
    fx.until(|s| s.online.len() == 1).await;
    // Garbage is skipped.
    fx.server.send(json!({ "type": "online", "member": with(&carol.member, json!({ "uid": "nope" })) })).await;
    fx.server
        .send(json!({ "type": "online", "member": with(&carol.member, json!({ "uid": BOB, "displayName": "\u{200b}" })) }))
        .await;
    fx.server.raw("data: {not json\n\n").await;
    fx.server.send(json!({ "type": "room", "room": { "code": "KAQB" } })).await;
    tick().await;
    assert_eq!(fx.state().online.iter().map(|p| p.uid.as_str()).collect::<Vec<_>>(), [CAROL]);
    ppo_common::assert_json_eq!(fx.json()["room"], Value::Null);
    fx.server
        .send(json!({
            "type": "room",
            "room": { "code": "KFQB", "players": 1, "openSlots": 2, "mode": "1v1", "status": "waiting", "joinable": true },
        }))
        .await;
    fx.until(|s| s.room.as_ref().is_some_and(|r| r.code == "KFQB")).await;
    fx.finish().await;
}

#[tokio::test]
async fn keeps_a_players_flag_and_main_when_they_are_known_ones_and_drops_anything_else() {
    let fx = Fixture::new().await;
    let carol = fake_peer(CAROL, "carol", "CA#1");
    let listed = |fx: &Fixture| fx.state().online.into_iter().find(|p| p.uid == CAROL);
    fx.server
        .send(json!({ "type": "online", "member": with(&carol.member, json!({ "country": "gb-eng", "main": "random" })) }))
        .await;
    fx.until(|s| s.online.iter().any(|p| p.uid == CAROL)).await;
    ppo_common::assert_json_eq!(
        to_json(&listed(&fx)),
        json!({ "uid": CAROL, "displayName": "carol", "connectCode": "CA#1", "country": "gb-eng", "main": "random" })
    );
    // Listed again (a profile change): an unknown flag and character are left out.
    fx.server
        .send(json!({ "type": "online", "member": with(&carol.member, json!({ "country": "zz", "main": "<img>" })) }))
        .await;
    fx.until(|s| s.online.iter().find(|p| p.uid == CAROL).is_some_and(|p| p.country.is_none())).await;
    assert_eq!(listed(&fx).unwrap().main, None);
    fx.finish().await;
}

#[tokio::test]
async fn lists_players_in_a_random_order_that_holds_until_they_leave() {
    let fx = Fixture::new().await;
    let carol = fake_peer(CAROL, "carol", "CA#1");
    let dave = fake_peer(DAVE, "_dave", "DA#2");
    *fx.draws.lock().unwrap() = Some(VecDeque::from([0.9, 0.5, 0.2]));
    fx.server.send(json!({ "type": "online", "member": carol.member })).await;
    fx.until(|s| s.online.len() == 2).await;
    fx.server.send(json!({ "type": "online", "member": dave.member })).await;
    fx.until(|s| s.online.len() == 3).await;
    // Bob's place was drawn at the welcome; carol 0.9, dave 0.5.
    let names = |s: &SocialState| -> Vec<String> {
        s.online.iter().map(|p| p.display_name.clone()).filter(|n| n != "bob").collect()
    };
    assert_eq!(names(&fx.state()), ["_dave", "carol"]);
    // A renamed player keeps their place.
    fx.server.send(json!({ "type": "online", "member": with(&carol.member, json!({ "displayName": "_carol" })) })).await;
    fx.until(|s| names(s).contains(&"_carol".to_owned())).await;
    assert_eq!(names(&fx.state()), ["_dave", "_carol"]);
    // One who leaves and comes back draws a new one (0.2).
    fx.server.send(json!({ "type": "offline", "uid": CAROL })).await;
    fx.until(|s| s.online.len() == 2).await;
    fx.server.send(json!({ "type": "online", "member": carol.member })).await;
    fx.until(|s| s.online.len() == 3).await;
    assert_eq!(names(&fx.state()), ["carol", "_dave"]);
    *fx.draws.lock().unwrap() = None;
    fx.finish().await;
}

#[tokio::test]
async fn opens_dms_and_refuses_replays_tampering_and_other_keys() {
    let mut fx = Fixture::new().await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "hi \u{202e}there", None, false)).await;
    until(|| fx.lines(BOB).len() == 1).await;
    let conv = fx.state().conversations[BOB].clone();
    assert_eq!((conv.lines[0].own, conv.lines[0].text.as_str()), (false, "hi there"));
    assert_eq!(conv.unread, 1);
    ppo_common::assert_json_eq!(fx.events(), [json!({ "type": "message", "uid": BOB })]);

    fx.server.send(dm_from(&fx.server, &mut fx.bob, "again", Some(1), false)).await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "bad", None, true)).await;
    fx.server.send(with(&dm_from(&fx.server, &mut fx.bob, "wrong key", None, false), json!({ "kx": "11".repeat(32) }))).await;
    let mut carol = fake_peer(CAROL, "carol", "CA#1");
    fx.server.send(dm_from(&fx.server, &mut carol, "not listed", None, false)).await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "ok", None, false)).await;
    until(|| fx.lines(BOB).len() == 2).await;
    assert_eq!(fx.lines(BOB).iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["hi there", "ok"]);
    fx.client.mark_read(BOB);
    tick().await;
    assert_eq!(fx.state().conversations[BOB].unread, 0);
    fx.finish().await;
}

#[tokio::test]
async fn reports_a_players_dms_with_their_signatures_also_from_the_history_of_an_earlier_launch() {
    let mut fx = Fixture::new().await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "hi \u{202e}there", None, false)).await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "ok", None, false)).await;
    until(|| fx.lines(BOB).len() == 2).await;
    assert_eq!(fx.client.send_message(BOB, "mine").await, SendResult::Ok);
    let bob_seed = fx.bob.seed;
    let check = |body: &Value| {
        assert_eq!(body["from"], BOB);
        let messages = body["messages"].as_array().unwrap();
        assert_eq!(messages.iter().map(|m| m["text"].as_str().unwrap()).collect::<Vec<_>>(), ["hi \u{202e}there", "ok"]);
        for m in messages {
            let signed = m["text"].as_str().unwrap().as_bytes();
            let sig = from_hex(m["sig"].as_str().unwrap(), None).unwrap();
            let seq = m["seq"].as_u64().unwrap();
            assert!(verify_message(&identity_public(&bob_seed), &dm_group(ME, BOB), BOB, seq, signed, &sig));
        }
    };
    let lines = to_json(&fx.lines(BOB));
    assert_eq!(fx.client.report_dm(BOB, lines.as_array().map(Vec::as_slice)).await, SendResult::Ok);
    check(fx.server.posts().last().unwrap().body.as_ref().unwrap());

    // The next launch reads them back from disk with their signatures.
    fx.client.disconnect();
    fx.connect(json!({ "type": "welcome", "you": ME, "online": [fx.bob.member], "room": null })).await;
    let page = fx.client.history(BOB, Ok(None)).await;
    assert_eq!(page.lines.len(), 3);
    let lines = to_json(&page.lines);
    assert_eq!(fx.client.report_dm(BOB, lines.as_array().map(Vec::as_slice)).await, SendResult::Ok);
    let last = fx.server.posts().pop().unwrap();
    assert_eq!(last.path, "/v1/social/dm/report");
    check(last.body.as_ref().unwrap());

    // A line without a signature (saved before they were kept) is left out; the report still goes.
    let old = [json!({ "id": "x", "own": false, "text": "old", "at": 1 })];
    assert_eq!(fx.client.report_dm(BOB, Some(&old)).await, SendResult::Ok);
    ppo_common::assert_json_eq!(fx.server.posts().pop().unwrap().body, Some(json!({ "from": BOB, "messages": [] })));
    assert_eq!(fx.client.report_dm(ME, Some(&old)).await, refused("Invalid message."));
    fx.finish().await;
}

#[tokio::test]
async fn sends_dms_the_other_player_can_open_and_verify() {
    let fx = Fixture::new().await;
    assert_eq!(fx.client.send_message(BOB, "  hello  bob ").await, SendResult::Ok);
    let post = fx.server.posts().into_iter().find(|p| p.path == "/v1/social/dm").unwrap().body.unwrap();
    assert_eq!(post["to"], BOB);
    let group = dm_group(ME, BOB);
    let key = pair_key(&group, &fx.bob.kx_secret, &fx.server.my_kx()).unwrap();
    let sealed = from_hex(post["box"].as_str().unwrap(), None).unwrap();
    let plain = parse_plaintext(&open(&key, &box_ad(&group, ME, BOB), &sealed).unwrap()).unwrap();
    assert_eq!(String::from_utf8(plain.text.clone()).unwrap(), "hello bob");
    assert_eq!(plain.seq, 1);
    assert!(verify_message(&fx.server.my_id_key(), &group, ME, 1, &plain.text, &plain.sig));
    until(|| fx.lines(BOB).len() == 1).await;
    let line = fx.lines(BOB)[0].clone();
    assert_eq!((line.own, line.text.as_str()), (true, "hello bob"));

    assert_eq!(fx.client.send_message(CAROL, "hi").await, refused("That player is offline."));
    assert_eq!(fx.client.send_message(BOB, "\u{200b} ").await, refused("Nothing to send."));
    fx.server.set_post_status(404);
    assert_eq!(fx.client.send_message(BOB, "gone").await, refused("That player is offline."));
    assert_eq!(fx.lines(BOB).len(), 1);
    fx.finish().await;
}

#[tokio::test]
async fn keeps_the_conversations_on_disk_and_pages_back_the_lines_this_session_doesnt_have() {
    let mut fx = Fixture::new().await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "first", None, false)).await;
    until(|| fx.lines(BOB).len() == 1).await;
    assert_eq!(fx.client.send_message(BOB, "second").await, SendResult::Ok);
    // Both are in the conversation, so the history has nothing more for the window.
    assert_eq!(fx.client.history(BOB, Ok(None)).await, HistoryPage::empty());

    // The next launch: the conversation starts empty and the history has it.
    fx.client.disconnect();
    fx.connect(json!({ "type": "welcome", "you": ME, "online": [fx.bob.member], "room": null })).await;
    assert!(!fx.state().conversations.contains_key(BOB));
    let page = fx.client.history(BOB, Ok(None)).await;
    assert_eq!(
        page.lines.iter().map(|l| (l.own, l.text.as_str())).collect::<Vec<_>>(),
        [(false, "first"), (true, "second")]
    );
    assert_eq!(page.before, None);
    // A new line this session is the window's already.
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "third", None, false)).await;
    until(|| fx.lines(BOB).len() == 1).await;
    let again = fx.client.history(BOB, Ok(None)).await;
    assert_eq!(again.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    // Nobody else's, and not without an account.
    assert_eq!(fx.client.history("nope", Ok(None)).await, HistoryPage::empty());
    fx.client.disconnect();
    assert_eq!(fx.client.history(BOB, Ok(None)).await, HistoryPage::empty());
    fx.finish().await;
}

#[tokio::test]
async fn lists_the_conversations_for_the_messages_list_naming_players_who_are_offline() {
    let mut fx = Fixture::new().await;
    let history = fx.history.clone().unwrap();
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "hi", None, false)).await;
    until(|| fx.lines(BOB).len() == 1).await;
    assert_eq!(fx.client.send_message(BOB, "hey").await, SendResult::Ok);
    // An older conversation on disk with nobody's name (from before player.json): its profile names it.
    history.append(ME, CAROL, &ChatLine { id: "c1".into(), own: false, text: "old one".into(), at: 5.0, proof: None });
    history.flush().await;
    fx.server.route(&format!("GET /v1/profiles/{CAROL}"), |_| {
        json!({
            "uid": CAROL,
            "displayName": "carol",
            "connectCode": "CA#1",
            "mains": ["fox"],
            "showMain": true,
            "country": "se",
            "showCountry": false,
        })
    });
    let list = fx.client.conversations().await;
    assert_eq!(
        list.iter().map(|c| (c.player.uid.as_str(), c.player.display_name.as_str(), c.last.text.as_str())).collect::<Vec<_>>(),
        [(BOB, "bob", "hey"), (CAROL, "carol", "old one")]
    );
    ppo_common::assert_json_eq!(
        to_json(&list[1].player),
        json!({ "uid": CAROL, "displayName": "carol", "connectCode": "CA#1", "main": "fox" })
    );
    // Saved, so the next launch doesn't ask again; bob offline is named from his conversation.
    history.flush().await;
    fx.client.disconnect();
    fx.connect(json!({ "type": "welcome", "you": ME, "online": [], "room": null })).await;
    let profile_calls = || fx.server.calls().iter().filter(|c| c.path.starts_with("/v1/profiles/")).count();
    let before = profile_calls();
    let again = fx.client.conversations().await;
    assert_eq!(
        again.iter().map(|c| (c.player.display_name.as_str(), c.player.connect_code.as_str())).collect::<Vec<_>>(),
        [("bob", "BO#7"), ("carol", "CA#1")]
    );
    assert_eq!(profile_calls(), before);
    fx.client.disconnect();
    assert!(fx.client.conversations().await.is_empty());
    fx.finish().await;
}

#[tokio::test]
async fn ignores_lines_stay_no_unread_no_sound_no_invites_shared_with_the_games_file() {
    let mut fx = Fixture::new().await;
    fx.client.set_ignored(BOB, true).await.unwrap();
    let file: Value = serde_json::from_str(&std::fs::read_to_string(fx.dir.join(HIDDEN_FILE)).unwrap()).unwrap();
    ppo_common::assert_json_eq!(file, json!({ "hidden": [BOB] }));
    fx.until(|s| s.ignored.iter().any(|u| u == BOB)).await;
    fx.server.send(dm_from(&fx.server, &mut fx.bob, "psst", None, false)).await;
    fx.server.send(json!({ "type": "invite", "from": BOB, "kind": "direct", "connectCode": "BO#7" })).await;
    until(|| fx.lines(BOB).len() == 1).await;
    assert_eq!(fx.state().conversations[BOB].unread, 0);
    assert!(fx.state().invites.is_empty());
    ppo_common::assert_json_eq!(fx.events(), [] as [Value; 0]);

    // The game unignores bob in its own file; the launcher picks it up.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    std::fs::write(fx.dir.join(HIDDEN_FILE), json!({ "hidden": [] }).to_string()).unwrap();
    fx.until(|s| s.ignored.is_empty()).await;
    fx.finish().await;
}

#[tokio::test]
async fn takes_valid_invites_and_answers_them() {
    let fx = Fixture::new().await;
    fx.server.send(json!({ "type": "invite", "from": BOB, "kind": "direct", "connectCode": "XX#1" })).await;
    fx.server.send(json!({ "type": "invite", "from": CAROL, "kind": "direct", "connectCode": "CA#1" })).await;
    fx.server.send(json!({ "type": "invite", "from": BOB, "kind": "room", "room": { "code": "KFQB" } })).await;
    fx.server
        .send(json!({
            "type": "invite",
            "from": BOB,
            "kind": "room",
            "room": { "code": "KFQB", "players": 1, "openSlots": 4, "mode": "ffa", "status": "waiting", "joinable": true },
        }))
        .await;
    fx.until(|s| s.invites.len() == 1).await;
    let inv = to_json(&fx.state().invites[0]);
    assert_eq!(inv["kind"], "room");
    assert_eq!(inv["from"]["uid"], BOB);
    ppo_common::assert_json_eq!((&inv["room"]["code"], &inv["room"]["mode"]), (&json!("KFQB"), &json!("ffa")));
    assert_eq!(fx.events().iter().map(|e| e["type"].clone()).collect::<Vec<_>>(), ["invite"]);
    fx.server.send(json!({ "type": "invite", "from": BOB, "kind": "direct", "connectCode": "BO#7" })).await;
    fx.until(|s| s.invites.first().is_some_and(|i| i.kind == InviteKind::Direct)).await;
    assert_eq!(fx.state().invites.len(), 1);
    let id = fx.state().invites[0].id.clone();
    assert_eq!(fx.client.answer_invite(&id, Some(json!(true))).await, SendResult::Ok);
    let last = fx.server.posts().pop().unwrap();
    ppo_common::assert_json_eq!((last.path.as_str(), last.body), ("/v1/social/invite/answer", Some(json!({ "from": BOB, "accept": true }))));
    fx.until(|s| s.invites.is_empty()).await;

    fx.server
        .send(json!({ "type": "invite-answer", "by": BOB, "kind": "direct", "accept": true, "connectCode": "BO#7" }))
        .await;
    until(|| fx.events().len() == 3).await;
    ppo_common::assert_json_eq!(
        fx.events()[2],
        json!({
            "type": "invite-answer",
            "player": { "uid": BOB, "displayName": "bob", "connectCode": "BO#7" },
            "kind": "direct",
            "accept": true,
        })
    );
    ppo_common::assert_json_eq!(to_json(&fx.client.invite(BOB).await), json!({ "ok": true, "kind": "direct" }));
    fx.finish().await;
}

#[tokio::test]
async fn keeps_the_players_other_games_room_and_takes_invites_to_one_bug_report_470() {
    let fx = Fixture::new().await;
    let pxph = json!({ "code": "PXPH", "game": "REX Raturdays TE", "players": 1, "open": 2, "joinable": true });
    ppo_common::assert_json_eq!(fx.json()["modsRoom"], Value::Null);
    fx.server.send(json!({ "type": "mods-room", "room": pxph })).await;
    fx.until(|s| s.mods_room.is_some()).await;
    ppo_common::assert_json_eq!(fx.json()["modsRoom"], pxph);
    // One that isn't a room changes nothing; null is none.
    fx.server.send(json!({ "type": "mods-room", "room": with(&pxph, json!({ "code": "AAAA" })) })).await;
    fx.server.send(json!({ "type": "mods-room", "room": with(&pxph, json!({ "players": 2, "joinable": false })) })).await;
    fx.until(|s| s.mods_room.as_ref().is_some_and(|r| !r.joinable)).await;
    assert_eq!(fx.state().mods_room.unwrap().code, "PXPH");
    fx.server.send(json!({ "type": "mods-room", "room": null })).await;
    fx.until(|s| s.mods_room.is_none()).await;

    fx.server.send(json!({ "type": "invite", "from": BOB, "kind": "mods", "room": with(&pxph, json!({ "game": "" })) })).await;
    fx.server
        .send(json!({ "type": "invite", "from": BOB, "kind": "mods", "room": with(&pxph, json!({ "game": "REX\u{7} Raturdays TE" })) }))
        .await;
    fx.until(|s| s.invites.len() == 1).await;
    let inv = to_json(&fx.state().invites[0]);
    // (modsRoom is an object the page reads: its key order counts.)
    ppo_common::assert_json_eq!(json!([inv["kind"], inv["from"]["uid"], inv["modsRoom"]]), json!(["mods", BOB, pxph]));
    assert!(inv.get("room").is_none());

    fx.server
        .send(json!({ "type": "invite-answer", "by": BOB, "kind": "mods", "accept": true, "connectCode": "BO#7" }))
        .await;
    until(|| !fx.events_of("invite-answer").is_empty()).await;
    let answer = &fx.events_of("invite-answer")[0];
    ppo_common::assert_json_eq!((&answer["kind"], &answer["accept"]), (&json!("mods"), &json!(true)));
    fx.server.route("POST /v1/social/invite", |_| json!({ "kind": "mods" }));
    ppo_common::assert_json_eq!(to_json(&fx.client.invite(BOB).await), json!({ "ok": true, "kind": "mods" }));
    fx.finish().await;
}

#[tokio::test]
async fn stops_when_another_launcher_takes_over_reconnects_after_a_drop() {
    let fx = Fixture::new().await;
    fx.server.close();
    fx.until(|s| matches!(s.status, SocialStatus::Connecting | SocialStatus::Reconnecting)).await;
    tick().await;
    fx.server.send(json!({ "type": "welcome", "you": ME, "online": [], "room": null })).await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    fx.server.send(json!({ "type": "replaced" })).await;
    fx.until(|s| s.status == SocialStatus::Off).await;
    assert!(fx.json()["message"].as_str().unwrap().contains("another launcher"));
    ppo_common::assert_json_eq!(fx.events().pop().unwrap(), json!({ "type": "replaced" }));
    fx.finish().await;
}

/// Bug report #835: with a server that holds resumes, a launcher another one took the stream from waits and asks
/// again as a resume (a launcher's first ask is not one), and a refusal keeps it waiting. A `check` is answered.
#[tokio::test]
async fn asks_again_as_a_resume_after_another_launcher_took_over_and_answers_checks() {
    let fx = Fixture::new().await;
    let asks = || {
        let asks = fx.server.requests().into_iter().filter(|r| r.line.starts_with("GET /v1/social/stream "));
        asks.map(|r| r.headers.iter().any(|h| h.to_ascii_lowercase() == "x-social-resume: 1")).collect::<Vec<_>>()
    };
    assert_eq!(asks(), [false]);

    fx.server.send(json!({ "type": "check", "id": 42 })).await;
    until(|| fx.server.posts().iter().any(|c| c.path == "/v1/social/alive")).await;
    let alive = fx.server.posts().into_iter().find(|c| c.path == "/v1/social/alive").unwrap();
    ppo_common::assert_json_eq!(alive.body.unwrap(), json!({ "id": 42 }));

    // The stream drops: the launcher's own reconnect is a resume.
    fx.server.close();
    fx.until(|s| s.status == SocialStatus::Reconnecting).await;
    fx.server.welcome(json!({ "type": "welcome", "you": ME, "online": [], "room": null, "resume": true })).await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    assert_eq!(asks(), [false, true]);

    // Another launcher takes over: refused once, then the stream is this launcher's again.
    let streams = fx.server.streams();
    let elsewhere = json!({ "error": { "code": "elsewhere", "message": "You're signed in on another launcher." } });
    fx.server.refuse_stream(409, vec![("Retry-After".into(), "60".into())], &elsewhere.to_string());
    fx.server.send(json!({ "type": "replaced" })).await;
    fx.until(|s| s.status == SocialStatus::Off).await;
    assert_eq!(fx.json()["message"], "You're signed in on another launcher.");
    ppo_common::assert_json_eq!(fx.events().pop().unwrap(), json!({ "type": "replaced" }));
    until(|| fx.server.streams() > streams).await;
    assert_eq!(fx.state().status, SocialStatus::Off, "waiting is not reconnecting");
    fx.server.welcome(json!({ "type": "welcome", "you": ME, "online": [], "room": null, "resume": true })).await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    assert_eq!(asks(), [false, true, true, true]);
    fx.finish().await;
}

#[tokio::test]
async fn knows_the_player_is_on_a_real_wii_while_they_are() {
    let fx = Fixture::new().await;
    assert!(fx.json().get("wii").is_none());
    fx.server.send(json!({ "type": "wii", "on": true })).await;
    fx.until(|s| s.wii).await;
    ppo_common::assert_json_eq!(fx.json()["wii"], json!(true));
    fx.server.send(json!({ "type": "wii", "on": false })).await;
    fx.until(|s| !s.wii).await;
    assert!(fx.json().get("wii").is_none());
    fx.finish().await;
}

#[tokio::test]
async fn keeps_the_players_own_search_and_match_for_the_queue_box_null_once_disconnected() {
    let fx = Fixture::new().await;
    ppo_common::assert_json_eq!(fx.json()["queue"], Value::Null);
    let since = "2026-11-14T21:00:00.000Z";
    let searching = |s: &SocialState| matches!(s.queue, Some(QueueState::Searching { .. }));
    let playing = |s: &SocialState| matches!(s.queue, Some(QueueState::Playing { .. }));
    fx.server
        .send(json!({ "type": "queue", "queue": { "state": "searching", "mode": "twos", "since": since, "partner": fx.bob.member } }))
        .await;
    fx.until(searching).await;
    ppo_common::assert_json_eq!(
        fx.json()["queue"],
        json!({
            "state": "searching",
            "mode": "twos",
            "since": since,
            "partner": { "uid": BOB, "displayName": "bob", "connectCode": "BO#7" },
        })
    );
    fx.server
        .send(json!({
            "type": "queue",
            "queue": {
                "state": "playing",
                "mode": "ranked",
                "opponents": [{ "uid": CAROL, "displayName": "carol", "connectCode": "CA#1", "main": "fox" }, { "uid": "nope" }],
                "game": 2,
                "wins": [1, 0],
                "liveId": "0123456789ab",
            },
        }))
        .await;
    fx.until(playing).await;
    ppo_common::assert_json_eq!(
        fx.json()["queue"],
        json!({
            "state": "playing",
            "mode": "ranked",
            "opponents": [{ "uid": CAROL, "displayName": "carol", "connectCode": "CA#1", "main": "fox" }],
            "game": 2,
            "wins": [1, 0],
            "liveId": "0123456789ab",
        })
    );
    // Nonsense changes nothing: an unknown mode, a bad score, a bad time.
    fx.server.send(json!({ "type": "queue", "queue": { "state": "searching", "mode": "rooms", "since": since } })).await;
    fx.server
        .send(json!({ "type": "queue", "queue": { "state": "playing", "mode": "ranked", "opponents": [], "game": 1, "wins": [1] } }))
        .await;
    fx.server.send(json!({ "type": "queue", "queue": { "state": "searching", "mode": "ranked", "since": "soon" } })).await;
    tick().await;
    assert!(playing(&fx.state()));
    fx.server.send(json!({ "type": "queue", "queue": null })).await;
    fx.until(|s| s.queue.is_none()).await;

    // A welcome brings the search back; a dropped stream forgets it until the next welcome.
    fx.server.send(json!({ "type": "queue", "queue": { "state": "searching", "mode": "unranked", "since": since } })).await;
    fx.until(searching).await;
    fx.server.close();
    fx.until(|s| s.status != SocialStatus::Online).await;
    ppo_common::assert_json_eq!(fx.json()["queue"], Value::Null);
    tick().await;
    fx.server
        .send(json!({
            "type": "welcome",
            "you": ME,
            "online": [],
            "room": null,
            "queue": { "state": "searching", "mode": "unranked", "since": since },
        }))
        .await;
    fx.until(|s| s.status == SocialStatus::Online).await;
    ppo_common::assert_json_eq!(fx.json()["queue"], json!({ "state": "searching", "mode": "unranked", "since": since }));
    fx.client.disconnect();
    ppo_common::assert_json_eq!(fx.json()["queue"], Value::Null);
    fx.finish().await;
}

#[tokio::test]
async fn passes_a_launcher_searchs_match_and_its_end_on_every_game_md_6() {
    let fx = Fixture::new().await;
    let opponent = json!({ "uid": BOB, "displayName": "bob", "connectCode": "BO#7" });
    // Nonsense first: no game, an unknown mode, no opponent.
    fx.server.send(json!({ "type": "search-found", "mode": "unranked", "game": "", "opponent": opponent })).await;
    fx.server.send(json!({ "type": "search-found", "mode": "twos", "game": "rex-0.5", "opponent": opponent })).await;
    fx.server.send(json!({ "type": "search-found", "mode": "ranked", "game": "rex-0.5" })).await;
    fx.server
        .send(json!({
            "type": "search-found",
            "pair": 3,
            "mode": "ranked",
            "game": "rex-0.5",
            "opponent": with(&opponent, json!({ "extra": 1 })),
        }))
        .await;
    until(|| !fx.events_of("search-found").is_empty()).await;
    ppo_common::assert_json_eq!(
        fx.events_of("search-found"),
        [json!({ "type": "search-found", "pair": 3, "mode": "ranked", "game": "rex-0.5", "opponent": opponent })]
    );
    fx.server.send(json!({ "type": "search-ended" })).await;
    until(|| !fx.events_of("search-ended").is_empty()).await;
    fx.finish().await;
}

#[tokio::test]
async fn passes_an_account_change_on_and_stops_for_good_on_a_ban() {
    let fx = Fixture::new().await;
    fx.server.send(json!({ "type": "account" })).await;
    until(|| !fx.events_of("account").is_empty()).await;
    assert_eq!(fx.state().status, SocialStatus::Online);
    fx.server.send(json!({ "type": "banned" })).await;
    fx.until(|s| s.status == SocialStatus::Off).await;
    assert_eq!(fx.json()["message"], "This account is banned.");
    ppo_common::assert_json_eq!(fx.events().pop().unwrap(), json!({ "type": "banned" }));
    fx.finish().await;
}

#[tokio::test]
async fn passes_the_servers_words_for_a_ban_on() {
    let fx = Fixture::new().await;
    let event = json!({ "type": "banned", "message": "This account is banned.\nTime: 24h\nReason: Quitting" });
    fx.server.send(event.clone()).await;
    fx.until(|s| s.status == SocialStatus::Off).await;
    ppo_common::assert_json_eq!(fx.events().pop().unwrap(), event);
    fx.finish().await;
}

// ------------------------------------------- social client: friends and the account's ignore list

fn carol() -> Value {
    json!({ "uid": CAROL, "displayName": "carol", "connectCode": "CA#1", "since": "2026-11-14T00:00:00Z" })
}

fn dave() -> Value {
    json!({ "uid": DAVE, "displayName": "dave", "connectCode": "DA#2", "main": "fox", "since": "2026-11-14T00:00:00Z" })
}

fn lists(over: Value) -> Value {
    with(&json!({ "friends": [], "incoming": [], "outgoing": [] }), over)
}

fn route(key: impl Into<String>, f: impl Fn(&Value) -> Value + Send + Sync + 'static) -> (String, Route) {
    (key.into(), Arc::new(f))
}

fn uids(friends: &[Friend]) -> Vec<&str> {
    friends.iter().map(|f| f.player.uid.as_str()).collect()
}

fn sorted(mut list: Vec<String>) -> Vec<String> {
    list.sort();
    list
}

#[tokio::test]
async fn friends_reads_the_lists_after_the_welcome_checks_them_and_pops_up_a_request_that_arrives() {
    let answer = Arc::new(Mutex::new(lists(json!({
        "friends": [carol(), with(&carol(), json!({ "uid": "nope" })), with(&dave(), json!({ "connectCode": "" }))],
        "outgoing": [dave()],
    }))));
    let answers = answer.clone();
    let fx = Fixture::start(vec![route("GET /v1/friends", move |_| answers.lock().unwrap().clone())], None, None).await;
    fx.until(|s| s.friends.loaded).await;
    assert_eq!(uids(&fx.state().friends.friends), [CAROL]);
    ppo_common::assert_json_eq!(to_json(&fx.state().friends.outgoing[0]), dave());

    *answer.lock().unwrap() = lists(json!({ "friends": [carol()], "incoming": [dave()] }));
    fx.server.send(json!({ "type": "friends", "change": "request", "player": dave() })).await;
    fx.until(|s| s.request_popups.len() == 1).await;
    assert!(fx.events().contains(&json!({ "type": "friend-request", "player": dave() })));
    fx.until(|s| s.friends.incoming.len() == 1).await;
    // Closing the pop-up keeps the request.
    fx.client.dismiss_request_popup(DAVE);
    assert!(fx.state().request_popups.is_empty());
    assert_eq!(uids(&fx.state().friends.incoming), [DAVE]);

    // Accepting answers with the new lists.
    fx.server.route(&format!("POST /v1/friends/requests/{DAVE}/accept"), |_| lists(json!({ "friends": [carol(), dave()] })));
    assert_eq!(fx.client.accept_friend(DAVE).await, SendResult::Ok);
    assert_eq!(uids(&fx.state().friends.friends), [CAROL, DAVE]);
    // The player's own request accepted is an event (a toast).
    fx.server.send(json!({ "type": "friends", "change": "accepted", "player": carol() })).await;
    until(|| !fx.events_of("friend-accepted").is_empty()).await;
    fx.finish().await;
}

#[tokio::test]
async fn friends_sends_a_request_by_code_and_says_whether_they_are_friends_now() {
    let fx = Fixture::start(
        vec![
            route("GET /v1/friends", |_| lists(json!({}))),
            route("POST /v1/friends/requests", |body| {
                let friends = body["to"] == "CA#1";
                with(
                    &json!({ "status": if friends { "friends" } else { "sent" }, "player": if friends { carol() } else { dave() } }),
                    lists(json!({ "outgoing": [dave()] })),
                )
            }),
        ],
        None,
        None,
    )
    .await;
    ppo_common::assert_json_eq!(
        to_json(&fx.client.send_friend_request(Some("  DA#2 ")).await),
        json!({ "ok": true, "status": "sent", "player": dave() })
    );
    let sent = fx.server.calls().into_iter().find(|c| c.path == "/v1/friends/requests").unwrap();
    ppo_common::assert_json_eq!(sent.body, Some(json!({ "to": "DA#2" })));
    assert_eq!(uids(&fx.state().friends.outgoing), [DAVE]);
    let friends = to_json(&fx.client.send_friend_request(Some("CA#1")).await);
    ppo_common::assert_json_eq!((&friends["ok"], &friends["status"]), (&json!(true), &json!("friends")));
    assert_eq!(to_json(&fx.client.send_friend_request(Some("  ")).await)["ok"], false);
    fx.finish().await;
}

#[tokio::test]
async fn friends_uploads_the_installs_ignore_list_once_then_keeps_the_accounts_in_the_games_file() {
    let account: Arc<Mutex<Vec<Value>>> = Arc::default();
    let (read, imported, put) = (account.clone(), account.clone(), account.clone());
    let fx = Fixture::start(
        vec![
            route("GET /v1/friends", |_| lists(json!({}))),
            route("GET /v1/me/ignores", move |_| json!({ "ignored": *read.lock().unwrap(), "imported": false })),
            route("POST /v1/me/ignores/import", move |body| {
                let mut account = imported.lock().unwrap();
                *account = body["uids"].as_array().unwrap().clone();
                json!({ "ignored": *account, "imported": true })
            }),
            route(format!("PUT /v1/me/ignores/{CAROL}"), move |_| {
                let mut account = put.lock().unwrap();
                account.push(json!(CAROL));
                json!({ "ignored": *account, "imported": true })
            }),
        ],
        Some(&[BOB]),
        None,
    )
    .await;
    let synced = || read_hidden_file(&fx.dir, &synced_hidden_file(ME));
    until(|| fx.server.calls().iter().any(|c| c.path == "/v1/me/ignores/import")).await;
    let import = fx.server.calls().into_iter().find(|c| c.path == "/v1/me/ignores/import").unwrap();
    ppo_common::assert_json_eq!(import.body, Some(json!({ "uids": [BOB] })));
    until_slow(|| synced().is_some()).await;
    assert_eq!(synced(), Some(vec![BOB.to_owned()]));

    // The game ignores carol: the account follows (the file is looked at every 2 s).
    write_hidden(&fx.dir, &[BOB.to_owned(), CAROL.to_owned()], HIDDEN_FILE).await.unwrap();
    let put_path = format!("/v1/me/ignores/{CAROL}");
    until_slow(|| fx.server.calls().iter().any(|c| c.method == "PUT" && c.path == put_path)).await;
    // The account's answer lands in the install's copy, the client's last file write (the state has
    // carol as soon as the file is seen, before the PUT: waiting for it let teardown race the write).
    until_slow(|| synced().is_some_and(|list| list.iter().any(|u| u == CAROL))).await;
    assert!(fx.state().ignored.iter().any(|u| u == CAROL));
    fx.finish().await;
}

/// Waits for a file read to hold.
async fn until_slow(pred: impl Fn() -> bool) {
    until(pred).await
}

#[tokio::test]
async fn friends_names_the_ignored_players_for_settings_the_accounts_list_first() {
    let fx = Fixture::start(
        vec![
            route("GET /v1/friends", |_| lists(json!({}))),
            route("GET /v1/me/ignores", |_| {
                json!({
                    "ignored": [CAROL, DAVE],
                    "imported": true,
                    "players": [dave(), carol(), with(&carol(), json!({ "uid": "nope" })), { "uid": BOB, "displayName": "not ignored" }],
                })
            }),
        ],
        Some(&[CAROL, DAVE]),
        Some(&[CAROL, DAVE]),
    )
    .await;
    fx.until(|s| s.ignored.len() == 2).await;
    let players = fx.client.ignored_players().await;
    assert_eq!(
        players.iter().map(|p| (p.uid.as_str(), p.display_name.as_str())).collect::<Vec<_>>(),
        [(DAVE, "dave"), (CAROL, "carol")]
    );
    assert_eq!(players[0].main.as_deref(), Some("fox"));
    fx.finish().await;
}

#[tokio::test]
async fn friends_with_the_installs_copy_sends_only_what_the_game_changed_since() {
    // The account has bob and dave; this install's game unignored bob and ignored carol while the
    // launcher was closed.
    let fx = Fixture::start(
        vec![
            route("GET /v1/friends", |_| lists(json!({}))),
            route("GET /v1/me/ignores", |_| json!({ "ignored": [BOB, DAVE], "imported": true })),
            route(format!("PUT /v1/me/ignores/{CAROL}"), |_| json!({ "ignored": [BOB, DAVE, CAROL], "imported": true })),
            route(format!("DELETE /v1/me/ignores/{BOB}"), |_| json!({ "ignored": [DAVE, CAROL], "imported": true })),
        ],
        Some(&[CAROL]),
        Some(&[BOB]),
    )
    .await;
    fx.until(|s| s.ignored.len() == 2).await;
    let changes: Vec<String> = fx
        .server
        .calls()
        .iter()
        .filter(|c| c.method == "PUT" || c.method == "DELETE")
        .map(|c| format!("{} {}", c.method, c.path))
        .collect();
    assert_eq!(changes, [format!("PUT /v1/me/ignores/{CAROL}"), format!("DELETE /v1/me/ignores/{BOB}")]);
    assert_eq!(sorted(fx.state().ignored), [CAROL, DAVE]);
    assert_eq!(sorted(read_hidden(&fx.dir)), [CAROL, DAVE]);
    fx.finish().await;
}

#[tokio::test]
async fn friends_without_a_copy_another_computer_only_adds_what_this_file_has() {
    let fx = Fixture::start(
        vec![
            route("GET /v1/friends", |_| lists(json!({}))),
            route("GET /v1/me/ignores", |_| json!({ "ignored": [DAVE], "imported": true })),
            route(format!("PUT /v1/me/ignores/{CAROL}"), |_| json!({ "ignored": [DAVE, CAROL], "imported": true })),
        ],
        Some(&[CAROL]),
        None,
    )
    .await;
    fx.until(|s| s.ignored.len() == 2).await;
    assert!(fx.server.calls().iter().all(|c| c.method != "DELETE"));
    assert_eq!(sorted(read_hidden(&fx.dir)), [CAROL, DAVE]);
    fx.finish().await;
}

// -------------------------------------------------------------------- what goes over the wire

/// A request without what differs from run to run; its header lines as they arrived (names in their case,
/// in their order).
fn marked(line: &str, headers: &[String], body: &str, port: Option<u16>) -> (String, Vec<String>, String) {
    let mark_hex = |text: &str, after: &str, end: &str| -> String {
        let Some(start) = text.find(after).map(|i| i + after.len()) else {
            return text.to_owned();
        };
        let len = text[start..].find(end).unwrap_or(text.len() - start);
        if len == 0 || !text[start..start + len].bytes().all(|c| c.is_ascii_hexdigit()) {
            return text.to_owned();
        }
        format!("{}<hex {len}>{}", &text[..start], &text[start + len..])
    };
    let headers: Vec<String> = headers
        .iter()
        .map(|h| {
            let (name, value) = h.split_once(": ").unwrap_or_else(|| panic!("a header: {h}"));
            let mut value = value.to_owned();
            if let Some(port) = port {
                value = value.replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>");
            }
            let line = format!("{name}: {value}");
            if name.eq_ignore_ascii_case("x-chat-kx") || name.eq_ignore_ascii_case("x-chat-kx-sig") {
                mark_hex(&line, ": ", "\n")
            } else {
                line
            }
        })
        .collect();
    (line.to_owned(), headers, mark_hex(body, "\"box\":\"", "\""))
}

/// The recorded run of tests/golden/wire.json (26 requests, line by line, names in their case and
/// order), against this client.
#[tokio::test]
async fn sends_the_recorded_requests() {
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/wire.json")).unwrap(),
    )
    .unwrap();
    let dir = temp_dir("golden-wire-");
    std::fs::write(dir.join(IDENTITY_FILE), format!("{}\n", "0123456789abcdef".repeat(4))).unwrap();
    let server = Server::start().await;
    let answers = [
        ("GET /v1/friends".to_owned(), json!({ "friends": [], "incoming": [], "outgoing": [] })),
        ("GET /v1/me/ignores".to_owned(), json!({ "ignored": [], "imported": false })),
        ("POST /v1/me/ignores/import".to_owned(), json!({ "ignored": [], "imported": true })),
        (format!("PUT /v1/me/ignores/{CAROL}"), json!({ "ignored": [CAROL], "imported": true })),
        (format!("DELETE /v1/me/ignores/{CAROL}"), json!({ "ignored": [], "imported": true })),
        (
            "POST /v1/friends/requests".to_owned(),
            json!({
                "status": "sent",
                "player": { "uid": DAVE, "displayName": "dave", "connectCode": "DA#2", "since": "2026-11-14T00:00:00Z" },
                "friends": [],
                "incoming": [],
                "outgoing": [],
            }),
        ),
        (
            "POST /v1/social/chat".to_owned(),
            json!({ "line": { "id": 9, "uid": ME, "displayName": "me", "connectCode": "ME#1", "text": "x", "at": "2026-12-02T20:00:00Z" } }),
        ),
        ("GET /v1/social/chat".to_owned(), json!({ "lines": [], "more": false })),
    ];
    for (key, answer) in answers {
        server.route(&key, move |_| answer.clone());
    }
    let online_dir = dir.clone();
    let client = SocialClient::new(SocialClientDeps {
        base_url: server.base_url(),
        user_agent: "brawl-online-launcher/0.2.44".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token-of-the-session".to_owned()) })),
        online_dir: Arc::new(move || Ok(online_dir.clone())),
        history: None,
        http: Some(server.http()),
        now: None,
        sleep: Some(Arc::new(|_, _| Box::pin(async {}))),
        random: None,
    });
    let seen = |start: &str| server.requests().iter().any(|r| r.line.starts_with(start));
    let count = |start: &str| server.requests().iter().filter(|r| r.line.starts_with(start)).count();
    let state = |pred: &dyn Fn(&SocialState) -> bool| client.with_state(pred);
    let pause = || tokio::time::sleep(std::time::Duration::from_millis(50));

    client.connect(ME).await.unwrap();
    until(|| server.has_stream()).await;
    let (bob_seed, bob_kx_secret) = ([0x11u8; 32], [0x22u8; 32]);
    let bob_kx = kx_public(&bob_kx_secret);
    let member = json!({
        "uid": BOB,
        "displayName": "bob",
        "connectCode": "BO#7",
        "idKey": to_hex(&identity_public(&bob_seed)),
        "kx": to_hex(&bob_kx),
        "kxSig": to_hex(&sign_kx(&bob_seed, &session_group(BOB), &bob_kx)),
    });
    let chat = json!([
        { "id": 10, "uid": BOB, "displayName": "bob", "connectCode": "BO#7", "text": "ten", "at": "2026-12-02T20:00:00Z" },
        { "id": 11, "uid": BOB, "displayName": "bob", "connectCode": "BO#7", "text": "eleven", "at": "2026-12-02T20:00:01Z" },
    ]);
    server.send(json!({ "type": "welcome", "you": ME, "online": [member], "room": null, "chat": chat })).await;
    until(|| state(&|s| s.status == SocialStatus::Online)).await;
    until(|| seen("GET /v1/friends") && seen("POST /v1/me/ignores/import") && seen("POST /v1/social/feeds")).await;
    pause().await;
    // From here on, one request at a time.
    client.send_global("héllo \u{1f600} \"q\" \\ <b>").await;
    client.load_older_global().await;
    client.delete_global(Some(12)).await;
    client.report_global(Some(12)).await;
    let lines = [
        json!({ "id": "x", "own": false, "text": "cleaned", "at": 1, "proof": { "seq": "7", "sig": "ab".repeat(64), "raw": "as\u{202e}signed" } }),
        json!({ "id": "y", "own": false, "text": "plain ねこ", "at": 2, "proof": { "seq": "9007199254740991", "sig": "cd".repeat(64) } }),
        json!({ "id": "z", "own": true, "text": "mine", "at": 3 }),
    ];
    client.report_dm(BOB, Some(&lines)).await;
    client.invite(BOB).await;
    server.send(json!({ "type": "invite", "from": BOB, "kind": "direct", "connectCode": "BO#7" })).await;
    until(|| state(&|s| s.invites.len() == 1)).await;
    let id = client.get_state().invites[0].id.clone();
    client.answer_invite(&id, Some(json!(false))).await;
    client.set_ignored(CAROL, true).await.unwrap();
    until(|| seen("PUT /v1/me/ignores/")).await;
    pause().await;
    client.set_ignored(CAROL, false).await.unwrap();
    until(|| seen("DELETE /v1/me/ignores/")).await;
    pause().await;
    until(|| count("GET /v1/friends") == 3).await;
    client.send_friend_request(Some("  DA#2 ")).await;
    client.accept_friend(DAVE).await;
    client.decline_friend(DAVE).await;
    // Refused (404): the lists are read again.
    client.cancel_friend_request(DAVE).await;
    until(|| count("GET /v1/friends") == 4).await;
    client.remove_friend(DAVE).await;
    until(|| count("GET /v1/friends") == 5).await;
    client.ignored_players().await;
    client.set_feeds([None, Some(json!(true))]);
    until(|| count("POST /v1/social/feeds") == 2).await;
    client.send_message(BOB, "  hello   bob ").await;
    client.disconnect();
    pause().await;

    let mut ours: Vec<_> =
        server.requests().iter().map(|r| marked(&r.line, &r.headers, &r.body, Some(server.port))).collect();
    let mut theirs: Vec<_> = golden["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let headers: Vec<String> = r["headers"].as_array().unwrap().iter().map(|h| h.as_str().unwrap().to_owned()).collect();
            marked(r["line"].as_str().unwrap(), &headers, r["body"].as_str().unwrap(), None)
        })
        .collect();
    assert_eq!(theirs.len(), 26);
    // The requests after the welcome go out together: the order they arrive in is chance.
    ours.sort();
    theirs.sort();
    let lines = |list: &[(String, Vec<String>, String)]| list.iter().map(|r| r.0.clone()).collect::<Vec<_>>();
    assert_eq!(lines(&ours), lines(&theirs));
    for (ours, theirs) in ours.iter().zip(&theirs) {
        assert_eq!(ours, theirs);
    }
    assert_eq!(ours.len(), theirs.len());
    let _ = std::fs::remove_dir_all(&dir);
}
