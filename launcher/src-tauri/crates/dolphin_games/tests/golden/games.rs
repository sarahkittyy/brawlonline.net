//! games.json.gz (the games store's scenarios, recorded): the same scenarios on a scratch folder,
//! the same files served by the same stand-in, the clock fixed, must give the recorded answers or
//! errors, states sent, games told, log lines, requests and trees on disk.

use crate::blobs::{blobs_of, Blobs};
use crate::common::{response, sha, TempDir};
use crate::{golden, Diffs};
use futures::future::BoxFuture;
use ppo_dolphin_games::games::{Games, GamesOptions, OwnFiles};
use ppo_dolphin_games::GamesError;
use ppo_dolphin_install::fetch::{Fetch, Request, Response};
use ppo_dolphin_install::{BoxFuture as InstallFuture, InstallResult};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct Shared {
    catalog: Option<String>,
    cancel_on: Option<String>,
    free: Option<f64>,
    own: HashMap<String, OwnFiles>,
    player_cards: HashMap<String, Vec<String>>,
    requests: Vec<Value>,
    events: Vec<Value>,
    told: Vec<Value>,
    log: Vec<String>,
}

struct StandIn {
    blobs: Arc<Blobs>,
    served: HashMap<String, String>,
    catalog_url: String,
    shared: Arc<Mutex<Shared>>,
    games: Arc<OnceLock<Games>>,
}

impl StandIn {
    fn answer(&self, request: &Request<'_>) -> InstallResult<Response> {
        let url = request.url.to_owned();
        // (undici asks with these two for `cache: "no-store"`: written as the recorded requests have them.)
        let no_store = request.headers.iter().any(|(n, v)| n.eq_ignore_ascii_case("pragma") && v == "no-cache");
        let headers: Vec<(String, String)> = request
            .headers
            .iter()
            .filter(|(n, _)| !(no_store && (n.eq_ignore_ascii_case("pragma") || n.eq_ignore_ascii_case("cache-control"))))
            .map(|(n, v)| (n.to_string(), v.clone()))
            .collect();
        let cancel = {
            let mut s = self.shared.lock().unwrap();
            s.requests.push(json!({ "method": "GET", "url": url, "headers": headers.iter().map(|(n, v)| json!([n, v])).collect::<Vec<_>>(), "cache": if no_store { json!("no-store") } else { Value::Null } }));
            match &s.cancel_on {
                Some(c) if url.contains(c.as_str()) => {
                    s.cancel_on = None;
                    true
                }
                _ => false,
            }
        };
        if cancel {
            self.games.get().unwrap().cancel();
        }
        if request.signal.is_some_and(|s| s.aborted()) {
            return Err(ppo_dolphin_install::fetch::abort_error());
        }
        let name = if url == self.catalog_url {
            match self.shared.lock().unwrap().catalog.clone() {
                Some(c) => Some(c),
                None => return Ok(response(500, vec![], b"down".to_vec())),
            }
        } else {
            self.served.get(&url).cloned()
        };
        let Some(name) = name else {
            return Ok(response(404, vec![], b"no".to_vec()));
        };
        let file = &self.blobs[&name];
        let len = file.len() as i64;
        let Some((_, range)) = headers.iter().find(|(n, _)| n.eq_ignore_ascii_case("range")) else {
            return Ok(response(200, vec![("content-length", len.to_string())], file.clone()));
        };
        let spec = range.strip_prefix("bytes=").unwrap();
        let (a, b) = spec.split_once('-').unwrap();
        let num = |s: &str| s.parse::<i64>().unwrap();
        let mut first = if a.is_empty() { (len - num(b)).max(0) } else { num(a) };
        let mut last = if a.is_empty() || b.is_empty() { len - 1 } else { num(b).min(len - 1) };
        if first >= len || first > last {
            return Ok(response(416, vec![("content-range", format!("bytes */{len}"))], Vec::new()));
        }
        first = first.max(0);
        last = last.max(first);
        Ok(response(
            206,
            vec![("content-range", format!("bytes {first}-{last}/{len}")), ("content-length", (last - first + 1).to_string())],
            file[first as usize..=last as usize].to_vec(),
        ))
    }
}

impl Fetch for StandIn {
    fn fetch<'a>(&'a self, request: Request<'a>) -> InstallFuture<'a, InstallResult<Response>> {
        let answer = self.answer(&request);
        Box::pin(async move { answer })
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

/// A log line with each duration in whole seconds (" 12 s", "(check and copy 0 s,") as " N s".
fn seconds_masked(line: &str) -> String {
    let c: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < c.len() {
        if c[i].is_ascii_digit() && (i == 0 || c[i - 1] == ' ') {
            let mut j = i;
            while j < c.len() && c[j].is_ascii_digit() {
                j += 1;
            }
            let secs = c.get(j) == Some(&' ') && c.get(j + 1) == Some(&'s') && !c.get(j + 2).is_some_and(|x| x.is_alphanumeric());
            if secs {
                out.push('N');
            } else {
                out.extend(&c[i..j]);
            }
            i = j;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

struct Ctx {
    dir: String,
    root: String,
}

impl Ctx {
    fn mask(&self, text: &str) -> String {
        let escaped = serde_json::to_string(&self.dir).unwrap();
        text.replace(&escaped[1..escaped.len() - 1], "<dir>").replace(&self.dir, "<dir>")
    }
    fn masked(&self, v: &Value) -> Value {
        serde_json::from_str(&self.mask(&v.to_string())).unwrap()
    }
    fn real(&self, rel: &str) -> String {
        let mut p = std::path::PathBuf::from(&self.dir);
        for part in rel.split('/') {
            p.push(part);
        }
        p.to_string_lossy().into_owned()
    }
    fn tree(&self, at: &str, rel: &str, out: &mut Vec<Value>) {
        let Ok(entries) = std::fs::read_dir(at) else { return };
        let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        for name in names {
            let p = format!("{at}{}{name}", std::path::MAIN_SEPARATOR);
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if std::fs::metadata(&p).unwrap().is_dir() {
                out.push(json!({ "path": r }));
                self.tree(&p, &r, out);
            } else {
                let data = std::fs::read(&p).unwrap();
                out.push(if name == "installed.json" {
                    json!({ "path": r, "text": self.mask(&String::from_utf8_lossy(&data)) })
                } else {
                    json!({ "path": r, "size": data.len(), "sha256": sha(&data) })
                });
            }
        }
    }
}

fn err_value(ctx: &Ctx, err: GamesError) -> Value {
    json!({ "error": ctx.mask(&err.js_string()), "cancelled": err.is_cancelled(), "gamesError": err.is_games_error() })
}

fn ok<T: serde::Serialize>(ctx: &Ctx, v: T) -> Value {
    json!({ "answer": ctx.masked(&serde_json::to_value(v).unwrap()) })
}

const UNDEFINED: &str = "<undefined>";

async fn call(ctx: &Ctx, games: &Games, method: &str, args: &[Value]) -> Value {
    let s = |i: usize| args[i].as_str().unwrap().to_owned();
    let done = |r: Result<Value, GamesError>| match r {
        Ok(v) => v,
        Err(e) => err_value(ctx, e),
    };
    match method {
        "installed" => ok(ctx, games.installed().await),
        "state" => {
            let refresh = args.first().and_then(|a| a.get("refresh")).and_then(Value::as_bool).unwrap_or(false);
            done(games.state(refresh).await.map(|v| ok(ctx, v)))
        }
        "busy" => ok(ctx, games.busy(args.first().and_then(Value::as_str))),
        "install" => done(games.install(&s(0)).await.map(|v| ok(ctx, v))),
        "installRelease" => done(games.install_release(&s(0), &s(1), args.get(2).cloned()).await.map(|v| ok(ctx, v))),
        "removeRelease" => done(games.remove_release(&s(0), &s(1)).await.map(|()| json!({ "answer": UNDEFINED }))),
        "remove" => done(games.remove(&s(0)).await.map(|()| json!({ "answer": UNDEFINED }))),
        "releases" => done(games.releases(args.first().and_then(Value::as_str)).await.map(|v| ok(ctx, v))),
        "onDisk" => done(games.on_disk().await.map(|v| ok(ctx, v))),
        "newestRelease" => ok(ctx, games.newest_release(&s(0)).await),
        "fetchSaves" => done(games.fetch_saves().await.map(|()| json!({ "answer": UNDEFINED }))),
        "adoptOwnCopies" => done(games.adopt_own_copies().await.map(|()| json!({ "answer": UNDEFINED }))),
        "cancel" => {
            games.cancel();
            json!({ "answer": UNDEFINED })
        }
        other => panic!("no method {other}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn games_scenarios_as_recorded() {
    let g = golden("games.json.gz");
    let blobs = Arc::new(blobs_of(g["blobs"].as_object().unwrap()));
    let tmp = TempDir::new("games-golden-");
    let ctx = Ctx { dir: tmp.root(), root: tmp.path("games") };
    let shared: Arc<Mutex<Shared>> = Arc::default();
    shared.lock().unwrap().free = Some(100.0 * 1024f64.powi(3));
    let catalog_url = g["catalogUrl"].as_str().unwrap().to_owned();
    let served: HashMap<String, String> = g["served"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect();
    let cell: Arc<OnceLock<Games>> = Arc::default();
    let fetch = Arc::new(StandIn { blobs: blobs.clone(), served, catalog_url: catalog_url.clone(), shared: shared.clone(), games: cell.clone() });
    let root = ctx.root.clone();
    let mut options = GamesOptions::new(move || root.clone(), catalog_url);
    options.fetch = Some(fetch);
    let now = g["now"].as_f64().unwrap();
    options.now = Some(Arc::new(move || now));
    let sh = shared.clone();
    options.free_bytes = Some(Arc::new(move |_folder: String| -> BoxFuture<'static, Option<f64>> {
        let free = sh.lock().unwrap().free;
        Box::pin(async move { free })
    }));
    let sh = shared.clone();
    options.log = Some(Arc::new(move |line: String| sh.lock().unwrap().log.push(line)));
    let sh = shared.clone();
    options.on_change = Some(Arc::new(move |state| sh.lock().unwrap().events.push(serde_json::to_value(state).unwrap())));
    let sh = shared.clone();
    options.on_installed = Some(Arc::new(move |list, removed| {
        let mut v = json!({ "games": list });
        if let Some(r) = removed {
            v["removed"] = json!(r);
        }
        sh.lock().unwrap().told.push(v);
        Box::pin(async { Ok(()) })
    }));
    let sh = shared.clone();
    options.own_copy = Some(Arc::new(move |game| {
        let copy = sh.lock().unwrap().own.get(&game.id).cloned();
        Box::pin(async move { Ok(copy) })
    }));
    let sh = shared.clone();
    options.player_cards = Some(Arc::new(move |game| {
        let cards = sh.lock().unwrap().player_cards.get(&game.id).cloned().unwrap_or_default();
        Box::pin(async move { Ok(cards) })
    }));
    let games = Games::new(options);
    let _ = cell.set(games.clone());

    let mut diffs = Diffs::default();
    let steps = g["steps"].as_array().unwrap();
    for (i, step) in steps.iter().enumerate() {
        let op = step["op"].as_str().unwrap();
        let mut result = Value::Null;
        match op {
            "serve" => shared.lock().unwrap().catalog = step["catalog"].as_str().map(str::to_owned),
            "call" => result = call(&ctx, &games, step["method"].as_str().unwrap(), step["args"].as_array().unwrap()).await,
            "parallel" => {
                let calls = step["calls"].as_array().unwrap();
                let futures = calls.iter().map(|c| call(&ctx, &games, c["method"].as_str().unwrap(), c["args"].as_array().unwrap()));
                result = Value::Array(futures::future::join_all(futures).await);
            }
            "write" => {
                let p = ctx.real(step["path"].as_str().unwrap());
                std::fs::create_dir_all(std::path::Path::new(&p).parent().unwrap()).unwrap();
                let data = match step.get("blob").and_then(Value::as_str) {
                    Some(b) => blobs[b].clone(),
                    None => step["text"].as_str().unwrap().as_bytes().to_vec(),
                };
                std::fs::write(&p, data).unwrap();
            }
            "mkdir" => std::fs::create_dir_all(ctx.real(step["path"].as_str().unwrap())).unwrap(),
            "rm" => {
                let p = ctx.real(step["path"].as_str().unwrap());
                let _ = std::fs::remove_dir_all(&p).or_else(|_| std::fs::remove_file(&p));
            }
            "cancelOn" => shared.lock().unwrap().cancel_on = step["url"].as_str().map(str::to_owned),
            "free" => shared.lock().unwrap().free = step["bytes"].as_f64(),
            "ownCopy" => {
                shared.lock().unwrap().own = step["copies"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(id, c)| (id.clone(), OwnFiles { launcher_path: c["launcherPath"].as_str().map(|p| ctx.real(p)), sd_path: ctx.real(c["sdPath"].as_str().unwrap()) }))
                    .collect();
            }
            "playerCards" => {
                shared.lock().unwrap().player_cards = step["cards"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(id, l)| (id.clone(), l.as_array().unwrap().iter().map(|p| ctx.real(p.as_str().unwrap())).collect()))
                    .collect();
            }
            other => panic!("no op {other}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        let (events, told, log, mut requests) = {
            let mut s = shared.lock().unwrap();
            (std::mem::take(&mut s.events), std::mem::take(&mut s.told), std::mem::take(&mut s.log), std::mem::take(&mut s.requests))
        };
        requests.sort_by_key(|r| json!([r["url"], r["headers"]]).to_string());
        let mut tree = Vec::new();
        ctx.tree(&ctx.dir, "", &mut tree);
        let name = format!("step {i} {op} {} {}", step.get("method").and_then(Value::as_str).unwrap_or(""), step.get("args").map(Value::to_string).unwrap_or_default());
        let check = |diffs: &mut Diffs, what: &str, got: Value, key: &str| diffs.check(&name, what, &norm(got).to_string(), &norm(step[key].clone()).to_string());
        check(&mut diffs, "result", result, "result");
        // A state sent takes the job and error as they are when its disk reads end, while the
        // download goes on: which progress a state shows is timing, in the recording too. The
        // number of states sent and the rest of each are checked,
        // the queue too (which installs wait is not timing: an id waits from its call until the one
        // before it has sent its last state).
        // So is the entry of a game this step installs: its installed.json read before or after it is
        // written.
        let calls: Vec<&Value> = if op == "parallel" { step["calls"].as_array().unwrap().iter().collect() } else { vec![step] };
        let moving: Vec<&str> = calls.iter().filter(|c| c["method"].as_str().is_some_and(|m| m.starts_with("install"))).filter_map(|c| c["args"][0].as_str()).collect();
        let settled = |v: Value| -> Value {
            Value::Array(
                v.as_array()
                    .unwrap()
                    .iter()
                    .map(|e| {
                        let mut e = e.clone();
                        for key in ["job", "error"] {
                            e.as_object_mut().unwrap().shift_remove(key);
                        }
                        for entry in e["games"].as_array_mut().unwrap() {
                            if entry["game"]["id"].as_str().is_some_and(|id| moving.contains(&id)) {
                                for key in ["status", "installedRelease", "missing"] {
                                    entry.as_object_mut().unwrap().shift_remove(key);
                                }
                            }
                        }
                        e
                    })
                    .collect(),
            )
        };
        let got_events = ctx.masked(&Value::Array(events));
        // The last one is sent once the call is done with: it is whole.
        let last = |v: &Value| v.as_array().unwrap().last().cloned().unwrap_or(Value::Null);
        diffs.check(&name, "last event", &norm(last(&got_events)).to_string(), &norm(last(&step["events"])).to_string());
        diffs.check(&name, "events", &norm(settled(got_events)).to_string(), &norm(settled(step["events"].clone())).to_string());
        check(&mut diffs, "told", ctx.masked(&Value::Array(told)), "told");
        // How many seconds a step took ("download 0 s") is timing too: with the tests run side by side (cargo-nextest),
        // a loaded machine takes a second where the recording took none.
        let got_log = json!(log.iter().map(|l| seconds_masked(&ctx.mask(l))).collect::<Vec<_>>());
        let want_log = json!(step["log"].as_array().map(|a| a.iter().map(|l| seconds_masked(l.as_str().unwrap_or(""))).collect::<Vec<_>>()));
        diffs.check(&name, "log", &norm(got_log).to_string(), &norm(want_log).to_string());
        check(&mut diffs, "requests", ctx.masked(&Value::Array(requests)), "requests");
        check(&mut diffs, "tree", Value::Array(tree), "tree");
    }
    diffs.finish(steps.len());
}
