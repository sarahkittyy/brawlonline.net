//! spectate/spectator_chat.test.ts, case for case. The TypeScript's tests gave the chat a `fetch`
//! of their own; here it asks a small HTTP server on this computer (tests/common/mod.rs).

mod common;

use common::*;
use ppo_spectate::spectator_chat::{SpectatorChat, SpectatorChatDeps, LIST_PAGE, MAX_LINES};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const OTHER: &str = "0123456789ab";

fn line(id: u64, uid: &str, display_name: &str, text: &str) -> Value {
    let code: String = display_name.chars().take(3).collect::<String>().to_uppercase();
    json!({
        "id": id,
        "uid": uid,
        "displayName": display_name,
        "connectCode": format!("{code}#1"),
        "text": text,
        "at": "2026-11-15T20:00:00.000Z",
    })
}

type AnswerFn = Arc<dyn Fn(&str, &Value) -> Reply + Send + Sync>;

struct T {
    chat: SpectatorChat,
    server: Server,
    writes: Arc<Mutex<Vec<Option<Value>>>>,
    lists: Arc<Mutex<Vec<Option<Value>>>>,
    open: Arc<AtomicBool>,
    disabled: Arc<AtomicBool>,
    hidden: Arc<Mutex<Vec<String>>>,
}

impl T {
    async fn last(&self) -> Option<Value> {
        self.chat.flush().await;
        self.writes.lock().unwrap().last().cloned().expect("a write")
    }

    /// `{ url, body }` of each POST, the url without the server's address.
    fn posts(&self) -> Vec<(String, Value)> {
        self.server.calls().into_iter().filter(|c| c.method == "POST").map(|c| (c.target, c.body.unwrap())).collect()
    }

    fn gets(&self) -> Vec<String> {
        self.server.calls().into_iter().filter(|c| c.method == "GET").map(|c| c.target).collect()
    }

    fn hidden(&self) -> Vec<String> {
        self.hidden.lock().unwrap().clone()
    }

    fn last_list(&self) -> Option<Value> {
        self.lists.lock().unwrap().last().cloned().expect("a list")
    }
}

async fn setup(answer: Option<AnswerFn>) -> T {
    let server = Server::start().await;
    // 450 spectators, served a page at a time as accounts does.
    let crowd: Vec<Value> =
        (0..450).map(|i| json!({ "uid": format!("u{i}"), "displayName": format!("n{i}"), "connectCode": format!("C#{i}") })).collect();
    let next_server_id = AtomicU64::new(100);
    server.handle(move |call| {
        if call.method == "GET" {
            let query = call.target.split_once('?').map(|(_, q)| q).unwrap_or("");
            let param = |name: &str| {
                query.split('&').filter_map(|pair| pair.split_once('=')).find(|(key, _)| *key == name).map(|(_, v)| v.parse::<usize>().unwrap())
            };
            let after = param("after").unwrap_or(0);
            let limit = param("limit").unwrap();
            let page: Vec<Value> = crowd.iter().skip(after).take(limit).cloned().collect();
            let next = if after + limit < crowd.len() { json!((after + limit).to_string()) } else { Value::Null };
            return Reply::json(200, json!({ "count": crowd.len(), "spectators": page, "next": next }));
        }
        let body = call.body.clone().unwrap();
        if let Some(answer) = &answer {
            return answer(&call.target, &body);
        }
        if call.target.ends_with("/chat") {
            let id = next_server_id.fetch_add(1, Ordering::SeqCst);
            Reply::json(200, json!({ "line": line(id, ME, "me", body["text"].as_str().unwrap()) }))
        } else {
            Reply { status: 200, body: None }
        }
    });
    let writes: Arc<Mutex<Vec<Option<Value>>>> = Arc::default();
    let lists: Arc<Mutex<Vec<Option<Value>>>> = Arc::default();
    let open = Arc::new(AtomicBool::new(true));
    let disabled = Arc::new(AtomicBool::new(false));
    let hidden: Arc<Mutex<Vec<String>>> = Arc::default();
    let (w, l, o, d, h, h2) = (writes.clone(), lists.clone(), open.clone(), disabled.clone(), hidden.clone(), hidden.clone());
    let chat = SpectatorChat::new(SpectatorChatDeps {
        base_url: server.base_url(),
        user_agent: "test".into(),
        get_token: Arc::new(|_| Box::pin(async { Some("token".to_owned()) })),
        write: Arc::new(move |file| {
            let (w, o) = (w.clone(), o.clone());
            Box::pin(async move {
                if !o.load(Ordering::SeqCst) {
                    return Ok(false);
                }
                w.lock().unwrap().push(file);
                Ok(true)
            })
        }),
        write_list: Arc::new(move |list| {
            let l = l.clone();
            Box::pin(async move {
                l.lock().unwrap().push(list);
                Ok(true)
            })
        }),
        read_hidden: Arc::new(move || {
            let h = h.clone();
            Ok(Box::pin(async move { Ok(h.lock().unwrap().clone()) }))
        }),
        set_hidden: Arc::new(move |uid, on| {
            let h = h2.clone();
            Box::pin(async move {
                let mut hidden = h.lock().unwrap();
                hidden.retain(|u| *u != uid);
                if on {
                    hidden.push(uid);
                }
                Ok(())
            })
        }),
        disabled: Arc::new(move || d.load(Ordering::SeqCst)),
        http: Some(server.http()),
    });
    T { chat, server, writes, lists, open, disabled, hidden }
}

fn welcome() -> Value {
    json!({
        "type": "welcome",
        "you": ME,
        "stream": { "id": STREAM, "spectators": 2 },
        "chat": [line(1, BOB, "bob", "hi all")],
        "spectators": [
            { "uid": BOB, "displayName": "bob", "connectCode": "BOB#1" },
            { "uid": ME, "displayName": "me", "connectCode": "ME#1" },
        ],
    })
}

fn outbox(run: &str, out: Value) -> Value {
    json!({ "run": run, "out": out })
}

fn last_line(file: &Value) -> Value {
    file["lines"].as_array().unwrap().last().unwrap().clone()
}

#[tokio::test]
async fn writes_the_watch_streams_chat_for_the_playback_dolphin() {
    let t = setup(None).await;
    t.chat.start(ME, STREAM, json!(1));
    t.chat.on_event(STREAM, &welcome());
    t.chat.on_event(STREAM, &json!({ "type": "chat", "line": line(2, BOB, "bob", "nice") }));
    // The same line again (a reconnect's welcome): once.
    t.chat.on_event(STREAM, &json!({ "type": "chat", "line": line(2, BOB, "bob", "nice") }));
    // Another stream's events: not this chat.
    t.chat.on_event(OTHER, &json!({ "type": "chat", "line": line(3, BOB, "bob", "elsewhere") }));
    t.chat.on_event(STREAM, &json!({ "type": "chunk", "game": 1, "i": 0, "b": "" }));
    let f = t.last().await.unwrap();
    assert_eq!(f["stream"], STREAM);
    assert_eq!(f["you"], ME);
    assert_eq!(f["over"], false);
    assert_eq!(f["count"], 2);
    ppo_common::assert_json_eq!(f["spectators"], json!([{ "uid": BOB, "name": "bob", "code": "BOB#1" }, { "uid": ME, "name": "me", "code": "ME#1" }]));
    ppo_common::assert_json_eq!(
        f["lines"],
        json!([
            { "id": 1, "uid": BOB, "name": "bob", "code": "BOB#1", "text": "hi all" },
            { "id": 2, "uid": BOB, "name": "bob", "code": "BOB#1", "text": "nice" },
        ])
    );
    // Who watches changes.
    t.chat.on_event(STREAM, &json!({ "type": "spectators", "count": 5, "names": [{ "uid": BOB, "displayName": "bob", "connectCode": "" }] }));
    let g = t.last().await.unwrap();
    ppo_common::assert_json_eq!(g["spectators"], json!([{ "uid": BOB, "name": "bob", "code": "" }]));
    assert_eq!(g["count"], 5);
}

#[tokio::test]
async fn sends_what_was_typed_and_says_it_took_it() {
    let t = setup(None).await;
    t.chat.start(ME, STREAM, json!(0));
    t.chat.on_event(STREAM, &welcome());
    t.chat.on_outbox(Some(&outbox("r1", json!([{ "seq": 1, "stream": STREAM, "send": "gg" }])))).await;
    ppo_common::assert_json_eq!(t.posts(), vec![(format!("/v1/live/{STREAM}/chat"), json!({ "text": "gg" }))]);
    let mut f = t.last().await.unwrap();
    ppo_common::assert_json_eq!(f["done"], json!({ "run": "r1", "seq": 1 }));
    ppo_common::assert_json_eq!(last_line(&f), json!({ "id": 2, "uid": ME, "name": "me", "code": "ME#1", "text": "gg" }));
    // Its echo on the watch stream: already there.
    t.chat.on_event(STREAM, &json!({ "type": "chat", "line": line(100, ME, "me", "gg") }));
    f = t.last().await.unwrap();
    assert_eq!(f["lines"].as_array().unwrap().len(), 2);
    // The same outbox read again: nothing sent twice.
    t.chat.on_outbox(Some(&outbox("r1", json!([{ "seq": 1, "stream": STREAM, "send": "gg" }])))).await;
    assert_eq!(t.posts().len(), 1);
    // A new Dolphin (another run) counts from 1 again.
    t.chat.on_outbox(Some(&outbox("r2", json!([{ "seq": 1, "stream": STREAM, "send": "again" }])))).await;
    assert_eq!(t.posts().len(), 2);
    ppo_common::assert_json_eq!(t.last().await.unwrap()["done"], json!({ "run": "r2", "seq": 1 }));
}

#[tokio::test]
async fn a_refused_line_comes_back_as_the_servers_notice() {
    let t = setup(Some(Arc::new(|_, _| {
        Reply::json(429, json!({ "error": { "code": "busy", "message": "Chat is busy. Try again in a moment." } }))
    })))
    .await;
    t.chat.start(ME, STREAM, json!(0));
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 1, "stream": STREAM, "send": "hello" }])))).await;
    let f = t.last().await.unwrap();
    ppo_common::assert_json_eq!(f["lines"], json!([{ "id": 1, "notice": "Chat is busy. Try again in a moment." }]));
    ppo_common::assert_json_eq!(f["done"], json!({ "run": "r", "seq": 1 }));
}

#[tokio::test]
async fn drops_what_was_typed_for_a_game_no_longer_watched() {
    let t = setup(None).await;
    t.chat.start(ME, OTHER, json!(0));
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 1, "stream": STREAM, "send": "late" }])))).await;
    assert_eq!(t.posts().len(), 0);
    ppo_common::assert_json_eq!(t.last().await.unwrap()["done"], json!({ "run": "r", "seq": 1 }));
}

#[tokio::test]
async fn ignores_in_the_shared_list_and_reports_a_line_by_the_servers_id() {
    let t = setup(None).await;
    t.chat.start(ME, STREAM, json!(0));
    t.chat.on_event(STREAM, &welcome());
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 1, "stream": STREAM, "hide": BOB, "hidden": true }])))).await;
    assert_eq!(t.hidden(), vec![BOB.to_owned()]);
    ppo_common::assert_json_eq!(t.last().await.unwrap()["hidden"], json!([BOB]));
    t.chat
        .on_outbox(Some(&outbox(
            "r",
            json!([{ "seq": 1, "stream": STREAM, "hide": BOB, "hidden": true }, { "seq": 2, "stream": STREAM, "report": 1 }]),
        )))
        .await;
    ppo_common::assert_json_eq!(t.posts(), vec![(format!("/v1/live/{STREAM}/report"), json!({ "line": 1, "reason": "" }))]);
    ppo_common::assert_json_eq!(last_line(&t.last().await.unwrap()), json!({ "id": 2, "notice": "Reported bob." }));
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 3, "stream": STREAM, "hide": BOB, "hidden": false }])))).await;
    assert_eq!(t.hidden(), Vec::<String>::new());
}

#[tokio::test]
async fn the_streams_end_stopping_disable_chat_and_a_dolphin_not_open_yet() {
    let t = setup(None).await;
    t.open.store(false, Ordering::SeqCst);
    t.chat.start(ME, STREAM, json!(0));
    t.chat.on_event(STREAM, &welcome());
    t.chat.flush().await;
    assert_eq!(t.writes.lock().unwrap().len(), 0);
    t.open.store(true, Ordering::SeqCst);
    assert_eq!(t.last().await.unwrap()["lines"].as_array().unwrap().len(), 1);
    t.chat.end();
    assert_eq!(t.last().await.unwrap()["over"], true);
    t.disabled.store(true, Ordering::SeqCst);
    t.chat.refresh();
    assert_eq!(t.last().await, None);
    t.disabled.store(false, Ordering::SeqCst);
    t.chat.refresh();
    assert_eq!(t.last().await.unwrap()["stream"], STREAM);
    t.chat.stop();
    assert_eq!(t.last().await, None);
    // Another stream: its own chat.
    t.chat.start(ME, OTHER, json!(0));
    ppo_common::assert_json_eq!(t.last().await.unwrap()["lines"], json!([]));
}

#[tokio::test]
async fn keeps_the_newest_lines() {
    let t = setup(None).await;
    t.chat.start(ME, STREAM, json!(0));
    for i in 1..=(MAX_LINES as u64 + 20) {
        t.chat.on_event(STREAM, &json!({ "type": "chat", "line": line(i, BOB, "bob", &format!("line {i}")) }));
    }
    let f = t.last().await.unwrap();
    assert_eq!(f["lines"].as_array().unwrap().len(), MAX_LINES);
    assert_eq!(last_line(&f)["text"], format!("line {}", MAX_LINES + 20));
}

#[tokio::test]
async fn loads_the_spectators_windows_list_a_page_at_a_time() {
    let t = setup(None).await;
    t.chat.start(ME, STREAM, json!(0));
    // Scrolled to the end before it was ever opened: nothing to load yet.
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 1, "stream": STREAM, "list": "next" }])))).await;
    assert_eq!(t.gets().len(), 0);
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 2, "stream": STREAM, "list": "first" }])))).await;
    assert_eq!(t.gets(), vec![format!("/v1/live/{STREAM}/spectators?limit={LIST_PAGE}")]);
    let mut list = t.last_list().unwrap();
    assert_eq!(list["more"], true);
    assert_eq!(list["names"].as_array().unwrap().len(), LIST_PAGE);
    ppo_common::assert_json_eq!(list["names"][0], json!({ "uid": "u0", "name": "n0", "code": "C#0" }));
    assert_eq!(list["count"], 450);
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 3, "stream": STREAM, "list": "next" }])))).await;
    assert!(t.gets().last().unwrap().contains(&format!("&after={LIST_PAGE}")));
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 4, "stream": STREAM, "list": "next" }])))).await;
    list = t.last_list().unwrap();
    assert_eq!(list["more"], false);
    assert_eq!(list["names"].as_array().unwrap().len(), 450);
    // No more pages: nothing asked.
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 5, "stream": STREAM, "list": "next" }])))).await;
    assert_eq!(t.gets().len(), 3);
    ppo_common::assert_json_eq!(t.last().await.unwrap()["done"], json!({ "run": "r", "seq": 5 }));
    // Opened again: from the first page.
    t.chat.on_outbox(Some(&outbox("r", json!([{ "seq": 6, "stream": STREAM, "list": "first" }])))).await;
    assert_eq!(t.last_list().unwrap()["names"].as_array().unwrap().len(), LIST_PAGE);
    // Another stream: the list goes.
    t.chat.start(ME, OTHER, json!(0));
    wait_for("the list is dropped", 3000, || t.lists.lock().unwrap().last() == Some(&None)).await;
    assert_eq!(t.last_list(), None);
}
