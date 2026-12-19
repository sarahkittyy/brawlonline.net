//! endpoints.json.gz (the endpoints' steps, recorded): the endpoints through the registry, the
//! same stand-ins for the Dolphin manager, the mods manager, opening a folder and the downloads,
//! on a scratch folder: the recorded answers as the bridge sends them, events, calls of the
//! managers, URLs fetched, folders opened, log lines and trees on disk.

use crate::blobs::{blobs_of, Blobs};
use crate::common::{response, sha, TempDir};
use crate::{golden, Diffs};
use futures::future::BoxFuture;
use ppo_dolphin_games::games::GamesOptions;
use ppo_dolphin_games::setup::{setup, CatalogNewestHook, GameReleasesHook, GamesDolphin, GamesHandle, GamesMods, GamesSetup};
use ppo_dolphin_games::types::InstalledGame;
use ppo_dolphin_games::{GamesError, GamesResult};
use ppo_dolphin_install::fetch::{Fetch, Request, Response};
use ppo_dolphin_install::{BoxFuture as InstallFuture, InstallResult};
use ppo_ipc::{Events, RecordedEvents, Registry};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const STORE: &str = "https://store.test/downloads/games/";
const OTHER_CATALOG: &str = "https://other.test/games/catalog.json";

#[derive(Default)]
struct Shared {
    catalog: Option<String>,
    netplay: String,
    mods_running: Option<String>,
    dolphin_running: Option<String>,
    mods_fail: bool,
    migration_fails: bool,
    open_path: String,
    calls: Vec<Value>,
    fetched: Vec<String>,
    opened: Vec<String>,
    releases: Option<GameReleasesHook>,
    newest: Option<CatalogNewestHook>,
}

type State = Arc<Mutex<Shared>>;

struct StandIn {
    blobs: Arc<Blobs>,
    served: HashMap<String, String>,
    shared: State,
}

impl StandIn {
    fn answer(&self, request: &Request<'_>) -> InstallResult<Response> {
        let url = request.url.to_owned();
        let range = request.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("range")).map(|(_, v)| v.clone());
        let catalog = {
            let mut s = self.shared.lock().unwrap();
            s.fetched.push(match &range {
                Some(r) => format!("{url} {r}"),
                None => url.clone(),
            });
            s.catalog.clone()
        };
        if request.signal.is_some_and(|s| s.aborted()) {
            return Err(ppo_dolphin_install::fetch::abort_error());
        }
        let name = if url == format!("{STORE}catalog.json") {
            catalog
        } else if url == OTHER_CATALOG {
            Some("catalog other".to_owned())
        } else {
            self.served.get(&url).cloned()
        };
        let Some(name) = name else {
            return Ok(response(if url.ends_with("catalog.json") { 500 } else { 404 }, vec![], b"no".to_vec()));
        };
        let file = &self.blobs[&name];
        let len = file.len();
        let Some((first, last)) = range.as_deref().and_then(|r| r.strip_prefix("bytes=")).and_then(|r| r.split_once('-')) else {
            return Ok(response(200, vec![("content-length", len.to_string())], file.clone()));
        };
        let first: usize = first.parse().unwrap();
        let last = last.parse::<usize>().unwrap().min(len - 1);
        Ok(response(
            206,
            vec![("content-range", format!("bytes {first}-{last}/{len}")), ("content-length", (last - first + 1).to_string())],
            file[first..=last].to_vec(),
        ))
    }
}

impl Fetch for StandIn {
    fn fetch<'a>(&'a self, request: Request<'a>) -> InstallFuture<'a, InstallResult<Response>> {
        let answer = self.answer(&request);
        Box::pin(async move { answer })
    }
}

struct Dolphin(State);

impl GamesDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.0.lock().unwrap().netplay.clone()
    }
    fn running_catalog_id(&self) -> Option<String> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(json!(["dolphin.runningCatalogId"]));
        s.dolphin_running.clone()
    }
    fn set_game_releases(&self, hook: GameReleasesHook) {
        self.0.lock().unwrap().releases = Some(hook);
    }
    fn start_card_migration(&self) -> BoxFuture<'static, Result<(), String>> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(json!(["startCardMigration"]));
        let fails = s.migration_fails;
        Box::pin(async move {
            if fails {
                Err("Error: the cards could not be moved".to_owned())
            } else {
                Ok(())
            }
        })
    }
}

struct Mods(State);

impl GamesMods for Mods {
    fn set_catalog_games(&self, list: Vec<InstalledGame>, removed: Option<String>) -> BoxFuture<'static, GamesResult<()>> {
        let mut s = self.0.lock().unwrap();
        let mut call = vec![json!("setCatalogGames"), serde_json::to_value(&list).unwrap()];
        call.extend(removed.map(Value::String));
        s.calls.push(Value::Array(call));
        let fail = s.mods_fail;
        Box::pin(async move {
            if fail {
                Err(GamesError::error("the mods are busy"))
            } else {
                Ok(())
            }
        })
    }
    fn player_cards_of(&self, card_root: Option<String>, launcher_sha256: Option<String>) -> BoxFuture<'static, GamesResult<Vec<String>>> {
        // (`cardRoot` is the game's card root, undefined when the catalog has none, and
        // `launcherSha256` null when there is none.)
        let arg = json!({ "cardRoot": card_root.map(Value::String).unwrap_or_else(ppo_ipc::js::undefined), "launcherSha256": launcher_sha256 });
        self.0.lock().unwrap().calls.push(json!(["playerCardsOf", arg]));
        Box::pin(async { Ok(Vec::new()) })
    }
    fn running_catalog_id(&self) -> Option<String> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(json!(["mods.runningCatalogId"]));
        s.mods_running.clone()
    }
    fn set_catalog_newest(&self, hook: CatalogNewestHook) {
        self.0.lock().unwrap().newest = Some(hook);
    }
}

/// "<dir>" for the folder, "<time>" for an ISO time.
fn told(dir: &str, v: &Value) -> Value {
    let escaped = serde_json::to_string(dir).unwrap();
    let text = v.to_string().replace(&escaped[1..escaped.len() - 1], "<dir>");
    let b = text.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    let digits = |s: &[u8]| s.iter().all(u8::is_ascii_digit);
    while i < b.len() {
        if i + 24 <= b.len() {
            let s = &b[i..i + 24];
            if digits(&s[0..4]) && s[4] == b'-' && digits(&s[5..7]) && s[7] == b'-' && digits(&s[8..10]) && s[10] == b'T' && digits(&s[11..13]) && s[13] == b':' && digits(&s[14..16]) && s[16] == b':' && digits(&s[17..19]) && s[19] == b'.' && digits(&s[20..23]) && s[23] == b'Z' {
                out.push_str("<time>");
                i += 24;
                continue;
            }
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    serde_json::from_str(&out).unwrap()
}

/// A log line with its durations ("1 s") as "N s": the clock is the computer's.
fn seconds(line: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            if chars.get(j) == Some(&' ') && chars.get(j + 1) == Some(&'s') && chars.get(j + 2).is_none_or(|c| !c.is_alphanumeric()) {
                out.push('N');
                i = j;
                continue;
            }
            out.extend(&chars[i..j]);
            i = j;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn tree(at: &str, rel: &str, out: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(at) else { return };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    for name in names {
        let p = format!("{at}{}{name}", std::path::MAIN_SEPARATOR);
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        if std::fs::metadata(&p).unwrap().is_dir() {
            out.push(json!({ "path": r }));
            tree(&p, &r, out);
        } else {
            let data = std::fs::read(&p).unwrap();
            out.push(if name == "installed.json" {
                json!({ "path": r, "text": String::from_utf8_lossy(&data) })
            } else {
                json!({ "path": r, "size": data.len(), "sha256": sha(&data) })
            });
        }
    }
}

fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

/// A state sent, without what is timing (games.rs says why): the job, error and the entry of a game
/// the step installs. (The queue is compared.)
fn settled(events: &Value, moving: Option<&str>) -> Value {
    Value::Array(
        events
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let mut e = e.clone();
                let state = &mut e[1];
                for key in ["job", "error"] {
                    state.as_object_mut().unwrap().shift_remove(key);
                }
                for entry in state["games"].as_array_mut().unwrap() {
                    if moving.is_some_and(|id| entry["game"]["id"] == id) {
                        for key in ["status", "installedRelease", "missing"] {
                            entry.as_object_mut().unwrap().shift_remove(key);
                        }
                    }
                }
                e
            })
            .collect(),
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_endpoints_answer_as_recorded() {
    let captured = ppo_core::log::capture();
    let g = golden("endpoints.json.gz");
    let blobs = Arc::new(blobs_of(g["blobs"].as_object().unwrap()));
    let tmp = TempDir::new("games-endpoints-golden-");
    let dir = tmp.root();
    let served: HashMap<String, String> = g["served"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect();
    let shared: State = Arc::default();
    {
        let mut s = shared.lock().unwrap();
        s.catalog = Some("catalog v1".into());
        s.netplay = tmp.path("netplay");
    }
    let fetch = Arc::new(StandIn { blobs, served, shared: shared.clone() });
    let recorded = RecordedEvents::new();
    let dolphin = Arc::new(Dolphin(shared.clone()));
    let mods = Arc::new(Mods(shared.clone()));
    let setups = g["setups"].as_array().unwrap();
    let mut registry = Registry::new();
    let mut handle: Option<GamesHandle> = None;
    let mut diffs = Diffs::default();
    let steps = g["steps"].as_array().unwrap();

    for (i, step) in steps.iter().enumerate() {
        for (k, s) in setups.iter().enumerate().filter(|(_, s)| s["at"].as_u64() == Some(i as u64)) {
            let env: HashMap<String, String> = s["env"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect();
            shared.lock().unwrap().migration_fails = s["failMigration"].as_bool().unwrap();
            let mut base = GamesOptions::new(String::new, "");
            base.fetch = Some(fetch.clone());
            base.free_bytes = Some(Arc::new(|_| Box::pin(async { Some(100.0 * 1024f64.powi(3)) })));
            let sh = shared.clone();
            registry = Registry::new();
            handle = Some(setup(
                &mut registry,
                Events::new(recorded.clone()),
                GamesSetup {
                    dolphin: dolphin.clone(),
                    mods: mods.clone(),
                    site: g["site"].as_str().unwrap().to_owned(),
                    open_path: Arc::new(move |p| {
                        let mut s = sh.lock().unwrap();
                        s.opened.push(p);
                        let answer = s.open_path.clone();
                        Box::pin(async move { answer })
                    }),
                    env: Arc::new(move |key| env.get(key).cloned()),
                    is_packaged: s["isPackaged"].as_bool().unwrap(),
                    base: Some(base),
                },
            ));
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            let mut channels = registry.channels();
            let mut theirs: Vec<String> = s["channels"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
            channels.sort();
            theirs.sort();
            let st = shared.lock().unwrap();
            let hooks = [st.releases.is_some(), st.newest.is_some()];
            let got = json!({ "channels": channels, "hooks": hooks, "calls": st.calls, "fetched": st.fetched, "log": captured.take().len() });
            let want = json!({ "channels": theirs, "hooks": [true, true], "calls": s["calls"], "fetched": s["fetched"], "log": s["log"].as_array().unwrap().len() });
            diffs.check(&format!("setup {k}"), "setup", &got.to_string(), &want.to_string());
            drop(st);
            let mut st = shared.lock().unwrap();
            st.calls.clear();
            st.fetched.clear();
        }

        let op = step["op"].as_str().unwrap();
        let output: Value = match op {
            "invoke" => {
                let channel = step["channel"].as_str().unwrap();
                match registry.invoke(channel, step["payload"].clone()).unwrap_or_else(|| panic!("no handler of {channel}")).await {
                    Ok(answer) => answer,
                    Err(err) => json!({ "error": err.js_string() }),
                }
            }
            "ready" => {
                handle.as_ref().unwrap().when_ready();
                Value::Null
            }
            "gameReleases" => {
                let hook = shared.lock().unwrap().releases.clone().unwrap();
                match hook().await {
                    Ok(list) => serde_json::to_value(list).unwrap(),
                    Err(err) => json!({ "error": err.js_string() }),
                }
            }
            "catalogNewest" => {
                let hook = shared.lock().unwrap().newest.clone().unwrap();
                serde_json::to_value(hook(step["id"].as_str().unwrap().to_owned()).await).unwrap()
            }
            "set" => {
                let mut s = shared.lock().unwrap();
                if let Some(c) = step.get("catalog") {
                    s.catalog = c.as_str().map(str::to_owned);
                }
                if let Some(n) = step.get("netplay") {
                    s.netplay = tmp.path(n.as_str().unwrap());
                }
                if let Some(r) = step.get("modsRunning") {
                    s.mods_running = r.as_str().map(str::to_owned);
                }
                if let Some(r) = step.get("dolphinRunning") {
                    s.dolphin_running = r.as_str().map(str::to_owned);
                }
                if let Some(f) = step.get("modsFail") {
                    s.mods_fail = f.as_bool().unwrap();
                }
                if let Some(o) = step.get("openPath") {
                    s.open_path = o.as_str().unwrap().to_owned();
                }
                Value::Null
            }
            "write" => {
                let p = tmp.path(step["path"].as_str().unwrap());
                std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
                std::fs::write(&p, step["text"].as_str().unwrap()).unwrap();
                Value::Null
            }
            "rm" => {
                let p = tmp.path(step["path"].as_str().unwrap());
                let _ = std::fs::remove_dir_all(&p).or_else(|_| std::fs::remove_file(&p));
                Value::Null
            }
            other => panic!("no op {other}"),
        };
        // (What the setup starts without waiting; the start's saves take a little longer.)
        tokio::time::sleep(std::time::Duration::from_millis(if op == "ready" { 300 } else { 50 })).await;
        let (calls, mut fetched, opened) = {
            let mut s = shared.lock().unwrap();
            (std::mem::take(&mut s.calls), std::mem::take(&mut s.fetched), std::mem::take(&mut s.opened))
        };
        fetched.sort();
        let events: Vec<Value> = recorded.take().into_iter().map(|(c, p)| json!([c, p])).collect();
        let log: Vec<String> = captured.take().iter().map(|l| seconds(&format!("{} ({}): {}", l.level.name(), l.scope, l.text))).collect();
        let theirs_log: Vec<String> = step["log"].as_array().unwrap().iter().map(|l| seconds(l.as_str().unwrap())).collect();
        let mut files = Vec::new();
        tree(&dir, "", &mut files);

        let mut case = step.as_object().unwrap().clone();
        for key in ["output", "events", "calls", "fetched", "opened", "log", "tree"] {
            case.remove(key);
        }
        let name = format!("step {i} {}", Value::Object(case));
        let check = |diffs: &mut Diffs, what: &str, got: Value, want: &Value| diffs.check(&name, what, &norm(told(&dir, &got)).to_string(), &norm(want.clone()).to_string());
        check(&mut diffs, "output", output, &step["output"]);
        let got_events = told(&dir, &Value::Array(events));
        let moving = (op == "invoke" && step["channel"].as_str().is_some_and(|c| c.starts_with("games_install"))).then(|| step["payload"]["id"].as_str()).flatten();
        let last = |v: &Value| v.as_array().unwrap().last().cloned().unwrap_or(Value::Null);
        check(&mut diffs, "last event", last(&got_events), &last(&step["events"]));
        // (The page hears of progress at most every 200 ms of the computer's clock: how many states a
        // download sends is timing too. Each kind of state sent is checked.)
        let kinds = |v: Value| {
            let mut kinds: Vec<String> = v.as_array().unwrap().iter().map(|e| norm(e.clone()).to_string()).collect();
            kinds.sort();
            kinds.dedup();
            json!(kinds)
        };
        diffs.check(&name, "events", &kinds(settled(&got_events, moving)).to_string(), &kinds(settled(&step["events"], moving)).to_string());
        check(&mut diffs, "calls", Value::Array(calls), &step["calls"]);
        check(&mut diffs, "fetched", json!(fetched), &step["fetched"]);
        check(&mut diffs, "opened", json!(opened), &step["opened"]);
        check(&mut diffs, "log", json!(log), &json!(theirs_log));
        check(&mut diffs, "tree", Value::Array(files), &step["tree"]);
    }
    diffs.finish(steps.len());
}
