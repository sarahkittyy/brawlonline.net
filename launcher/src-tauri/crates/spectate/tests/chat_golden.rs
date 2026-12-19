//! tests/golden/chat.json, a recorded run of 101 steps (start, stop, end, refresh, flush, watch
//! events, Dolphin's outboxes, answers of the server that are refused, empty, no JSON or none at all,
//! a Dolphin that is not open, files that cannot be written, an ignore list that cannot be read or
//! written, Disable Chat, no session), against this SpectatorChat: after each step the files it
//! wrote for Dolphin, the Spectators lists, the ignore list's changes, its requests as they arrived
//! at a plain HTTP server on this computer (every head line, in order and case), and its log lines.

mod common;

use common::*;
use ppo_ipc::IpcError;
use ppo_social::js::json_stringify;
use ppo_spectate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum HiddenMode {
    Ok,
    Throw,
    Reject,
}

struct World {
    writes: Vec<String>,
    lists: Vec<String>,
    hidden_calls: Vec<String>,
    hidden: Vec<String>,
    open: bool,
    disabled: bool,
    hidden_mode: HiddenMode,
    write_fails: bool,
    list_fails: bool,
    set_hidden_fails: bool,
    token: Option<String>,
}

fn text_of(file: &Option<Value>) -> String {
    file.as_ref().map(json_stringify).unwrap_or_else(|| "null".into())
}

/// A request's header lines as they came (names in their case, in their order), the port masked.
fn headers(lines: impl Iterator<Item = String>, port: Option<u16>) -> Vec<String> {
    let headers: Vec<String> = lines
        .map(|h| {
            let (name, value) = h.split_once(": ").unwrap_or_else(|| panic!("a header: {h}"));
            let value = match port {
                Some(port) => value.replace(&format!("127.0.0.1:{port}"), "127.0.0.1:<port>"),
                None => value.to_owned(),
            };
            format!("{name}: {value}")
        })
        .collect();
    headers
}

fn strings(list: &Value) -> Vec<String> {
    list.as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect()
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_chat_of_a_whole_run_is_the_typescripts() {
    let golden = golden("chat.json");
    let captured = ppo_core::log::capture();

    let server = Server::start().await;
    let crowd: Vec<Value> =
        (0..450).map(|i| json!({ "uid": format!("u{i}"), "displayName": format!("n{i}"), "connectCode": format!("C#{i}") })).collect();
    let replies: Arc<Mutex<VecDeque<Reply>>> = Arc::default();
    let next_server_id = AtomicU64::new(500);
    server.handle({
        let replies = replies.clone();
        move |call| {
            if let Some(reply) = replies.lock().unwrap().pop_front() {
                return reply;
            }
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
            if call.target.ends_with("/chat") {
                let id = next_server_id.fetch_add(1, Ordering::SeqCst);
                let text = call.body.as_ref().unwrap()["text"].clone();
                return Reply::json(
                    200,
                    json!({ "line": {
                        "id": id,
                        "uid": ME,
                        "displayName": "me",
                        "connectCode": "ME#1",
                        "text": text,
                        "at": "2026-11-15T20:00:00.000Z",
                    } }),
                );
            }
            Reply { status: 200, body: None }
        }
    });

    let world = Arc::new(Mutex::new(World {
        writes: Vec::new(),
        lists: Vec::new(),
        hidden_calls: Vec::new(),
        hidden: Vec::new(),
        open: true,
        disabled: false,
        hidden_mode: HiddenMode::Ok,
        write_fails: false,
        list_fails: false,
        set_hidden_fails: false,
        token: Some("token-of-the-session".into()),
    }));
    let w = world.clone();
    let chat = SpectatorChat::new(SpectatorChatDeps {
        base_url: server.base_url(),
        user_agent: "brawl-online-launcher/0.2.44".into(),
        get_token: Arc::new({
            let w = w.clone();
            move |_| {
                let token = w.lock().unwrap().token.clone();
                Box::pin(async move { token })
            }
        }),
        write: Arc::new({
            let w = w.clone();
            move |file| {
                let w = w.clone();
                Box::pin(async move {
                    let mut w = w.lock().unwrap();
                    if w.write_fails {
                        return Err(IpcError::new("EBUSY: resource busy or locked, rename 'a' -> 'b'"));
                    }
                    if !w.open {
                        return Ok(false);
                    }
                    w.writes.push(text_of(&file));
                    Ok(true)
                })
            }
        }),
        write_list: Arc::new({
            let w = w.clone();
            move |list| {
                let w = w.clone();
                Box::pin(async move {
                    let mut w = w.lock().unwrap();
                    if w.list_fails {
                        return Err(IpcError::new("the list cannot be written"));
                    }
                    w.lists.push(text_of(&list));
                    Ok(true)
                })
            }
        }),
        read_hidden: Arc::new({
            let w = w.clone();
            move || {
                let (mode, hidden) = {
                    let w = w.lock().unwrap();
                    (w.hidden_mode, w.hidden.clone())
                };
                match mode {
                    HiddenMode::Throw => Err(IpcError::new("No Dolphin installation")),
                    HiddenMode::Reject => Ok(Box::pin(async { Err(IpcError::new("unreadable")) })),
                    HiddenMode::Ok => Ok(Box::pin(async move { Ok(hidden) })),
                }
            }
        }),
        set_hidden: Arc::new({
            let w = w.clone();
            move |who, on| {
                let w = w.clone();
                Box::pin(async move {
                    let mut w = w.lock().unwrap();
                    w.hidden_calls.push(format!("{who} {on}"));
                    if w.set_hidden_fails {
                        return Err(IpcError::new("the ignore list cannot be written"));
                    }
                    w.hidden.retain(|u| *u != who);
                    if on {
                        w.hidden.push(who);
                    }
                    Ok(())
                })
            }
        }),
        disabled: Arc::new({
            let w = w.clone();
            move || w.lock().unwrap().disabled
        }),
        http: Some(server.http()),
    });

    let (mut seen_writes, mut seen_lists, mut seen_calls, mut seen_requests) = (0, 0, 0, 0);
    let (mut requests_checked, mut writes_checked) = (0, 0);
    for step in golden["steps"].as_array().unwrap() {
        let name = step["name"].as_str().unwrap();
        {
            let mut replies = replies.lock().unwrap();
            replies.clear();
            for reply in step["replies"].as_array().unwrap() {
                replies.push_back(Reply { status: reply["status"].as_u64().unwrap() as u16, body: reply["body"].as_str().map(str::to_owned) });
            }
        }
        let act = &step["act"];
        match act["do"].as_str().unwrap() {
            "start" => {
                let count = act.get("count").cloned().unwrap_or(json!(0));
                chat.start(act["account"].as_str().unwrap(), act["stream"].as_str().unwrap(), count);
            }
            "stop" => chat.stop(),
            "end" => chat.end(),
            "refresh" => chat.refresh(),
            "flush" => chat.flush().await,
            "events" => {
                for ev in act["evs"].as_array().unwrap() {
                    chat.on_event(act["stream"].as_str().unwrap(), ev);
                }
            }
            "outbox" => chat.on_outbox(act.get("outbox")).await,
            "set" => {
                let mut w = world.lock().unwrap();
                let flag = |key: &str, now: bool| act.get(key).and_then(Value::as_bool).unwrap_or(now);
                w.open = flag("open", w.open);
                w.disabled = flag("disabled", w.disabled);
                w.write_fails = flag("writeFails", w.write_fails);
                w.list_fails = flag("listFails", w.list_fails);
                w.set_hidden_fails = flag("setHiddenFails", w.set_hidden_fails);
                w.hidden_mode = match act.get("hidden").and_then(Value::as_str) {
                    Some("ok") => HiddenMode::Ok,
                    Some("throw") => HiddenMode::Throw,
                    Some("reject") => HiddenMode::Reject,
                    Some(other) => panic!("{other}"),
                    None => w.hidden_mode,
                };
                match act.get("token") {
                    None => {}
                    Some(Value::Null) => w.token = None,
                    Some(token) => w.token = Some(token.as_str().unwrap().to_owned()),
                }
            }
            other => panic!("{other}"),
        }
        chat.flush().await;
        tokio::time::sleep(Duration::from_millis(40)).await;

        let (writes, lists, calls, hidden) = {
            let w = world.lock().unwrap();
            (w.writes[seen_writes..].to_vec(), w.lists[seen_lists..].to_vec(), w.hidden_calls[seen_calls..].to_vec(), w.hidden.clone())
        };
        seen_writes += writes.len();
        seen_lists += lists.len();
        seen_calls += calls.len();
        assert_eq!(writes, strings(&step["writes"]), "{name}: the files written");
        assert_eq!(lists, strings(&step["lists"]), "{name}: the lists written");
        assert_eq!(calls, strings(&step["hiddenCalls"]), "{name}: the ignore list's changes");
        assert_eq!(hidden, strings(&step["hidden"]), "{name}: the ignore list");

        let all = server.requests();
        let requests: Vec<(String, Vec<String>, String)> =
            all[seen_requests..].iter().map(|r| (r.line.clone(), headers(r.headers.iter().cloned(), Some(server.port)), r.body.clone())).collect();
        seen_requests = all.len();
        let wanted: Vec<(String, Vec<String>, String)> = step["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["line"].as_str().unwrap().to_owned(), headers(strings(&r["headers"]).into_iter(), None), r["body"].as_str().unwrap().to_owned()))
            .collect();
        assert_eq!(requests, wanted, "{name}: the requests");

        let logs: Vec<String> = captured.take().iter().map(|l| format!("{} ({}) {}", l.level.name(), l.scope, l.text)).collect();
        assert_eq!(logs, strings(&step["logs"]), "{name}: the log lines");
        assert_eq!(replies.lock().unwrap().len() as u64, step["unusedReplies"].as_u64().unwrap(), "{name}: the answers not asked for");
        requests_checked += requests.len();
        writes_checked += writes.len();
    }
    // The run is the whole of it.
    assert_eq!(golden["steps"].as_array().unwrap().len(), 101);
    assert_eq!((requests_checked, writes_checked, seen_lists, seen_calls), (44, 59, 10, 7));
}
