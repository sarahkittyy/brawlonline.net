//! End-to-end: a set's chat, what waits for an account over all its tournaments, and the name
//! filter on tournaments' lines (`docs/design/tournaments.md` section 17,
//! `accounts/src/tournaments/chat.rs`). The room and the threads with the staff: `tournaments.rs`.

use std::time::{Duration, Instant};

use common::chat::{identity_public, kx_public, random_secret, sign_kx};
use e2e::{Stack, StackOptions, UserJson};
use serde_json::{json, Value};

async fn call(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> (u16, Value) {
    match method {
        "GET" => s.get(path, Some(session)).await,
        "POST" => s.post(path, Some(session), body).await,
        "PUT" => s.put(path, Some(session), body).await,
        "DELETE" => s.delete(path, Some(session)).await,
        _ => panic!("{method}"),
    }
}

/// A request that must succeed.
async fn ok(s: &Stack, method: &str, path: &str, session: &str, body: Value) -> Value {
    let (status, answer) = call(s, method, path, session, body).await;
    assert!((200..300).contains(&status), "{method} {path}: {status} {answer}");
    answer
}

/// A request that must be refused with `status` and the error `code`.
async fn refused(s: &Stack, method: &str, path: &str, session: &str, body: Value, status: u16, code: &str) {
    let (got, answer) = call(s, method, path, session, body).await;
    assert_eq!((got, answer["error"]["code"].as_str()), (status, Some(code)), "{method} {path}: {answer}");
}

fn texts(view: &Value) -> Vec<&str> {
    view["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap()).collect()
}

/// A launcher's social stream.
struct Launcher {
    resp: reqwest::Response,
    buf: String,
}

impl Launcher {
    async fn connect(stack: &Stack, session: &str, user: &UserJson) -> Launcher {
        let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let id_seed = random_secret();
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

    /// The next notice of a tournament's chat within `wait`.
    async fn chat(&mut self, wait: Duration) -> Option<Value> {
        let deadline = Instant::now() + wait;
        loop {
            if let Some(end) = self.buf.find("\n\n") {
                let block: String = self.buf.drain(..end + 2).collect();
                let data: String = block.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
                match serde_json::from_str::<Value>(&data) {
                    Ok(event) if event["type"] == "tournament" && event["change"] == "chat" => return Some(event),
                    _ => continue,
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let chunk = tokio::time::timeout(left, self.resp.chunk()).await.ok()?.ok()??;
            self.buf.push_str(std::str::from_utf8(&chunk).unwrap());
        }
    }
}

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(400);

/// A tournament of one event, open, with these players entered.
async fn open_event(s: &Stack, toa: &str, name: &str, settings: Value, players: &[&(String, UserJson)]) -> String {
    let made =
        ok(s, "POST", "/v1/tournaments", toa, json!({"name": name, "events": [{"settings": settings}]})).await;
    let code = made["code"].as_str().unwrap().to_string();
    ok(s, "POST", &format!("/v1/tournaments/{code}/state"), toa, json!({"to": "open"})).await;
    for (session, who) in players {
        let path = format!("/v1/tournaments/{code}/events/1/players/{}", who.uid);
        ok(s, "POST", &path, session, json!({"do": "enter"})).await;
    }
    code
}

/// What waits for an account: each tournament's code, its chats as (chat, unread), and its sets
/// that need a TO as (set, why).
async fn waiting(s: &Stack, session: &str) -> Vec<(String, Vec<(String, i64)>, Vec<(i64, String)>)> {
    let answer = ok(s, "GET", "/v1/tournaments/chats/unread", session, json!({})).await;
    let list = |v: &Value| v.as_array().unwrap().clone();
    list(&answer["tournaments"])
        .iter()
        .map(|t| {
            let chats = list(&t["chats"])
                .iter()
                .map(|c| (c["chat"].as_str().unwrap().to_string(), c["unread"].as_i64().unwrap()))
                .collect();
            let needs = list(&t["needs"])
                .iter()
                .map(|n| (n["set"].as_i64().unwrap(), n["why"].as_str().unwrap().to_string()))
                .collect();
            (t["code"].as_str().unwrap().to_string(), chats, needs)
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sets_chat() {
    let s = Stack::start(StackOptions::default()).await.unwrap();
    let (toa, toa_json) = s.create_player("toa@x.test", "toa", "toa").await;
    let moda = s.create_player("moda@x.test", "moda", "moda").await;
    let mut players = Vec::new();
    for name in ["amy", "bo", "cy", "di"] {
        players.push(s.create_player(&format!("{name}@x.test"), name, name).await);
    }
    let sides: Vec<&(String, UserJson)> = players.iter().collect();
    let settings = json!({"format": {"type": "single-elimination", "thirdPlace": false}, "bestOf": 3, "finalsFrom": 0,
                          "objectSeconds": 600});
    let code = open_event(&s, &toa, "talk", settings, &sides).await;
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "PUT", &format!("{path}/staff/{}", moda.1.uid), &toa, json!({"role": "mod"})).await;
    let chat = |set: u32| format!("{path}/events/1/sets/{set}/chat");
    // No sets before the start.
    refused(&s, "GET", &chat(0), &toa, json!({}), 404, "no_set").await;
    let view = ok(&s, "POST", &format!("{path}/events/1/state"), &toa, json!({"to": "running"})).await;

    // Set 0's two players, and the two who are not in it.
    let event = &view["events"][0];
    let of_entry = |id: &Value| {
        let entry = event["entries"].as_array().unwrap().iter().find(|e| &e["id"] == id).unwrap();
        players.iter().find(|p| entry["members"][0]["uid"] == p.1.uid.as_str()).unwrap()
    };
    let seated = &event["bracket"]["sets"][0]["entries"];
    let (one, two) = (of_entry(&seated[0]), of_entry(&seated[1]));
    let other = players.iter().find(|p| p.1.uid != one.1.uid && p.1.uid != two.1.uid).unwrap();
    let mut ones = Launcher::connect(&s, &one.0, &one.1).await;
    let mut tos = Launcher::connect(&s, &toa, &toa_json).await;
    let mut others = Launcher::connect(&s, &other.0, &other.1).await;

    // Its players and the staff write in it and read it; nobody else does.
    refused(&s, "GET", &chat(0), &other.0, json!({}), 403, "not_yours").await;
    refused(&s, "POST", &chat(0), &other.0, json!({"text": "hi"}), 403, "not_yours").await;
    refused(&s, "GET", &chat(99), &one.0, json!({}), 404, "no_set").await;
    let line = ok(&s, "POST", &chat(0), &two.0, json!({"text": "ready when you are"})).await;
    assert_eq!((line["event"].as_i64(), line["set"].as_i64()), (Some(1), Some(0)));
    for launcher in [&mut ones, &mut tos] {
        let heard = launcher.chat(WAIT).await.expect("the line on the stream");
        assert_eq!((heard["chat"].as_str(), &heard["thread"]), (Some("1/0"), &Value::Null));
        assert_eq!(heard["message"]["id"], line["id"]);
    }
    assert_eq!(others.chat(QUIET).await, None);
    let page = ok(&s, "GET", &chat(0), &one.0, json!({})).await;
    assert_eq!((texts(&page), &page["read"]), (vec!["ready when you are"], &Value::Null));

    // It waits for the other player; not for the staff, who have written nothing in it.
    assert_eq!(waiting(&s, &one.0).await, [(code.clone(), vec![("1/0".to_string(), 1)], vec![])]);
    assert_eq!(waiting(&s, &two.0).await, []);
    assert_eq!(waiting(&s, &toa).await, []);
    ok(&s, "PUT", &format!("{path}/read"), &one.0, json!({"chat": "1/0", "last": line["id"]})).await;
    assert_eq!(waiting(&s, &one.0).await, []);
    assert_eq!(ok(&s, "GET", &chat(0), &one.0, json!({})).await["read"], line["id"]);
    refused(&s, "PUT", &format!("{path}/read"), &one.0, json!({"chat": "x", "last": 1}), 400, "invalid").await;

    // A TO asks in it: the players' answers wait for that TO, not for the other.
    let asked = ok(&s, "POST", &chat(0), &toa, json!({"text": "what happened in game 1?"})).await;
    assert_eq!(asked["from"]["role"], "owner");
    let answer = ok(&s, "POST", &chat(0), &one.0, json!({"text": "it froze"})).await;
    assert_eq!(waiting(&s, &toa).await, [(code.clone(), vec![("1/0".to_string(), 1)], vec![])]);
    assert_eq!(waiting(&s, &moda.0).await, []);
    assert_eq!(waiting(&s, &two.0).await, [(code.clone(), vec![("1/0".to_string(), 2)], vec![])]);

    // The room is another chat, and so is the thread with the staff.
    ok(&s, "POST", &format!("{path}/chat"), &one.0, json!({"text": "good luck all"})).await;
    let room = ok(&s, "GET", &format!("{path}/chat"), &two.0, json!({})).await;
    assert_eq!(texts(&room), ["good luck all"]);
    assert_eq!(texts(&ok(&s, "GET", &chat(0), &moda.0, json!({})).await).len(), 3);

    // A line taken down goes from everyone's launcher.
    while ones.chat(QUIET).await.is_some() {}
    ok(&s, "DELETE", &format!("{path}/chat/{}", answer["id"]), &moda.0, json!({})).await;
    let gone = ones.chat(WAIT).await.unwrap();
    assert_eq!((gone["chat"].as_str(), &gone["removed"]), (Some("1/0"), &answer["id"]));
    assert_eq!(waiting(&s, &toa).await, []);

    // The threads: a player's question waits for every TO until one of them answers it.
    let thread = format!("{path}/threads/{}", other.1.uid);
    ok(&s, "POST", &thread, &other.0, json!({"text": "when do i play?"})).await;
    let key = format!("@{}", other.1.uid);
    for to in [&toa, &moda.0] {
        assert_eq!(waiting(&s, to).await, [(code.clone(), vec![(key.clone(), 1)], vec![])]);
    }
    ok(&s, "POST", &thread, &moda.0, json!({"text": "after set A"})).await;
    assert_eq!(waiting(&s, &toa).await, []);
    assert_eq!(waiting(&s, &other.0).await, [(code.clone(), vec![(key.clone(), 1)], vec![])]);

    // An objection waits for the staff alone.
    let set = format!("{path}/events/1/sets/0");
    ok(&s, "POST", &set, &toa, json!({"do": "report", "winner": 0, "score": [2, 0]})).await;
    ok(&s, "POST", &set, &two.0, json!({"do": "object"})).await;
    assert_eq!(waiting(&s, &moda.0).await, [(code.clone(), vec![], vec![(0, "objected".to_string())])]);
    // The final's chat is its player's as soon as they are in it, before the other side is known.
    ok(&s, "POST", &chat(2), &one.0, json!({"text": "see you there"})).await;
    refused(&s, "GET", &chat(2), &two.0, json!({}), 403, "not_yours").await;

    // Absent players do too, where staff decide.
    sqlx::query("UPDATE tournament_events SET settings = jsonb_set(settings, '{absenceSeconds}', '0')")
        .execute(&s.pool)
        .await
        .unwrap();
    let needs = waiting(&s, &moda.0).await[0].2.clone();
    assert_eq!(needs, [(0, "objected".to_string()), (1, "absent".to_string())]);
    s.shutdown().await;
}

/// A stand-in for DeepInfra: YES for texts with "badword", after 3 s for ones with "slowbad"
/// (the line goes out unchecked and is taken down when the answer comes), NO otherwise.
async fn fake_deepinfra() -> String {
    use axum::{routing::post, Json, Router};
    async fn chat(Json(body): Json<Value>) -> Json<Value> {
        let text = body["messages"][1]["content"].as_str().unwrap_or_default().to_string();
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

/// Every tournament chat goes through the name filter, as the global chat does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tournament_lines_are_filtered() {
    let url = fake_deepinfra().await;
    let s = Stack::start(StackOptions { slur_filter_url: Some(url), ..Default::default() }).await.unwrap();
    let (toa, _) = s.create_player("toa@x.test", "toa", "toa").await;
    let amy = s.create_player("amy@x.test", "amy", "amy").await;
    let bo = s.create_player("bo@x.test", "bo", "bo").await;
    let code = open_event(&s, &toa, "clean", json!({}), &[&amy, &bo]).await;
    let path = format!("/v1/tournaments/{code}");
    ok(&s, "POST", &format!("{path}/events/1/state"), &toa, json!({"to": "running"})).await;
    let set = format!("{path}/events/1/sets/0/chat");
    let thread = format!("{path}/threads/{}", amy.1.uid);
    for chat in [&format!("{path}/chat"), &thread, &set] {
        refused(&s, "POST", chat, &amy.0, json!({"text": "you badword"}), 422, "filtered").await;
        assert!(texts(&ok(&s, "GET", chat, &amy.0, json!({})).await).is_empty());
    }
    let mut bos = Launcher::connect(&s, &bo.0, &bo.1).await;
    let late = ok(&s, "POST", &set, &amy.0, json!({"text": "a slowbad one"})).await;
    assert_eq!(bos.chat(WAIT).await.unwrap()["message"]["id"], late["id"]);
    assert_eq!(bos.chat(WAIT).await.unwrap()["removed"], late["id"]);
    assert!(texts(&ok(&s, "GET", &set, &bo.0, json!({})).await).is_empty());
    let (audited,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM audit_log WHERE action = 'chat.filtered' AND detail->>'tournament' = $1")
            .bind(&code)
            .fetch_one(&s.pool)
            .await
            .unwrap();
    assert_eq!(audited, 4);
    s.shutdown().await;
}
