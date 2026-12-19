//! The module's endpoints as the page calls them, against recorded answers (tests/golden/endpoints.json):
//! setup with the accounts, Dolphin and settings managers stood in for (a setup whose `spectateDir()`
//! fails, the setup itself, then 72 steps through all 6 channels and the event, with odd `uid`s and
//! payloads, a whole watch with the chat, a playback Dolphin that cannot start, `stop`); after each step the channel's answer as the bridge sends it or its rejection's text, the
//! events, the stand-ins' calls, the requests as they arrived and the log's lines.
//!
//! The golden file's paths are Windows'.
#![cfg(windows)]

mod common;

use common::*;
use futures::future::BoxFuture;
use ppo_ipc::{Events, IpcError, IpcResult, RecordedEvents, Registry};
use ppo_spectate::setup::{setup_with_http, SpectateDolphin, SpectateSettings, SpectateSetup};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SECOND: &str = "bbbbbbbbbbbb";

#[derive(Default)]
struct World {
    token: Option<String>,
    open: bool,
    status: Value,
    close_on_end: bool,
    disable_chat: bool,
    dir_fails: Option<String>,
    dir_is_file: bool,
    play_fail: Option<String>,
    online_under_file: bool,
    setup_fails: bool,
    last_command_id: Value,
}

impl World {
    fn set(&mut self, changes: &Value) {
        for (key, value) in changes.as_object().unwrap() {
            match key.as_str() {
                "token" => self.token = value.as_str().map(str::to_owned),
                "open" => self.open = value.as_bool().unwrap(),
                "status" => self.status = value.clone(),
                "closeOnEnd" => self.close_on_end = value.as_bool().unwrap(),
                "disableChat" => self.disable_chat = value.as_bool().unwrap(),
                "dirFails" => self.dir_fails = value.as_str().map(str::to_owned),
                "dirIsFile" => self.dir_is_file = value.as_bool().unwrap(),
                "playFail" => self.play_fail = value.as_str().map(str::to_owned),
                "onlineUnderFile" => self.online_under_file = value.as_bool().unwrap(),
                other => panic!("{other}"),
            }
        }
    }
}

#[derive(Clone)]
struct Stand {
    world: Arc<Mutex<World>>,
    calls: Arc<Mutex<Vec<Value>>>,
    listeners: Arc<Mutex<Vec<Box<dyn Fn() + Send + Sync>>>>,
    dir: PathBuf,
}

impl Stand {
    fn call(&self, call: Value) {
        self.calls.lock().unwrap().push(call);
    }
}

impl SpectateDolphin for Stand {
    fn spectate_dir(&self) -> IpcResult<String> {
        self.call(json!(["spectateDir"]));
        let w = self.world.lock().unwrap();
        if w.setup_fails {
            return Err(IpcError::new("the playback install is not there"));
        }
        if let Some(fails) = &w.dir_fails {
            return Err(IpcError::new(fails.clone()));
        }
        let at = if w.dir_is_file { self.dir.join("a-file") } else { self.dir.join("Playback").join("Spectate") };
        Ok(at.to_str().unwrap().to_owned())
    }

    fn netplay_online_dir(&self) -> IpcResult<String> {
        self.call(json!(["netplayOnlineDir"]));
        let at = if self.world.lock().unwrap().online_under_file { self.dir.join("a-file").join("Online") } else { self.dir.join("Online") };
        Ok(at.to_str().unwrap().to_owned())
    }

    fn write_playback_chat(&self, id: &str, chat: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        self.call(json!(["writePlaybackChat", id, chat]));
        let open = self.world.lock().unwrap().open;
        Box::pin(async move { Ok(open) })
    }

    fn write_playback_spectators(&self, id: &str, list: Option<Value>) -> BoxFuture<'static, IpcResult<bool>> {
        self.call(json!(["writePlaybackSpectators", id, list]));
        let open = self.world.lock().unwrap().open;
        Box::pin(async move { Ok(open) })
    }

    fn launch_playback_dolphin(&self, id: &str, comm: Value, pplus_release: Option<String>) -> BoxFuture<'static, IpcResult<()>> {
        // (JSON.parse(JSON.stringify(comm)): what is undefined is left out.)
        let written: Value = serde_json::from_str(&ppo_social::js::json_stringify(&comm)).unwrap();
        self.call(json!(["launchPlaybackDolphin", id, written, { "pplusRelease": pplus_release }]));
        let mut w = self.world.lock().unwrap();
        w.last_command_id = comm["commandId"].clone();
        let answer = match &w.play_fail {
            Some(fail) => Err(IpcError::new(fail.clone())),
            None => {
                w.open = true;
                Ok(())
            }
        };
        Box::pin(async move { answer })
    }

    fn playback_status(&self, id: &str) -> BoxFuture<'static, Option<Value>> {
        assert_eq!(id, "playback");
        let w = self.world.lock().unwrap();
        let status = if w.status.is_null() {
            None
        } else {
            let text = w.status.to_string().replace("\"<last>\"", &w.last_command_id.to_string());
            Some(serde_json::from_str(&text).unwrap())
        };
        Box::pin(async move { status })
    }

    fn is_playback_open(&self, id: &str) -> bool {
        assert_eq!(id, "playback");
        self.world.lock().unwrap().open
    }

    fn close_playback_dolphin(&self, id: &str) {
        self.call(json!(["closePlaybackDolphin", id]));
        self.world.lock().unwrap().open = false;
    }
}

impl SpectateSettings for Stand {
    fn get_disable_chat(&self) -> bool {
        self.call(json!(["getDisableChat"]));
        self.world.lock().unwrap().disable_chat
    }

    fn get_close_dolphin_after_spectating(&self) -> bool {
        self.call(json!(["getCloseDolphinAfterSpectating"]));
        self.world.lock().unwrap().close_on_end
    }

    fn on_disable_chat_change(&self, listener: Box<dyn Fn() + Send + Sync>) {
        self.call(json!(["onSettingChange", "disableChat"]));
        self.listeners.lock().unwrap().push(listener);
    }
}

/// The folder's files: a folder as "<path>/" with "", a file's bytes in hex (path.relative's names).
/// Taken when the step has settled: nothing may change while it is read.
fn files_of(root: &Path) -> serde_json::Map<String, Value> {
    files_now(root).unwrap_or_else(|gone| panic!("{gone} went while the settled folder was read"))
}

/// The folder as it is now, or what went while it was read (work that is still going on: the
/// ignore list's temporary file renamed, the old Spectate folder being cleared).
fn files_now(root: &Path) -> Result<serde_json::Map<String, Value>, String> {
    fn walk(root: &Path, at: &Path, out: &mut serde_json::Map<String, Value>) -> Result<(), String> {
        let gone = |p: &Path, err: std::io::Error| format!("{} ({err})", p.display());
        let mut names: Vec<String> = Vec::new();
        for e in std::fs::read_dir(at).map_err(|err| gone(at, err))? {
            names.push(e.map_err(|err| gone(at, err))?.file_name().into_string().unwrap());
        }
        names.sort();
        for name in names {
            let p = at.join(&name);
            let rel = p.strip_prefix(root).unwrap().to_str().unwrap().to_owned();
            let meta = std::fs::metadata(&p).map_err(|err| gone(&p, err))?;
            if meta.is_dir() {
                out.insert(format!("{rel}/"), json!(""));
                walk(root, &p, out)?;
            } else {
                out.insert(rel, json!(hex(&std::fs::read(&p).map_err(|err| gone(&p, err))?)));
            }
        }
        Ok(())
    }
    let mut out = serde_json::Map::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// The folder is written <dir>, the time in a commandId <t>.
fn told(dir: &Path, value: &Value) -> Value {
    let escaped = serde_json::to_string(dir.to_str().unwrap()).unwrap();
    let text = serde_json::to_string(value).unwrap().replace(&escaped[1..escaped.len() - 1], "<dir>");
    let mut out = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("spectate-") {
        out.push_str(&rest[..at + 9]);
        rest = &rest[at + 9..];
        let b = rest.as_bytes();
        if b.len() > 13 && b[..12].iter().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) && b[12] == b'-' {
            let run = b[13..].iter().take_while(|c| c.is_ascii_digit() || c.is_ascii_lowercase()).count();
            if run > 0 {
                out.push_str(&rest[..13]);
                out.push_str("<t>");
                rest = &rest[13 + run..];
            }
        }
    }
    out.push_str(rest);
    serde_json::from_str(&out).unwrap()
}

struct Seen {
    events: Vec<Value>,
    calls: usize,
    requests: usize,
    logs: Vec<String>,
    logs_seen: usize,
    vanished: usize,
}

struct T {
    server: Server,
    stand: Stand,
    recorded: Arc<RecordedEvents>,
    captured: Arc<ppo_core::log::Captured>,
    seen: Seen,
}

impl T {
    fn gather(&mut self) {
        self.seen.events.extend(self.recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])));
        self.seen.logs.extend(self.captured.take().iter().map(|l| format!("{} ({}) {}", l.level.name(), l.scope, l.text)));
    }

    fn activity(&mut self) -> usize {
        self.gather();
        self.seen.events.len()
            + self.stand.calls.lock().unwrap().len()
            + self.server.requests().len()
            + self.seen.logs.len()
            + match files_now(&self.stand.dir) {
                Ok(files) => Value::Object(files).to_string().len(),
                // Something went while it was read: the disk is still changing, as the script's
                // `activity` counts it too.
                Err(gone) => {
                    self.seen.vanished += 1;
                    eprintln!("still changing: {gone}");
                    usize::MAX / 2 + self.seen.vanished
                }
            }
    }

    /// Until nothing has happened for a while.
    async fn settle(&mut self) {
        let mut last = self.activity();
        let (mut quiet, mut turns) = (0, 0);
        while quiet < 40 && turns < 2000 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let next = self.activity();
            quiet = if next == last { quiet + 1 } else { 0 };
            last = next;
            turns += 1;
        }
    }

    fn taken(&mut self) -> serde_json::Map<String, Value> {
        self.gather();
        let calls = self.stand.calls.lock().unwrap()[self.seen.calls..].to_vec();
        self.seen.calls += calls.len();
        let requests: Vec<Value> = self.server.requests()[self.seen.requests..]
            .iter()
            // The head's lines as they arrived: every header's name, case, value and place.
            // The user agent names the release/app/package.json version, 0.1.0 when the golden was
            // recorded; CI stamps the release's into it.
            .map(|r| {
                let ours = format!("brawl-online-launcher/{}", ppo_common::constants::app_version());
                let headers: Vec<String> = r.headers.iter().map(|h| h.replace(&ours, "brawl-online-launcher/0.1.0")).collect();
                json!({ "line": r.line, "headers": headers, "body": r.body })
            })
            .collect();
        self.seen.requests += requests.len();
        let log = self.seen.logs[self.seen.logs_seen..].to_vec();
        self.seen.logs_seen = self.seen.logs.len();
        let mut out = serde_json::Map::new();
        out.insert("events".into(), Value::Array(std::mem::take(&mut self.seen.events)));
        out.insert("calls".into(), Value::Array(calls));
        out.insert("requests".into(), Value::Array(requests));
        out.insert("log".into(), json!(log));
        match told(&self.stand.dir, &Value::Object(out)) {
            Value::Object(out) => out,
            _ => unreachable!(),
        }
    }
}

/// The chat file's calls and the rest, each in its order: compared at every step. A step the script
/// marks `race` is compared only so: there the chat's writes and the watch's are two chains of
/// promises that both wait for the disk, so which reaches its call first is the disk's doing (at the
/// stream's end the game's file is closed before the last request to playback, while the chat file
/// waits for the ignore list to be read).
fn by_chain(calls: &Value) -> Value {
    let chat = |c: &&Value| {
        matches!(c[0].as_str(), Some("getDisableChat" | "netplayOnlineDir" | "writePlaybackChat" | "writePlaybackSpectators"))
    };
    let calls = calls.as_array().unwrap();
    json!([calls.iter().filter(chat).collect::<Vec<_>>(), calls.iter().filter(|c| !chat(c)).collect::<Vec<_>>()])
}

/// The calls that change something (a request to playback, a file written, Dolphin closed, a
/// listener added), in their order. The reads (the settings, a folder's name, the session token)
/// change nothing anyone can see: where the two chains' reads fall between each other is not
/// compared, only each chain's own order (`by_chain`). (In Node the chat's reads at a first welcome
/// come before the request's, as the chat's job was queued first; here both run at once.)
fn effects(calls: &Value) -> Value {
    let read = |c: &&Value| {
        matches!(
            c[0].as_str(),
            Some("getDisableChat" | "getCloseDolphinAfterSpectating" | "netplayOnlineDir" | "sessionToken" | "spectateDir")
        )
    };
    Value::Array(calls.as_array().unwrap().iter().filter(|c| !read(c)).cloned().collect())
}

fn check(diffs: &mut Vec<String>, what: &str, ours: &Value, theirs: &Value) {
    // (The script runs the source, where V8 names `games`; the launcher's bundle names it `e`.)
    let bundle = |v: &Value| if v["error"] == "TypeError: games is not iterable" { json!({ "error": "TypeError: e is not iterable" }) } else { v.clone() };
    let theirs = &bundle(theirs);
    if !ppo_common::testing::same_json(ours, theirs) {
        diffs.push(format!("{what}:\n  ours:   {ours}\n  theirs: {theirs}"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_endpoints_answer_as_the_typescripts_do() {
    let captured = ppo_core::log::capture();
    let file = golden("endpoints.json");
    let dir = temp_dir("spectate-endpoints-");
    std::fs::create_dir_all(dir.join("Playback").join("Spectate").join("old")).unwrap();
    std::fs::write(dir.join("Playback").join("Spectate").join("old").join("1.brep"), "an old game").unwrap();
    std::fs::write(dir.join("a-file"), "").unwrap();

    let server = Server::start().await;
    let first = {
        let mut e = entry(STREAM, "2026-10-14T01:00:00Z");
        e["spectators"] = json!(2);
        e["build"] = json!("mymod");
        e
    };
    let second = {
        let mut e = entry(SECOND, "2026-10-14T01:05:00Z");
        e["spectators"] = json!(2);
        e
    };
    let playing = {
        let mut e = entry("cccccccccccc", "2026-10-14T01:06:00Z");
        e["spectators"] = json!(2);
        e["players"] =
            json!([{ "uid": ME, "displayName": "me", "connectCode": "ME#1", "characterId": 2, "costume": 0, "teamId": null, "wins": 0 }]);
        e
    };
    server.set_list(json!({ "games": [first, second, playing] }));
    server.handle(|call| {
        let path = call.target.split('?').next().unwrap();
        if path.ends_with("/chat") {
            let text = call.body.as_ref().unwrap()["text"].clone();
            Reply::json(
                200,
                json!({ "line": { "id": 500, "uid": ME, "displayName": "me", "connectCode": "ME#1", "text": text, "at": "2026-11-15T20:00:00.000Z" } }),
            )
        } else if path.ends_with("/spectators") {
            Reply::json(200, json!({ "spectators": [{ "uid": BOB, "displayName": "bob", "connectCode": "BOB#1" }], "next": null, "count": 3 }))
        } else {
            Reply::json(404, json!({ "error": { "code": "not_found", "message": "Not found" } }))
        }
    });

    let world = Arc::new(Mutex::new(World {
        token: Some("token-of-the-session".into()),
        close_on_end: true,
        setup_fails: true,
        ..Default::default()
    }));
    let stand = Stand { world: world.clone(), calls: Default::default(), listeners: Default::default(), dir: dir.clone() };
    let recorded = RecordedEvents::new();
    let mut t = T {
        server: server.clone(),
        stand: stand.clone(),
        recorded: recorded.clone(),
        captured,
        seen: Seen { events: Vec::new(), calls: 0, requests: 0, logs: Vec::new(), logs_seen: 0, vanished: 0 },
    };
    let make = |registry: &mut Registry| {
        let (s, w) = (stand.clone(), world.clone());
        let session_token: Arc<dyn Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync> = Arc::new(move |uid| {
            s.call(json!(["sessionToken", uid]));
            let token = w.lock().unwrap().token.clone();
            Box::pin(async move { token })
        });
        setup_with_http(
            registry,
            Events::new(recorded.clone()),
            SpectateSetup {
                accounts_api: "http://127.0.0.1:4321//".into(),
                session_token,
                dolphin: Arc::new(stand.clone()),
                settings: Arc::new(stand.clone()),
            },
            Some(server.http()),
        )
    };
    let mut diffs = Vec::new();

    // The setup's first step, when the Dolphin manager has no playback install to name.
    let mut failed = Registry::new();
    let error = match make(&mut failed) {
        Ok(_) => Value::Null,
        Err(err) => json!(err.js_string()),
    };
    let mut ours = serde_json::Map::new();
    ours.insert("error".into(), error);
    ours.insert("channels".into(), json!(failed.channels()));
    ours.extend(t.taken());
    check(&mut diffs, "the failed setup", &Value::Object(ours), &file["failedSetup"]);

    world.lock().unwrap().setup_fails = false;
    let mut registry = Registry::new();
    let _client = make(&mut registry).unwrap();
    t.settle().await;
    let mut channels = registry.channels();
    channels.sort();
    let mut ours = serde_json::Map::new();
    ours.insert("channels".into(), json!(channels));
    ours.insert("files".into(), told(&dir, &Value::Object(files_of(&dir))));
    ours.extend(t.taken());
    check(&mut diffs, "setup", &Value::Object(ours), &file["setup"]);

    let registry = Arc::new(registry);
    let mut pending: Option<tokio::task::JoinHandle<Value>> = None;
    let answer = |channel: String, payload: Value| {
        let registry = registry.clone();
        // (The golden file writes no payload as null; the bridge sends it as undefined.)
        let payload = if payload.is_null() { ppo_ipc::js::undefined() } else { payload };
        async move {
            match registry.invoke(&channel, payload).unwrap_or_else(|| panic!("no handler of {channel}")).await {
                Ok(answer) => answer,
                Err(err) => json!({ "error": err.js_string() }),
            }
        }
    };
    for (i, step) in file["steps"].as_array().unwrap().iter().enumerate() {
        let mut output = Value::Null;
        match step["op"].as_str().unwrap() {
            "invoke" => output = answer(step["channel"].as_str().unwrap().into(), step["payload"].clone()).await,
            "begin" => pending = Some(tokio::spawn(answer(step["channel"].as_str().unwrap().into(), step["payload"].clone()))),
            "finish" => output = pending.take().unwrap().await.unwrap(),
            "push" => {
                wait_for("a watch stream", 60_000, || server.has_stream()).await;
                server.raw_bytes(step["text"].as_str().unwrap().as_bytes());
            }
            "set" => world.lock().unwrap().set(&step["world"]),
            "setting" => {
                assert_eq!(step["key"], "disableChat");
                for listener in stand.listeners.lock().unwrap().iter() {
                    listener();
                }
            }
            "files" => output = Value::Object(files_of(&dir)),
            other => panic!("a step this test does not know: {other}"),
        }
        t.settle().await;
        let mut ours = serde_json::Map::new();
        ours.insert("output".into(), told(&dir, &output));
        ours.extend(t.taken());
        check(&mut diffs, &format!("step {i}: calls by chain"), &by_chain(&ours["calls"]), &by_chain(&step["calls"]));
        if step.get("race").is_none() {
            check(&mut diffs, &format!("step {i}: what the calls did, in order"), &effects(&ours["calls"]), &effects(&step["calls"]));
        }
        for key in ["output", "events", "requests", "log"] {
            check(&mut diffs, &format!("step {i} {} {}: {key}", step["op"], step.get("channel").unwrap_or(&Value::Null)), &ours[key], &step[key]);
        }
    }
    // A payload of null (the golden file has none): V8's text for destructuring null, as the other
    // crates' payload goldens record it ("of 'object null' as it is null.").
    for (channel, first) in [("spectate_list", "uid"), ("spectate_watch", "uid"), ("spectate_setAutoPlay", "on"), ("spectate_setAutoPlayGames", "games")] {
        let ours = registry.invoke(channel, Value::Null).unwrap().await.unwrap_err().js_string();
        let theirs = format!("TypeError: Cannot destructure property '{first}' of 'object null' as it is null.");
        if ours != theirs {
            diffs.push(format!("{channel} given null: {ours}"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(diffs.is_empty(), "{} differences:\n{}", diffs.len(), diffs.join("\n"));
}
