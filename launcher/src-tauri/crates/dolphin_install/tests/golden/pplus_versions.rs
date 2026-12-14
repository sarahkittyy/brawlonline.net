//! pplus_versions.json (made by pplus_versions.golden.ts): PPlusVersions against the same raw
//! local server, hosting the same index, manifests and blobs, with the clock fixed, must send the
//! same requests and leave the same files, with the same answers, errors, log lines and progress
//! calls; findProjectPlusCard must find the same cards.

use crate::support::{join, TempDir};
use crate::{base64, golden, whole_numbers};
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, pattern};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::pplus_versions::*;
use ppo_dolphin_install::sd_card::{sha256, PluginBinary, SdInstallResult};
use ppo_dolphin_install::{clock, InstallError, InstallResult};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

type Requests = Arc<Mutex<Vec<Vec<String>>>>;

/// The blobs a download is to fetch, in its order: each is answered once the one before it was,
/// 600 ms after it (the script's `turn`).
#[derive(Default)]
struct Sequence {
    blobs: Vec<String>,
    answered: usize,
    last: Option<Instant>,
}

#[derive(Clone)]
struct Server {
    served: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    requests: Requests,
    sequence: Arc<Mutex<Sequence>>,
}

impl Server {
    fn turn(&self, target: &str) {
        let Some(at) = self.sequence.lock().unwrap().blobs.iter().position(|b| b == target) else {
            return;
        };
        while self.sequence.lock().unwrap().answered != at {
            std::thread::sleep(Duration::from_millis(5));
        }
        let last = self.sequence.lock().unwrap().last;
        if let (true, Some(last)) = (at > 0, last) {
            let due = last + Duration::from_millis(600);
            let now = Instant::now();
            if due > now {
                std::thread::sleep(due - now);
            }
        }
        let mut s = self.sequence.lock().unwrap();
        s.answered += 1;
        s.last = Some(Instant::now());
    }

    /// The script's server, on the first free port from 18765.
    fn start(&self) -> u16 {
        let listener = (18765u16..).find_map(|port| TcpListener::bind(("127.0.0.1", port)).ok()).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = self.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let server = server.clone();
                std::thread::spawn(move || {
                    let mut got = Vec::new();
                    let mut buf = [0u8; 4096];
                    let end = loop {
                        let Ok(n) = stream.read(&mut buf) else { return };
                        if n == 0 {
                            return;
                        }
                        got.extend_from_slice(&buf[..n]);
                        if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                            break end;
                        }
                    };
                    let lines: Vec<String> = String::from_utf8_lossy(&got[..end]).split("\r\n").map(str::to_owned).collect();
                    server.requests.lock().unwrap().push(lines.clone());
                    let path = lines[0].split(' ').nth(1).unwrap_or("");
                    let target = path.strip_prefix("/pplus/").unwrap_or(path).to_owned();
                    let body = server.served.lock().unwrap().get(&target).cloned();
                    server.turn(&target);
                    let answer = match body {
                        None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                        Some(body) => {
                            [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes(), body].concat()
                        }
                    };
                    let _ = stream.write_all(&answer);
                    let _ = stream.shutdown(std::net::Shutdown::Write);
                    std::thread::sleep(Duration::from_millis(50));
                });
            }
        });
        port
    }
}

struct Ctx {
    root: TempDir,
    port: u16,
}

impl Ctx {
    fn masked(&self, text: &str) -> String {
        let escaped = serde_json::to_string(&self.root.str()).unwrap();
        text.replace(&self.root.str(), "<root>").replace(&escaped[1..escaped.len() - 1], "<root>").replace(&self.port.to_string(), "<port>")
    }

    fn tree(&self, dir: &str) -> Value {
        if !std::path::Path::new(dir).exists() {
            return Value::Null;
        }
        let mut out = Vec::new();
        self.walk(dir, "", &mut out);
        Value::Array(out)
    }

    fn walk(&self, at: &str, rel: &str, out: &mut Vec<Value>) {
        let mut names: Vec<String> = std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort_by(|a, b| ppo_common::js::compare(a, b));
        for name in names {
            let p = join(&[at, &name]);
            let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            if std::fs::metadata(&p).unwrap().is_dir() {
                out.push(json!({ "path": r, "kind": "dir" }));
                self.walk(&p, &r, out);
            } else {
                let data = std::fs::read(&p).unwrap();
                out.push(if name.ends_with(".json") {
                    json!({ "path": r, "kind": "file", "text": self.masked(&String::from_utf8_lossy(&data)) })
                } else {
                    json!({ "path": r, "kind": "file", "size": data.len(), "sha256": sha256(&data) })
                });
            }
        }
    }

    fn error(&self, err: &InstallError) -> Value {
        let (class, code) = match &err.kind {
            ErrorKind::PPlusVersion(code) => ("PPlusVersionError", Some(code.as_str().to_owned())),
            ErrorKind::Type => ("TypeError", err.code.clone()),
            _ => ("Error", err.code.clone()),
        };
        json!({ "class": class, "message": self.masked(&err.message), "code": code })
    }
}

/// The requests with the headers as a set (names in lower case: Node's fetch and ppo-common's
/// NodeFetch send the same headers in another order and case, PORT_NOTES.md), then sorted.
fn requests_as_sets(mut step: Value) -> Value {
    if let Some(requests) = step.get_mut("requests").and_then(Value::as_array_mut) {
        for request in requests.iter_mut() {
            let lines = request.as_array_mut().unwrap();
            for line in lines.iter_mut().skip(1) {
                let text = line.as_str().unwrap();
                let lowered = match text.split_once(": ") {
                    Some((name, value)) => format!("{}: {value}", name.to_ascii_lowercase()),
                    None => text.to_owned(),
                };
                *line = json!(lowered);
            }
            lines[1..].sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        }
        requests.sort_by_key(|r| r.as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_owned()).collect::<Vec<_>>().join("\n"));
    }
    step
}

fn manifest_json(m: &ReleaseManifest) -> Value {
    json!({
        "release": m.release,
        "probe": { "path": m.probe.path, "sha256": m.probe.sha256 },
        "files": m.files.iter().map(|f| json!({ "path": f.path, "sha256": f.sha256, "size": f.size })).collect::<Vec<_>>(),
    })
}

fn plan_json(p: &Plan) -> Value {
    json!({
        "write": p.write.iter().map(|f| json!({ "path": f.path, "sha256": f.sha256, "size": f.size })).collect::<Vec<_>>(),
        "remove": p.remove,
        "target": p.target.release,
    })
}

fn sd_json(r: &SdInstallResult) -> Value {
    json!({ "image": r.image, "manifest": r.manifest, "action": r.action.as_str() })
}

fn set_mtime(file: &str, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let f = std::fs::File::options().write(true).open(file).unwrap();
    f.set_times(std::fs::FileTimes::new().set_accessed(time).set_modified(time)).unwrap();
}

type Files = Vec<(&'static str, Vec<u8>)>;

fn card(file: &str, files: &Files, source_time: u64) {
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    make_empty_fat32_image(file, Default::default()).unwrap();
    for (sd_path, data) in files {
        let mut vol = clock::open_writable(file).unwrap();
        vol.write_file(sd_path, data).unwrap();
        vol.flush().unwrap();
        vol.close().unwrap();
    }
    set_mtime(file, source_time);
}

struct Run {
    c: Ctx,
    server: Server,
    logs: Arc<Mutex<Vec<String>>>,
    steps: Vec<Value>,
}

impl Run {
    fn make(&self, root: &str, base: &str) -> PPlusVersions {
        let logs = self.logs.clone();
        PPlusVersions::new(PPlusVersionsOptions {
            base_url: Some(base.to_owned()),
            log: Some(Arc::new(move |m| logs.lock().unwrap().push(m))),
            ..PPlusVersionsOptions::new(self.c.root.join(&[root]), "v3.2.1")
        })
    }

    /// The script's `sameRoot`: a state's cardBytes as if the card's manifest.json had <root> in
    /// it, not the scratch folder.
    fn same_root(&self, v: Value, root: Option<&str>) -> Value {
        match v {
            Value::Array(a) => Value::Array(a.into_iter().map(|x| self.same_root(x, root)).collect()),
            Value::Object(o) => {
                let mut o: Map<String, Value> = o.into_iter().map(|(k, x)| (k, self.same_root(x, root))).collect();
                if let (Some(root), Some(true), Some(bytes)) = (root, o.get("cardReady").and_then(Value::as_bool), o.get("cardBytes").and_then(Value::as_f64)) {
                    let release = o["release"].as_str().unwrap().to_owned();
                    let text = std::fs::read_to_string(self.c.root.join(&[root, "cards", &release, "manifest.json"])).unwrap();
                    o.insert("cardBytes".into(), json!(bytes + self.c.masked(&text).len() as f64 - text.len() as f64));
                }
                Value::Object(o)
            }
            other => other,
        }
    }

    async fn step<F, Fut>(&mut self, name: &str, root: Option<&str>, f: F)
    where
        F: FnOnce(Arc<Mutex<Vec<Value>>>) -> Fut,
        Fut: Future<Output = InstallResult<Value>>,
    {
        self.logs.lock().unwrap().clear();
        self.server.requests.lock().unwrap().clear();
        let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
        let result = f(progress.clone()).await;
        let mut s = Map::new();
        s.insert("name".into(), json!(name));
        match result {
            Ok(v) => {
                let v = serde_json::from_str(&self.c.masked(&v.to_string())).unwrap();
                s.insert("result".into(), self.same_root(v, root));
            }
            Err(err) => {
                s.insert("error".into(), self.c.error(&err));
            }
        }
        s.insert("logs".into(), json!(self.logs.lock().unwrap().iter().map(|l| self.c.masked(l)).collect::<Vec<_>>()));
        s.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
        let reqs: Vec<Vec<String>> = self.server.requests.lock().unwrap().iter().map(|r| r.iter().map(|l| self.c.masked(l)).collect()).collect();
        s.insert("requests".into(), json!(reqs));
        s.insert("tree".into(), root.map_or(Value::Null, |root| self.c.tree(&self.c.root.join(&[root]))));
        self.steps.push(Value::Object(s));
    }

}

/// The script's `expect320`: the blobs of v3.2.0 that `root` does not have, in order.
fn expect320(sequence: &Mutex<Sequence>, root: &str, blob_order: &[String], want: &HashSet<String>) {
    let blobs = blob_order
        .iter()
        .filter(|k| want.contains(*k) && !std::path::Path::new(&join(&[root, "blobs", &k[6..k.len() - 5]])).exists())
        .cloned()
        .collect();
    *sequence.lock().unwrap() = Sequence { blobs, answered: 0, last: None };
}

fn state_json(s: &PPlusVersionState) -> Value {
    serde_json::to_value(s).unwrap()
}

fn states_json(s: &[PPlusVersionState]) -> Value {
    Value::Array(s.iter().map(state_json).collect())
}

#[tokio::test]
async fn pplus_versions_match_the_typescript() {
    let _globals = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let expected = golden("pplus_versions.json");
    let want = expected["steps"].as_array().unwrap();
    clock::fix_for_tests(Some(expected["clock"].as_i64().unwrap()));
    let source_time = expected["sourceTime"].as_u64().unwrap();

    let decode = |v: &Value| -> HashMap<String, Vec<u8>> {
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), base64(v.as_str().unwrap()))).collect()
    };
    let hosted = decode(&want[0]["hosted"]);
    let variants = decode(&want[0]["variants"]);
    let blob_order: Vec<String> = want[0]["blobOrder"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_owned()).collect();
    let m320: Value = serde_json::from_slice(&hosted["releases/v3.2.0.json"]).unwrap();
    let want320: HashSet<String> =
        m320["files"].as_array().unwrap().iter().map(|f| format!("blobs/{}.zlib", f["sha256"].as_str().unwrap())).collect();

    let server = Server { served: Arc::new(Mutex::new(hosted.clone())), requests: Arc::default(), sequence: Arc::default() };
    let port = server.start();
    let mut run = Run { c: Ctx { root: TempDir::new("pplus-versions-"), port }, server, logs: Arc::default(), steps: vec![want[0].clone()] };
    let base = format!("http://127.0.0.1:{port}/pplus");
    let served = run.server.served.clone();
    let serve = |name: &str, body: Option<&Vec<u8>>| {
        let mut served = served.lock().unwrap();
        match body {
            Some(body) => served.insert(name.to_owned(), body.clone()),
            None => served.remove(name),
        };
    };

    let v321: Files = vec![
        ("/Project+/NETPLAY.GCT", b"codeset 3.2.1, longer".to_vec()),
        ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(2900, 2)),
        ("/DO NOT USE THIS BUILD ON WII.txt", b"added in 3.2.1".to_vec()),
        ("/Project+/pf/sound/same.brstm", pattern(2000, 4)),
        ("/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)),
        ("/Project+/pf/stage/melee/STGBATTLEFIELD.PAC", pattern(4000, 6)),
        ("/Project+/pf/menu2/sc_selcharacter.pac", pattern(3500, 7)),
    ];
    let v320: Files = vec![
        ("/Project+/NETPLAY.GCT", b"codeset 3.2.0".to_vec()),
        ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(3000, 1)),
        ("/Project+/pf/plugins/Physics.rel", b"physics".to_vec()),
        ("/Project+/pf/plugins/Physics2.rel", b"physics".to_vec()),
        ("/Project+/pf/sound/same.brstm", pattern(2000, 4)),
        ("/Project+/pf/sound/strm/2.00 a.m..brstm", pattern(1000, 5)),
        ("/project+/pf/stage/melee/stgbattlefield.pac", pattern(4100, 8)),
        ("/Project+/pf/menu2/sc_selcharacter.pac", pattern(3600, 9)),
        ("/Project+/pf/info/Ünï côdé.txt", pattern(700, 10)),
    ];
    let v315: Files = vec![
        ("/Project+/NETPLAY.GCT", b"codeset 3.1.5".to_vec()),
        ("/Project+/pf/fighter/knuckles/FitKnuckles09.pac", pattern(3000, 1)),
        ("/Project+/pf/sound/same.brstm", pattern(2000, 4)),
        ("/Project+/pf/old.rel", pattern(800, 11)),
    ];
    let cards = run.c.root.join(&["cards"]);
    let user_card = join(&[&cards, "User", "Wii", "sd.raw"]);
    let mut users = v321.clone();
    users.push(("/Project+/pf/fighter/mario/FitMario00.pac", pattern(5000, 3)));
    card(&user_card, &users, source_time);
    let old_card = join(&[&cards, "old.raw"]);
    card(&old_card, &v320, source_time);
    let older_card = join(&[&cards, "older.raw"]);
    card(&older_card, &v315, source_time);
    let not_card = join(&[&cards, "not a card.raw"]);
    std::fs::write(&not_card, "not FAT").unwrap();
    let plugin = PluginBinary { data: b"plugin bytes".to_vec(), sha256: sha256(b"plugin bytes"), source: "golden".to_owned() };
    let progress_fn = |progress: &Arc<Mutex<Vec<Value>>>| -> Arc<dyn Fn(f64, f64) + Send + Sync> {
        let progress = progress.clone();
        Arc::new(move |c, t| progress.lock().unwrap().push(json!([c, t])))
    };

    let a = &run.make("a", &base);
    let (user_card, plugin) = (&user_card, &plugin);
    run.step("index", Some("a"), |_| async { Ok(a.index(false).await.map_or(Value::Null, |i| i.value.clone())) }).await;
    run.step("state before anything", Some("a"), |_| async { Ok(state_json(&a.state("v3.2.0").await)) }).await;
    run.step("index, cached", Some("a"), |_| async { Ok(a.index(false).await.map_or(Value::Null, |i| i.value.clone())) }).await;
    for (name, release) in
        [("manifest", "v3.2.0"), ("manifest: unknown", "v9.9.9"), ("manifest: damaged", "v3.0.0"), ("manifest: not readable", "v2.9.9")]
    {
        run.step(name, Some("a"), |_| async { a.manifest(release).await.map(|m| manifest_json(&m)) }).await;
    }
    for (name, release) in [("plan", "v3.2.0"), ("plan: older", "v3.1.5"), ("plan: unknown", "v9.9.9")] {
        run.step(name, Some("a"), |_| async { a.plan(release).await.map(|p| plan_json(&p)) }).await;
    }
    run.step("card before the files", Some("a"), |_| async {
        a.card("v3.2.0", user_card, plugin, CardOptions::default()).await.map(|r| sd_json(&r))
    })
    .await;
    expect320(&run.server.sequence, &run.c.root.join(&["a"]), &blob_order, &want320);
    run.step("download", Some("a"), |p| async move { a.download("v3.2.0", Some(progress_fn(&p)), None).await.map(|n| json!(n)) }).await;
    run.step("download again", Some("a"), |p| async move { a.download("v3.2.0", Some(progress_fn(&p)), None).await.map(|n| json!(n)) })
        .await;
    run.step("download: unknown", Some("a"), |_| async { a.download("v9.9.9", None, None).await.map(|n| json!(n)) }).await;
    run.step("states", Some("a"), |_| async { Ok(states_json(&a.states().await)) }).await;
    run.step("card", Some("a"), |p| async move {
        let mut on_progress = move |c: u64, t: u64| -> InstallResult<()> {
            p.lock().unwrap().push(json!([c, t]));
            Ok(())
        };
        let opts = CardOptions { on_progress: Some(Box::new(&mut on_progress)), ..CardOptions::default() };
        a.card("v3.2.0", user_card, plugin, opts).await.map(|r| sd_json(&r))
    })
    .await;
    for (name, source) in [("card again", user_card), ("card from a card on another release", &old_card), ("card from what is not a card", &not_card)] {
        run.step(name, Some("a"), |_| async { a.card("v3.2.0", source, plugin, CardOptions::default()).await.map(|r| sd_json(&r)) }).await;
    }
    run.step("noteKept twice", Some("a"), |_| async {
        a.note_kept("v3.2.0", &KeptNote { reason: KeptReason::Replay, at: "2026-12-03T10:00:00.000Z".into(), to: None }).await?;
        a.note_kept("v3.2.0", &KeptNote { reason: KeptReason::Download, at: "2026-12-04T10:00:00.000Z".into(), to: None }).await?;
        Ok(state_json(&a.state("v3.2.0").await))
    })
    .await;
    let none_card = join(&[&cards, "none.raw"]);
    for (name, source) in [("importFromCard", &older_card), ("importFromCard again", &older_card), ("importFromCard: no card", &none_card)] {
        run.step(name, Some("a"), |_| async { a.import_from_card("v3.1.5", source).await.map(|r| serde_json::to_value(r).unwrap()) }).await;
    }
    run.step("states with files", Some("a"), |_| async { Ok(states_json(&a.states().await)) }).await;
    run.step("remove", Some("a"), |_| async {
        a.remove("v3.2.0").await?;
        Ok(state_json(&a.state("v3.2.0").await))
    })
    .await;
    let mut paths: Vec<String> = v320.iter().map(|(p, _)| (*p).to_owned()).collect();
    paths.push("/Project+/pf/none.pac".into());
    paths.push("/Project+".into());
    run.step("keepReplacedFiles", Some("a"), |_| async {
        let kept = a.keep_replaced_files(&old_card, &paths, Some(("v3.2.0", "v3.2.1"))).await?;
        Ok(json!({ "kept": kept, "state": state_json(&a.state("v3.2.0").await) }))
    })
    .await;
    run.step("keepReplacedFiles: not a card", Some("a"), |_| async {
        a.keep_replaced_files(&not_card, &["/Project+/NETPLAY.GCT".to_owned()], Some(("v3.2.0", "v3.2.1"))).await.map(|n| json!(n))
    })
    .await;
    run.step("keepReplacedFiles: nothing new, no update", Some("a"), |_| async {
        a.keep_replaced_files(&old_card, &["/Project+/old.rel".to_owned()], None).await.map(|n| json!(n))
    })
    .await;
    run.step("storeBlob", Some("a"), |_| async {
        Ok(json!([
            a.store_blob(b"a blob", None).await?,
            a.store_blob(b"a blob", None).await?,
            a.store_blob(b"another", Some(&"0".repeat(64))).await?,
        ]))
    })
    .await;
    let last_blob = blob_order.iter().filter(|k| want320.contains(*k)).next_back().unwrap().clone();
    let (sequence, a_root) = (run.server.sequence.clone(), run.c.root.join(&["a"]));
    run.step("download: a damaged blob", Some("a"), |_| async {
        a.remove("v3.2.0").await?;
        serve(&last_blob, Some(&variants["blob damaged"]));
        expect320(&sequence, &a_root, &blob_order, &want320);
        a.download("v3.2.0", None, None).await.map(|n| json!(n))
    })
    .await;
    serve(&last_blob, Some(&hosted[&last_blob]));
    serve("index.json", Some(&variants["index other"]));
    run.step("index refreshed: not one it reads", Some("a"), |_| async { Ok(a.index(true).await.map_or(Value::Null, |i| json!(i.newest))) }).await;
    serve("index.json", Some(&hosted["index.json"]));
    let offline = run.make("a", "http://127.0.0.1:1/pplus");
    run.step("offline: plan from disk", Some("a"), |_| async { offline.plan("v3.2.0").await.map(|p| plan_json(&p)) }).await;
    run.step("offline: download", Some("a"), |_| async { offline.download("v3.2.0", None, None).await.map(|n| json!(n)) }).await;
    run.step("offline: remove", Some("a"), |_| async {
        offline.remove("v3.1.5").await?;
        Ok(states_json(&offline.states().await))
    })
    .await;

    serve("index.json", None);
    let c = run.make("c", &base);
    run.step("index: not found", Some("c"), |_| async { Ok(c.index(false).await.map_or(Value::Null, |i| i.value.clone())) }).await;
    run.step("manifest: no index", Some("c"), |_| async { c.manifest("v3.2.0").await.map(|m| manifest_json(&m)) }).await;
    run.step("states: no index", Some("c"), |_| async { Ok(states_json(&c.states().await)) }).await;
    run.step("remove: no index", Some("c"), |_| async { c.remove("v3.2.0").await.map(|_| Value::Null) }).await;
    serve("index.json", Some(&variants["index broken"]));
    let d = run.make("d", &base);
    run.step("index: not JSON", Some("d"), |_| async { Ok(d.index(false).await.map_or(Value::Null, |i| i.value.clone())) }).await;
    serve("index.json", Some(&variants["index other"]));
    let e = run.make("e", &base);
    run.step("index: not one it reads", Some("e"), |_| async { Ok(e.index(false).await.map_or(Value::Null, |i| i.value.clone())) }).await;
    serve("index.json", Some(&hosted["index.json"]));
    run.step("index: back", Some("e"), |_| async { Ok(e.index(true).await.map_or(Value::Null, |i| json!(i.newest))) }).await;
    std::fs::create_dir_all(run.c.root.join(&["e", "cards", "v3.0.1"])).unwrap();
    std::fs::create_dir_all(run.c.root.join(&["e", "cards", "not a release"])).unwrap();
    run.step("manifest of the current release", Some("e"), |_| async { e.manifest("v3.2.1").await.map(|m| manifest_json(&m)) }).await;
    run.step("states: cards on disk", Some("e"), |_| async { Ok(states_json(&e.states().await)) }).await;

    // findProjectPlusCard.
    let f = run.c.root.join(&["find"]);
    let put = |p: &str| {
        let file = join(&[&f, p]);
        std::fs::create_dir_all(std::path::Path::new(&file).parent().unwrap()).unwrap();
        std::fs::write(&file, "card").unwrap();
    };
    for p in [
        "zip/Project+ v3.2.0 Netplay/User/Wii/sd.raw",
        "direct/SD.RAW",
        "upper/x/USER/WII/sd.raw",
        "deep/1/2/3/4/sd.raw",
        "hidden/.git/sd.raw",
        "wiifirst/Wii/sd.raw",
        "wiifirst/sd.raw",
        "emptywii/Wii/other.raw",
        "emptywii/b/sd.raw",
    ] {
        put(p);
    }
    std::fs::create_dir_all(join(&[&f, "wiidir/Wii/sd.raw"])).unwrap();
    for p in ["zip", "direct", "upper", "deep", "hidden", "wiifirst", "emptywii", "wiidir", "zip/Project+ v3.2.0 Netplay/User/Wii/sd.raw", "none"] {
        let at = join(&[&f, p]);
        run.step(&format!("findProjectPlusCard {p}"), None, |_| async { Ok(json!(find_project_plus_card(&at).await)) }).await;
    }
    clock::fix_for_tests(None);

    for (i, w) in want.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
        let got = run.steps.get(i).cloned().map(|s| requests_as_sets(whole_numbers(s)));
        assert_eq!(got, Some(requests_as_sets(whole_numbers(w.clone()))), "step {}", w["name"]);
    }
    assert_eq!(run.steps.len(), want.len());
}
