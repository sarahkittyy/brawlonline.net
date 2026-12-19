//! project_punch.json.gz, recorded reference data: `parseRelease` of 45 GitHub answers (every field
//! wrong in turn), `cardPathOf` of 27 names, `patchBootToTraining` and `addMenuPadCodes` of 23
//! codesets, MENU_PAD_CODES; and 118 steps through the endpoints with stand-ins for GitHub and the
//! Dolphin manager, on P+'s cards made by `make_empty_fat32_image` and the FAT writer: every channel;
//! GitHub answering 404, HTML, nothing, no release, an error, a BOM; a fresh card, a reinstall, an
//! update keeping what the game wrote, Play (with EmissaryRecomp's fallback, failing, closed),
//! installs refused while it plays, 19 zips (damaged in every way, duplicates, index names, too many
//! or too large files, stored), a wrong sha256 or size, the download failing or cancelled, a new P+
//! release, P+'s card missing or with codesets it cannot change, a move of the netplay folder, the
//! tag in test mode and where it does not apply. Each step must give the recorded answers as the
//! bridge sends them, states sent, calls, requests, log lines, folder and files on the card.
//!
//! Left out: progress reaches the page at most every 150 ms of the computer's clock, so each kind of
//! state sent is checked without its `job`, and the last state whole (times are "<time>"); the bytes
//! of P+'s card images (the FAT writers put the clock in the entries: their files are compared).

use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_ipc::{Events, IpcError, RecordedEvents, Registry};
use ppo_project_punch::project_punch::{add_menu_pad_codes, card_path_of, menu_pad_codes_bytes, parse_release, patch_boot_to_training, PROJECT_PUNCH_API};
use ppo_project_punch::setup::{setup, PunchDolphin, PunchHandle, PunchSetup};
use ppo_project_punch::PpResult;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

const DL: &str = "https://github.com/WispSSBM/ProjectPunch/releases/download/";

fn golden() -> Value {
    use std::io::Read;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/project_punch.json.gz");
    let mut text = String::new();
    flate2::read::GzDecoder::new(&std::fs::read(file).unwrap()[..]).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

fn b64(s: &str) -> Vec<u8> {
    ppo_ipc::js::base64_decode(s).unwrap()
}

#[derive(Default)]
struct Diffs(Vec<String>);

impl Diffs {
    fn check(&mut self, case: &str, got: &Value, want: &Value) {
        let (g, w) = (norm(got.clone()).to_string(), norm(want.clone()).to_string());
        // The golden file was recorded on Windows: an answer that holds a path
        // with Windows' separator after a masked folder (`<dir>\\x`) is Windows' answer, not this
        // system's. On macOS and Linux such a check is let through when it differs, and printed
        // (packaging/linux/README.md).
        if g != w && cfg!(not(windows)) && w.contains(">\\\\") {
            eprintln!("not compared on this system (Windows' answer): {case}");
            return;
        }
        if g != w {
            let at = g.chars().zip(w.chars()).take_while(|(a, b)| a == b).count().saturating_sub(200);
            let cut = |s: &str| s.chars().skip(at).take(1200).collect::<String>();
            self.0.push(format!("{case} (from char {at})\n   got: {}\n  want: {}", cut(&g), cut(&w)));
        }
    }
    fn finish(self, total: usize) {
        if !self.0.is_empty() {
            panic!("{} of {total} checks differ:\n{}", self.0.len(), self.0.iter().take(25).cloned().collect::<Vec<_>>().join("\n"));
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

#[test]
fn the_helpers_answer_as_project_punch_ts_does() {
    let g = golden();
    let mut diffs = Diffs::default();
    let mut n = 0;
    for case in g["parsed"].as_array().unwrap() {
        n += 1;
        let json_text = case["json"].as_str();
        // (JSON.stringify(undefined) is undefined: the case of a release that is not there.)
        let v: Value = json_text.map(|t| serde_json::from_str(t).unwrap()).unwrap_or(Value::Null);
        let got = match parse_release(&v) {
            Ok(r) => json!({ "json": case["json"], "release": r }),
            Err(e) => json!({ "json": case["json"], "error": e.js_string() }),
        };
        diffs.check(&format!("parseRelease {}", case["json"]), &got, case);
    }
    for case in g["paths"].as_array().unwrap() {
        n += 1;
        let name = case["name"].as_str().unwrap();
        diffs.check(&format!("cardPathOf {name:?}"), &json!({ "name": name, "path": card_path_of(name) }), case);
    }
    for case in g["codesets"].as_array().unwrap() {
        n += 1;
        let data = b64(case["data"].as_str().unwrap());
        let training = patch_boot_to_training(&data).map(|t| json!({ "size": t.len(), "sha256": sha(&t) }));
        let codes = add_menu_pad_codes(&data).map(|c| json!({ "size": c.len(), "sha256": sha(&c), "same": c == data }));
        let got = json!({ "name": case["name"], "data": case["data"], "training": training, "codes": codes });
        diffs.check(&format!("codeset {}", case["name"]), &got, case);
    }
    let hex: String = menu_pad_codes_bytes().iter().map(|b| format!("{b:02x}")).collect();
    diffs.check("MENU_PAD_CODES", &json!(hex), &g["menuPadCodes"]);
    diffs.finish(n + 1);
}

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        let p = self.0.take();
        Box::pin(async move { Ok(p) })
    }
}

fn answer(status: u16, body: impl Into<Vec<u8>>) -> FetchResponse {
    FetchResponse { status, status_text: String::new(), headers: vec![], body: Some(Box::new(Bytes(Some(body.into())))) }
}

#[derive(Default)]
struct Shared {
    github: String,
    tag: String,
    zip: String,
    digest: Option<String>,
    size: Option<f64>,
    download: String,
    cancel_on_download: bool,
    netplay: String,
    source: String,
    pplus: String,
    launch: String,
    on_closed: Option<Box<dyn FnOnce() + Send>>,
    requests: Vec<Value>,
    calls: Vec<Value>,
}

type State = Arc<Mutex<Shared>>;

struct GitHub {
    zips: HashMap<String, Vec<u8>>,
    shared: State,
    handle: Arc<OnceLock<Mutex<PunchHandle>>>,
}

impl Transport for GitHub {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let (github, tag, zip, digest, size, download, cancel) = {
                let mut s = self.shared.lock().unwrap();
                s.requests.push(json!({ "url": url, "headers": headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>() }));
                (s.github.clone(), s.tag.clone(), self.zips[&s.zip].clone(), s.digest.clone(), s.size, s.download.clone(), s.cancel_on_download)
            };
            let name = format!("ProjectPunch-{}.zip", tag.strip_prefix('v').unwrap_or(&tag));
            if url.starts_with(PROJECT_PUNCH_API) {
                return match github.as_str() {
                    "throws" => Err(JsError::error("getaddrinfo ENOTFOUND api.github.com")),
                    "404" => Ok(answer(404, "{}")),
                    "text" => Ok(answer(200, "<html>rate limited</html>")),
                    "empty" => Ok(answer(200, "")),
                    "not found" => Ok(answer(200, json!({ "message": "Not Found" }).to_string())),
                    _ => {
                        let body = json!({ "tag_name": tag, "assets": [{
                            "name": name,
                            "size": size.map(|s| json!(s)).unwrap_or_else(|| json!(zip.len())),
                            "digest": digest.unwrap_or_else(|| format!("sha256:{}", sha(&zip))),
                            "browser_download_url": format!("{DL}{tag}/{name}"),
                        }] })
                        .to_string();
                        Ok(answer(200, if github == "bom" { format!("\u{feff}{body}") } else { body }))
                    }
                };
            }
            if url == format!("{DL}{tag}/{name}") {
                if cancel {
                    self.shared.lock().unwrap().cancel_on_download = false;
                    let handle = self.handle.get().unwrap().lock().unwrap().clone();
                    handle.project_punch().cancel();
                }
                return match download.as_str() {
                    "throws" => Err(JsError::error("socket hang up")),
                    "500" => Ok(answer(500, "no")),
                    _ => Ok(answer(200, zip)),
                };
            }
            Ok(answer(404, ""))
        })
    }
}

struct Dolphin(State);

impl PunchDolphin for Dolphin {
    fn netplay_folder(&self) -> String {
        self.0.lock().unwrap().netplay.clone()
    }
    fn plain_sd_card_image(&self) -> String {
        self.0.lock().unwrap().source.clone()
    }
    fn pplus_release_version(&self) -> String {
        self.0.lock().unwrap().pplus.clone()
    }
    fn remove_card_with_emissary_links(&self, card: String, remove: Box<dyn FnOnce() -> futures::future::BoxFuture<'static, PpResult<()>> + Send>) -> futures::future::BoxFuture<'static, Result<(), IpcError>> {
        self.0.lock().unwrap().calls.push(json!(["removeCardWithEmissaryLinks", card]));
        Box::pin(async move { remove().await.map_err(|e| IpcError::named(e.name.clone(), e.message.clone())) })
    }
    fn launch_project_punch(&self, card: String, on_closed: Box<dyn FnOnce() + Send>) -> futures::future::BoxFuture<'static, Result<Value, IpcError>> {
        let mut s = self.0.lock().unwrap();
        s.calls.push(json!(["launchProjectPunch", card]));
        s.on_closed = Some(on_closed);
        let launch = s.launch.clone();
        Box::pin(async move {
            match launch.as_str() {
                "throws" => Err(IpcError::new("Dolphin could not start")),
                "fallback" => Ok(json!({ "emissaryFallback": { "reason": "missing" } })),
                _ => Ok(json!({})),
            }
        })
    }
}

/// "<dir>" for the folder, "<time>" for an ISO time.
fn told(dir: &str, v: &Value) -> Value {
    let escaped = serde_json::to_string(dir).unwrap();
    let text = v.to_string().replace(&escaped[1..escaped.len() - 1], "<dir>");
    let b = text.as_bytes();
    let digits = |s: &[u8]| s.iter().all(u8::is_ascii_digit);
    let mut out = String::new();
    let mut i = 0;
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

fn tree(at: &str, rel: &str, out: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(at) else { return };
    let mut names: Vec<String> = entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort_by(|a, b| ppo_common::js::compare(a, b));
    for name in names {
        let p = format!("{at}{}{name}", std::path::MAIN_SEPARATOR);
        let r = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
        let Ok(meta) = std::fs::metadata(&p) else { continue };
        if meta.is_dir() {
            out.push(json!({ "path": r }));
            tree(&p, &r, out);
        } else if name == "manifest.json" {
            out.push(json!({ "path": r, "text": std::fs::read_to_string(&p).unwrap() }));
        } else {
            out.push(json!({ "path": r, "size": meta.len() }));
        }
    }
}

fn card_of(image: &str) -> Value {
    if !std::path::Path::new(image).exists() {
        return Value::Null;
    }
    let mut fat = FatImage::open(image).unwrap();
    let mut files = Vec::new();
    fn walk(fat: &mut FatImage, at: &str, files: &mut Vec<Value>) {
        for e in fat.readdir(at).unwrap() {
            if e.name == "." || e.name == ".." {
                continue;
            }
            let p = format!("{}/{}", if at == "/" { "" } else { at }, e.name);
            if e.is_directory {
                files.push(json!({ "path": p }));
                walk(fat, &p, files);
            } else {
                let data = fat.read_file(&p).unwrap();
                files.push(json!({ "path": p, "size": data.len(), "sha256": sha(&data) }));
            }
        }
    }
    walk(&mut fat, "/", &mut files);
    fat.close().unwrap();
    Value::Array(files)
}

fn make_card(files: &[(String, Vec<u8>)], file: &str) -> String {
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(file);
    make_empty_fat32_image(file, EmptyFat32 { clusters: 70000, ..EmptyFat32::default() }).unwrap();
    let mut vol = Fat32Volume::open_with(file, true).unwrap();
    for (p, d) in files {
        vol.write_file(p, d).unwrap();
    }
    vol.close().unwrap();
    sha(&std::fs::read(file).unwrap())
}

/// A state without its job: progress reaches the page at most every 150 ms of the computer's clock.
fn kinds(dir: &str, events: &Value) -> Value {
    let mut kinds: Vec<String> = told(dir, events)
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let mut e = e.clone();
            e[1].as_object_mut().unwrap().shift_remove("job");
            norm(e).to_string()
        })
        .collect();
    kinds.sort();
    kinds.dedup();
    json!(kinds)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_endpoints_answer_as_setup_ts_does() {
    let captured = ppo_core::log::capture();
    let g = golden();
    let tmp = std::env::temp_dir().join(format!("project-punch-golden-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    struct Gone(std::path::PathBuf);
    impl Drop for Gone {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _gone = Gone(tmp.clone());
    let dir = tmp.to_string_lossy().into_owned();
    let real = |rel: &str| format!("{dir}{}{}", std::path::MAIN_SEPARATOR, rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    let zips: HashMap<String, Vec<u8>> = g["zips"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), b64(v.as_str().unwrap()))).collect();
    let shared: State = Arc::new(Mutex::new(Shared {
        github: "ok".into(),
        tag: "v1.3.0".into(),
        zip: "v1".into(),
        download: "ok".into(),
        netplay: real("netplay"),
        source: real("pplus/sd.raw"),
        pplus: "v3.2.1".into(),
        launch: "ok".into(),
        ..Shared::default()
    }));
    let cell: Arc<OnceLock<Mutex<PunchHandle>>> = Arc::default();
    let github = Arc::new(GitHub { zips, shared: shared.clone(), handle: cell.clone() });
    let dolphin = Arc::new(Dolphin(shared.clone()));
    let recorded = RecordedEvents::new();
    let mut registry = Registry::new();
    let mut diffs = Diffs::default();
    let steps = g["steps"].as_array().unwrap();

    for (i, step) in steps.iter().enumerate() {
        let op = step["op"].as_str().unwrap();
        let mut output = Value::Null;
        match op {
            "invoke" => {
                let channel = step["channel"].as_str().unwrap();
                let payload = step.get("payload").cloned().unwrap_or_else(|| json!({}));
                output = match registry.invoke(channel, payload).unwrap().await {
                    Ok(v) => v,
                    Err(e) => json!({ "error": e.js_string() }),
                };
            }
            "closed" => {
                let closed = shared.lock().unwrap().on_closed.take();
                if let Some(f) = closed {
                    f();
                }
            }
            "card" => {
                let name = step["name"].as_str().unwrap();
                let card = &g["cards"][name];
                let files: Vec<(String, Vec<u8>)> = card["files"].as_array().unwrap().iter().map(|f| (f[0].as_str().unwrap().to_owned(), b64(f[1].as_str().unwrap()))).collect();
                // (Not its bytes: the FAT writers put the computer's clock in the entries.)
                make_card(&files, &real(step["at"].as_str().unwrap()));
            }
            "set" => {
                let mut s = shared.lock().unwrap();
                let text = |k: &str| step.get(k).and_then(Value::as_str).map(str::to_owned);
                if let Some(v) = text("github") {
                    s.github = v;
                }
                if let Some(v) = text("download") {
                    s.download = v;
                }
                if let Some(r) = step.get("release") {
                    s.tag = r["tag"].as_str().unwrap().to_owned();
                    s.zip = r["zip"].as_str().unwrap().to_owned();
                    s.digest = r.get("digest").and_then(Value::as_str).map(str::to_owned);
                    s.size = r.get("size").and_then(Value::as_f64);
                }
                if let Some(v) = step.get("cancelOnDownload").and_then(Value::as_bool) {
                    s.cancel_on_download = v;
                }
                if let Some(v) = text("netplay") {
                    s.netplay = real(&v);
                }
                if let Some(v) = text("source") {
                    s.source = real(&v);
                }
                if let Some(v) = text("pplus") {
                    s.pplus = v;
                }
                if let Some(v) = text("launch") {
                    s.launch = v;
                }
            }
            "write" => {
                let mut vol = Fat32Volume::open_with(real(step["image"].as_str().unwrap()), true).unwrap();
                vol.write_file(step["path"].as_str().unwrap(), &b64(step["data"].as_str().unwrap())).unwrap();
                vol.close().unwrap();
            }
            "rm" => {
                let _ = std::fs::remove_dir_all(real(step["path"].as_str().unwrap()));
            }
            "setup" => {
                let env: HashMap<String, String> = step["env"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect();
                registry = Registry::new();
                let handle = setup(
                    &mut registry,
                    Events::new(recorded.clone()),
                    PunchSetup {
                        dolphin: dolphin.clone(),
                        env: Arc::new(move |k| env.get(k).cloned()),
                        is_packaged: step["isPackaged"].as_bool().unwrap(),
                        fetch: Some(github.clone()),
                        other_pplus_build: None,
                    },
                );
                match cell.get() {
                    Some(m) => *m.lock().unwrap() = handle,
                    None => {
                        let _ = cell.set(Mutex::new(handle));
                    }
                }
                let mut channels = registry.channels();
                let mut theirs: Vec<String> = step["output"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
                channels.sort();
                theirs.sort();
                output = step["output"].clone();
                diffs.check(&format!("step {i}: channels"), &json!(channels), &json!(theirs));
            }
            other => panic!("no op {other}"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let (calls, requests, netplay) = {
            let mut s = shared.lock().unwrap();
            (std::mem::take(&mut s.calls), std::mem::take(&mut s.requests), s.netplay.clone())
        };
        let events: Vec<Value> = recorded.take().into_iter().map(|(c, p)| json!([c, p])).collect();
        let log: Vec<String> = captured.take().iter().map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text)).collect();
        let mut files = Vec::new();
        tree(&format!("{netplay}{}project-punch", std::path::MAIN_SEPARATOR), "", &mut files);
        let card = card_of(&format!("{netplay}{S}project-punch{S}sd.raw", S = std::path::MAIN_SEPARATOR));

        let mut case = step.as_object().unwrap().clone();
        for key in ["output", "events", "calls", "requests", "log", "tree", "card", "data"] {
            case.remove(key);
        }
        let name = format!("step {i} {}", Value::Object(case));
        // (Requests are compared by URL and headers.)
        let theirs_requests: Vec<Value> = step["requests"].as_array().unwrap().iter().map(|r| json!({ "url": r["url"], "headers": r["headers"] })).collect();
        let events = Value::Array(events);
        let last = |v: &Value| v.as_array().unwrap().last().cloned().unwrap_or(Value::Null);
        diffs.check(&format!("{name}: output"), &told(&dir, &output), &step["output"]);
        diffs.check(&format!("{name}: last event"), &told(&dir, &last(&events)), &last(&step["events"]));
        diffs.check(&format!("{name}: events"), &kinds(&dir, &events), &kinds("<none>", &step["events"]));
        diffs.check(&format!("{name}: calls"), &told(&dir, &Value::Array(calls)), &step["calls"]);
        diffs.check(&format!("{name}: requests"), &told(&dir, &Value::Array(requests)), &json!(theirs_requests));
        diffs.check(&format!("{name}: log"), &told(&dir, &json!(log)), &step["log"]);
        // (The recording keeps an empty download folder where a zip could not be opened; the
        // launcher closes such a zip and the folder goes.)
        let theirs_tree: Vec<Value> = {
            let list = step["tree"].as_array().unwrap();
            list.iter().filter(|e| !(e["path"] == "download" && !list.iter().any(|f| f["path"].as_str().is_some_and(|p| p.starts_with("download/"))))).cloned().collect()
        };
        diffs.check(&format!("{name}: folder"), &told(&dir, &Value::Array(files)), &json!(theirs_tree));
        diffs.check(&format!("{name}: card"), &card, &step["card"]);
    }
    diffs.finish(steps.len());
}
