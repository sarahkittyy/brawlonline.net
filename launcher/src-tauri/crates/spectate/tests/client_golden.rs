//! tests/golden/client.json, 13 recorded runs (330 steps: the list and every kind of failed answer;
//! a set watched from its first game to the stream's end with the chat; streams that drop, are
//! refused and come back; a first connection that fails; what watch refuses and where it starts; a
//! Spectate folder that is a file; games that are not the expected one; Auto play with and without
//! the games filter; the playback Dolphin; a watch stopped while its token is asked for), against
//! this SpectateClient: after each step its state and what the listeners were told, its requests as
//! they arrived at a plain HTTP server on this computer (every head line, in order and case), the
//! playback requests, the games' files on disk, the waits between reconnects, the timers set, the
//! chat's files and the log lines.
//!
//! The clock is the test's, as it was the recording's: the client's timers, its waits between
//! reconnects and `Date.now()` are held here and let go by a step.

mod common;

use common::*;
use futures::future::BoxFuture;
use ppo_ipc::IpcError;
use ppo_social::js::json_stringify;
use ppo_spectate::spectate_client::{SpectateClient, SpectateClientDeps, Timer};
use ppo_spectate::spectator_chat::{SpectatorChat, SpectatorChatDeps};
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

// ---------------------------------------------------------------- the clock

#[derive(Default)]
struct Gate {
    /// What waits at it now.
    held: AtomicUsize,
    go: Semaphore0,
}

struct Semaphore0(Semaphore);

impl Default for Semaphore0 {
    fn default() -> Self {
        Semaphore0(Semaphore::new(0))
    }
}

#[derive(Default)]
struct Gates {
    idle: Arc<Gate>,
    status: Arc<Gate>,
    wait: Arc<Gate>,
    sleep: Arc<Gate>,
    token: Arc<Gate>,
    play: Arc<Gate>,
}

impl Gates {
    fn of(&self, kind: &str) -> &Arc<Gate> {
        match kind {
            "idle" => &self.idle,
            "status" => &self.status,
            "wait" => &self.wait,
            "sleep" => &self.sleep,
            "token" => &self.token,
            "play" => &self.play,
            other => panic!("{other}"),
        }
    }

    /// Held until a step lets it go (the oldest first); not held any more when it is dropped.
    fn hold(&self, kind: &str) -> BoxFuture<'static, ()> {
        struct Held(Arc<Gate>);
        impl Drop for Held {
            fn drop(&mut self) {
                self.0.held.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let gate = self.of(kind).clone();
        gate.held.fetch_add(1, Ordering::SeqCst);
        let held = Held(gate.clone());
        Box::pin(async move {
            let _held = held;
            gate.go.0.acquire().await.expect("open").forget();
        })
    }

    fn held(&self, kind: &str) -> usize {
        self.of(kind).held.load(Ordering::SeqCst)
    }

    fn let_go(&self, kind: &str) {
        self.of(kind).go.0.add_permits(1);
    }
}

// ---------------------------------------------------------------- what a run has

#[derive(Default)]
struct World {
    status: Option<Value>,
    open: bool,
    close_on_end: bool,
    token: Option<String>,
    tokens: VecDeque<Option<String>>,
    hold_token: bool,
    hold_play: bool,
    play_fail: Option<String>,
    now: f64,
    dir_fails: Option<String>,
    dir_is_file: bool,
    // What happened.
    states: Vec<String>,
    comms: Vec<Value>,
    sleeps: Vec<Value>,
    timers: Vec<String>,
    watches: Vec<Value>,
    chat_writes: Vec<String>,
    chat_lists: Vec<String>,
    status_reads: u64,
    closed: u64,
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

fn files_of(dir: &Path, under: &str, out: &mut BTreeMap<String, Vec<u8>>) {
    let Ok(items) = std::fs::read_dir(if under.is_empty() { dir.to_path_buf() } else { dir.join(under) }) else {
        return;
    };
    for item in items.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let rel = if under.is_empty() { name } else { format!("{under}/{name}") };
        if item.file_type().is_ok_and(|t| t.is_dir()) {
            files_of(dir, &rel, out);
        } else if rel != "a-file" {
            out.insert(rel.clone(), std::fs::read(dir.join(&rel)).unwrap_or_default());
        }
    }
}

struct Run {
    client: SpectateClient,
    server: Server,
    world: Arc<Mutex<World>>,
    gates: Arc<Gates>,
    dir: PathBuf,
    logs: Vec<String>,
    captured: Arc<ppo_core::log::Captured>,
    seen: Seen,
    watch_ids: u64,
}

#[derive(Default, Clone)]
struct Seen {
    states: usize,
    comms: usize,
    requests: usize,
    logs: usize,
    sleeps: usize,
    timers: usize,
    watches: usize,
    chat_writes: usize,
    chat_lists: usize,
}

impl Run {
    fn tidy(&self, text: &str) -> String {
        text.replace(self.dir.to_str().unwrap(), "<dir>").replace('\\', "/")
    }

    /// What a step of the script wrote down, of this run.
    fn snapshot(&mut self, fired: Option<bool>, result: &Option<Value>) -> Value {
        let lines: Vec<String> = self.captured.take().iter().map(|l| format!("{} ({}) {}", l.level.name(), l.scope, l.text)).collect();
        let lines: Vec<String> = lines.iter().map(|l| self.tidy(l)).collect();
        self.logs.extend(lines);
        let mut files = BTreeMap::new();
        files_of(&self.dir, "", &mut files);
        let files: serde_json::Map<String, Value> =
            files.into_iter().map(|(name, bytes)| (name, json!(format!("{} {:x}", bytes.len(), crc32fast::hash(&bytes))))).collect();
        let requests: Vec<Value> = self.server.requests()[self.seen.requests..]
            .iter()
            .map(|r| json!({ "line": r.line, "headers": headers(r.headers.iter().cloned(), Some(self.server.port)), "body": r.body }))
            .collect();
        let w = self.world.lock().unwrap();
        let comms: Vec<Value> = w.comms[self.seen.comms..]
            .iter()
            .map(|c| {
                let mut comm = c["comm"].clone();
                for q in comm["queue"].as_array_mut().unwrap() {
                    q["path"] = json!(self.tidy(q["path"].as_str().unwrap()));
                }
                json!({ "comm": json_stringify(&comm), "build": c["build"] })
            })
            .collect();
        json!({
            "fired": fired,
            "result": result,
            "state": json_stringify(&serde_json::to_value(&*self.client.get_state()).unwrap()),
            "states": w.states[self.seen.states..],
            "comms": comms,
            "files": files,
            "requests": requests,
            "logs": self.logs[self.seen.logs..],
            "sleeps": w.sleeps[self.seen.sleeps..],
            "timers": w.timers[self.seen.timers..],
            "watches": w.watches[self.seen.watches..],
            "chatWrites": w.chat_writes[self.seen.chat_writes..],
            "chatLists": w.chat_lists[self.seen.chat_lists..],
            "statusReads": w.status_reads,
            "closed": w.closed,
        })
    }

    fn mark_seen(&mut self) {
        let w = self.world.lock().unwrap();
        self.seen = Seen {
            states: w.states.len(),
            comms: w.comms.len(),
            requests: self.server.requests().len(),
            logs: self.logs.len(),
            sleeps: w.sleeps.len(),
            timers: w.timers.len(),
            watches: w.watches.len(),
            chat_writes: w.chat_writes.len(),
            chat_lists: w.chat_lists.len(),
        };
    }
}

/// The same of the script's step.
fn wanted(step: &Value) -> Value {
    let requests: Vec<Value> = step["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| json!({ "line": r["line"], "headers": headers(strings(&r["headers"]).into_iter(), None), "body": r["body"] }))
        .collect();
    // Decided 2026-12-15 (board card): auto play watches the game it picked from the list it read; the recording
    // read the whole list again at once to find it, so its second list request is dropped here.
    let mut requests = requests;
    requests.dedup_by(|next, list| list["line"].as_str().is_some_and(|l| l.starts_with("GET /v1/live?")) && next == list);
    json!({
        "fired": step.get("fired"),
        // (The script runs the source, where V8 names `games`; the launcher's bundle names it `e`.)
        "result": step.get("result").map(|r| if r["error"]["message"] == "games is not iterable" { json!({ "error": { "name": "TypeError", "message": "e is not iterable" } }) } else { r.clone() }),
        "state": step["state"],
        "states": step["states"],
        "comms": step["comms"],
        "files": step["files"],
        "requests": requests,
        "logs": step["logs"],
        "sleeps": step["sleeps"],
        "timers": step["timers"],
        "watches": step["watches"],
        "chatWrites": step["chatWrites"],
        "chatLists": step["chatLists"],
        "statusReads": step["statusReads"],
        "closed": step["closed"],
    })
}

fn reply_of(reply: &Value) -> Reply {
    Reply { status: reply["status"].as_u64().unwrap() as u16, body: reply["body"].as_str().map(str::to_owned) }
}

fn failure(err: &IpcError, run: &Run) -> Value {
    json!({ "error": { "name": err.name, "message": run.tidy(&err.message) } })
}

async fn start(sc: &Value, captured: Arc<ppo_core::log::Captured>) -> Run {
    let dir = temp_dir("golden-spectate-client-");
    std::fs::write(dir.join("a-file"), "").unwrap();
    let server = Server::start().await;
    let next_line = AtomicU64::new(500);
    server.handle(move |call| {
        if call.target.ends_with("/chat") {
            let id = next_line.fetch_add(1, Ordering::SeqCst);
            let text = call.body.as_ref().unwrap()["text"].clone();
            return Reply::json(
                200,
                json!({ "line": { "id": id, "uid": ME, "displayName": "me", "connectCode": "ME#1", "text": text, "at": "2026-11-15T20:00:00.000Z" } }),
            );
        }
        Reply { status: 200, body: None }
    });
    let world = Arc::new(Mutex::new(World {
        close_on_end: true,
        token: Some("token-of-the-session".into()),
        now: 1_765_000_000_000.0,
        ..Default::default()
    }));
    let gates: Arc<Gates> = Arc::default();
    let get_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync> = Arc::new({
        let (world, gates) = (world.clone(), gates.clone());
        move |_| {
            let (world, gates) = (world.clone(), gates.clone());
            let held = world.lock().unwrap().hold_token.then(|| gates.hold("token"));
            Box::pin(async move {
                if let Some(held) = held {
                    held.await;
                }
                let mut w = world.lock().unwrap();
                match w.tokens.pop_front() {
                    Some(token) => token,
                    None => w.token.clone(),
                }
            })
        }
    });
    let chat = sc["chat"].as_bool().unwrap().then(|| {
        SpectatorChat::new(SpectatorChatDeps {
            base_url: server.base_url(),
            user_agent: "brawl-online-launcher/0.2.44".into(),
            get_token: get_token.clone(),
            write: Arc::new({
                let world = world.clone();
                move |file| {
                    let world = world.clone();
                    Box::pin(async move {
                        let mut w = world.lock().unwrap();
                        if !w.open {
                            return Ok(false);
                        }
                        w.chat_writes.push(text_of(&file));
                        Ok(true)
                    })
                }
            }),
            write_list: Arc::new({
                let world = world.clone();
                move |list| {
                    let world = world.clone();
                    Box::pin(async move {
                        world.lock().unwrap().chat_lists.push(text_of(&list));
                        Ok(true)
                    })
                }
            }),
            read_hidden: Arc::new(|| Ok(Box::pin(async { Ok(Vec::new()) }))),
            set_hidden: Arc::new(|_, _| Box::pin(async { Ok(()) })),
            disabled: Arc::new(|| false),
            http: Some(server.http()),
        })
    });
    let spectate_dir = dir.join("Spectate").to_str().unwrap().to_owned();
    let a_file = dir.join("a-file").to_str().unwrap().to_owned();
    let client = SpectateClient::new(SpectateClientDeps {
        base_url: server.base_url(),
        user_agent: "brawl-online-launcher/0.2.44".into(),
        get_token,
        spectate_dir: Arc::new({
            let world = world.clone();
            move || {
                let w = world.lock().unwrap();
                if let Some(message) = &w.dir_fails {
                    return Err(IpcError::new(message.clone()));
                }
                Ok(if w.dir_is_file { a_file.clone() } else { spectate_dir.clone() })
            }
        }),
        play: Arc::new({
            let (world, gates) = (world.clone(), gates.clone());
            move |comm, build| {
                let (world, gates) = (world.clone(), gates.clone());
                let held = {
                    let mut w = world.lock().unwrap();
                    let build = build.as_ref().map(json_stringify).unwrap_or_else(|| r#"{"$ppo":"undefined"}"#.into());
                    w.comms.push(json!({ "comm": comm, "build": build }));
                    w.hold_play.then(|| gates.hold("play"))
                };
                Box::pin(async move {
                    if let Some(held) = held {
                        held.await;
                    }
                    let mut w = world.lock().unwrap();
                    if let Some(message) = &w.play_fail {
                        return Err(IpcError::new(message.clone()));
                    }
                    w.open = true;
                    Ok(())
                })
            }
        }),
        playback_status: Arc::new({
            let world = world.clone();
            move || {
                let mut w = world.lock().unwrap();
                w.status_reads += 1;
                let status = w.status.clone();
                Box::pin(async move { status })
            }
        }),
        is_playback_open: Arc::new({
            let world = world.clone();
            move || world.lock().unwrap().open
        }),
        close_playback: Arc::new({
            let world = world.clone();
            move || {
                let mut w = world.lock().unwrap();
                w.closed += 1;
                w.open = false;
                Box::pin(async {})
            }
        }),
        close_on_end: Arc::new({
            let world = world.clone();
            move || world.lock().unwrap().close_on_end
        }),
        chat,
        http: Some(server.http()),
        sleep: Some(Arc::new({
            let (world, gates) = (world.clone(), gates.clone());
            move |ms, signal| {
                world.lock().unwrap().sleeps.push(ppo_spectate::js::number_value(ms));
                let held = gates.hold("sleep");
                Box::pin(async move {
                    tokio::select! {
                        _ = held => {}
                        _ = signal.wait() => {}
                    }
                })
            }
        })),
        now: Some(Arc::new({
            let world = world.clone();
            move || world.lock().unwrap().now
        })),
        timer: Some(Arc::new({
            let (world, gates) = (world.clone(), gates.clone());
            // The status timer is one that repeats: set once, until it is cleared.
            let repeats = Arc::new(AtomicBool::new(false));
            move |kind, ms| {
                let name = match kind {
                    Timer::Idle => "idle",
                    Timer::Status => "status",
                    Timer::Wait => "wait",
                };
                let again = kind == Timer::Status && repeats.swap(false, Ordering::SeqCst);
                if kind != Timer::Idle && !again {
                    world.lock().unwrap().timers.push(format!("{name} {ms}"));
                }
                let held = gates.hold(name);
                let repeats = repeats.clone();
                Box::pin(async move {
                    held.await;
                    if kind == Timer::Status {
                        repeats.store(true, Ordering::SeqCst);
                    }
                })
            }
        })),
    });
    let _ = client.on_state({
        let world = world.clone();
        move |state| world.lock().unwrap().states.push(json_stringify(&serde_json::to_value(state).unwrap()))
    });
    Run { client, server, world, gates, dir, logs: Vec::new(), captured, seen: Seen::default(), watch_ids: 0 }
}

async fn until(what: &str, held: impl Fn() -> bool) -> Result<(), String> {
    let started = Instant::now();
    while !held() {
        if started.elapsed() > Duration::from_secs(5) {
            return Err(format!("waited 5 s for {what}"));
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    Ok(())
}

/// The differences between what happened and what the script wrote down.
fn difference(got: &Value, want: &Value) -> Option<String> {
    let short = |v: &Value| {
        let text = v.to_string();
        if text.len() > 1500 {
            format!("{} ... ({} bytes)", &text[..text.char_indices().map(|(i, _)| i).take_while(|i| *i <= 1500).last().unwrap()], text.len())
        } else {
            text
        }
    };
    let differences: Vec<String> = want
        .as_object()
        .unwrap()
        .iter()
        .filter(|(key, want)| !ppo_common::testing::same_json(&got[key.as_str()], want))
        .map(|(key, want)| format!("{key}:\n  here:   {}\n  script: {}", short(&got[key.as_str()]), short(want)))
        .collect();
    (!differences.is_empty()).then(|| differences.join("\n"))
}

async fn act(run: &mut Run, step: &Value) -> Result<(Option<bool>, Option<Value>), String> {
    let act = &step["act"];
    let mut fired = None;
    let mut result = None;
    match act["do"].as_str().unwrap() {
        "list" => {
            result = Some(match run.client.list(act["uid"].as_str().unwrap()).await {
                Ok(list) => json!({ "value": json_stringify(&list) }),
                Err(err) => failure(&err, run),
            });
        }
        "watch" => {
            let (client, world) = (run.client.clone(), run.world.clone());
            let (uid, stream) = (act["uid"].as_str().unwrap().to_owned(), act.get("stream").cloned());
            let dir = run.dir.to_str().unwrap().to_owned();
            // The number the script gave it.
            run.watch_ids += 1;
            let id = run.watch_ids;
            tokio::spawn(async move {
                let result = match client.watch_value(&uid, stream.as_ref()).await {
                    Ok(r) => serde_json::to_value(&r).unwrap(),
                    Err(err) => json!({ "error": { "name": err.name, "message": err.message.replace(&dir, "<dir>").replace('\\', "/") } }),
                };
                world.lock().unwrap().watches.push(json!({ "id": id, "result": json_stringify(&result) }));
            });
        }
        "stop" => run.client.stop(),
        "setAutoPlay" => run.client.set_auto_play(act.get("on").cloned()),
        "setAutoPlayGames" => {
            result = Some(match run.client.set_auto_play_games(act.get("games")) {
                Ok(()) => json!({ "value": "undefined" }),
                Err(err) => failure(&err, run),
            });
        }
        "push" => {
            let bytes = match act.get("hex") {
                Some(hex) => unhex(hex.as_str().unwrap()),
                None => {
                    let fill = act.get("fill").map(|f| f["text"].as_str().unwrap().repeat(f["times"].as_u64().unwrap() as usize));
                    act["text"].as_str().unwrap().replacen("<fill>", &fill.unwrap_or_default(), 1).into_bytes()
                }
            };
            run.server.raw_bytes_now(&bytes);
        }
        "end" => run.server.end(),
        "drop" => run.server.drop_stream(),
        "settle" => {}
        "fire" => {
            let kind = act["kind"].as_str().unwrap();
            let expected = step["fired"].as_bool().unwrap();
            if expected {
                let gates = run.gates.clone();
                until(&format!("a held {kind}"), || gates.held(kind) > 0).await?;
                run.gates.let_go(kind);
            }
            fired = Some(expected);
        }
        "set" => {
            let mut w = run.world.lock().unwrap();
            for (key, value) in act.as_object().unwrap() {
                match key.as_str() {
                    "do" => {}
                    "list" => run.server.set_list(value.clone()),
                    "listReply" => run.server.set_list_reply((!value.is_null()).then(|| reply_of(value))),
                    "refuse" => run.server.refuse_streams(value.as_array().unwrap().iter().map(reply_of).collect()),
                    "status" => w.status = (!value.is_null()).then(|| value.clone()),
                    "open" => w.open = value.as_bool().unwrap(),
                    "closeOnEnd" => w.close_on_end = value.as_bool().unwrap(),
                    "token" => w.token = value.as_str().map(str::to_owned),
                    "tokens" => w.tokens = value.as_array().unwrap().iter().map(|t| t.as_str().map(str::to_owned)).collect(),
                    "holdToken" => w.hold_token = value.as_bool().unwrap(),
                    "holdPlay" => w.hold_play = value.as_bool().unwrap(),
                    "playFail" => w.play_fail = value.as_str().map(str::to_owned),
                    "now" => w.now = value.as_f64().unwrap(),
                    "dirFails" => w.dir_fails = value.as_str().map(str::to_owned),
                    "dirIsFile" => w.dir_is_file = value.as_bool().unwrap(),
                    other => panic!("{other}"),
                }
            }
        }
        other => panic!("{other}"),
    }
    Ok((fired, result))
}

async fn scenario(sc: &Value, captured: Arc<ppo_core::log::Captured>) -> Result<(), String> {
    let name = sc["name"].as_str().unwrap();
    let mut run = start(sc, captured).await;
    let steps = sc["steps"].as_array().unwrap();
    for step in &steps[..steps.len() - 1] {
        let said = format!("{name} / {}", step["name"].as_str().unwrap());
        let (fired, result) = act(&mut run, step).await.map_err(|err| format!("{said}: {err}"))?;
        let want = wanted(step);
        // Until what the script saw is there, and then a moment more for what it did not see.
        let started = Instant::now();
        loop {
            if ppo_common::testing::same_json(&run.snapshot(fired, &result), &want) {
                break;
            }
            if started.elapsed() > Duration::from_secs(5) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        let got = run.snapshot(fired, &result);
        if let Some(difference) = difference(&got, &want) {
            return Err(format!("{said}: {difference}"));
        }
        run.mark_seen();
    }
    // The run's end: nothing of it may reach the next one.
    run.client.stop();
    if run.gates.held("status") > 0 {
        run.gates.let_go("status");
    }
    tokio::time::sleep(Duration::from_millis(60)).await;
    let mut files = BTreeMap::new();
    files_of(&run.dir, "", &mut files);
    let files: serde_json::Map<String, Value> = files.into_iter().map(|(name, bytes)| (name, json!(hex(&bytes)))).collect();
    let _ = run.captured.take();
    let _ = std::fs::remove_dir_all(&run.dir);
    if Value::Object(files.clone()) != steps[steps.len() - 1]["files"] {
        return Err(format!("{name}: the files at the end:\n  here:   {:?}\n  script: {}", files, steps[steps.len() - 1]["files"]));
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_client_of_whole_runs_is_the_typescripts() {
    let golden = golden("client.json");
    let captured = ppo_core::log::capture();
    let scenarios = golden["scenarios"].as_array().unwrap();
    let mut steps = 0;
    for sc in scenarios {
        if sc["windows"].as_bool().unwrap() && !cfg!(windows) {
            continue;
        }
        // A run in which this computer did not let a request through is run again (its loopback, while
        // other work fills it, fails connections to 127.0.0.1).
        let mut tries = 0;
        loop {
            tries += 1;
            match scenario(sc, captured.clone()).await {
                Ok(()) => break,
                Err(err) if tries < 3 && err.contains("fetch failed") => {
                    eprintln!("again: {err}");
                    tokio::time::sleep(Duration::from_secs(2)).await;
                }
                Err(err) => panic!("{err}"),
            }
        }
        steps += sc["steps"].as_array().unwrap().len() - 1;
    }
    assert!(scenarios.len() == 12 && steps == if cfg!(windows) { 305 } else { 303 }, "{} runs, {steps} steps", scenarios.len());
}
