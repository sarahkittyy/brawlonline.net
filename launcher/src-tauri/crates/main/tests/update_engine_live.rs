//! The update engine against what electron-updater 6.8.9 did in an earlier launcher build
//! (golden/update_engine_live.json, recorded on Windows): the same raw server on
//! 127.0.0.1 answers the same routes, and the Rust engine must send the same requests, emit the
//! same events, write the same log lines, leave the same files in its cache folder (update-info.json
//! byte for byte) and start the installer (examples/installer_stand_in.rs, never a real one) as
//! the recording did. What cannot be the same is handled below where it is compared (README.md,
//! "Tests"): the number of throttled progress events, stack frames and the
//! temporary file a cancelled download leaves. The requests are compared as they arrived, line by
//! line (names in their case and order).
// (Windows' only: on macOS and Linux nothing here runs.)
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

use futures::FutureExt;
use ppo_main::app_updater::{EngineConfig, UpdateEngine, UpdaterLog};
use ppo_main::update_engine::install::{self, InstallOps};
use ppo_main::update_engine::js_value::{json_stringify, JsValue};
use ppo_main::update_engine::rules::{CodedError, DownloadProgress};
use ppo_main::update_engine::{AutoUpdater, EngineApp, EngineEnv, EngineListener};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn golden() -> Value {
    serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/update_engine_live.json")).unwrap()).unwrap()
}

// ---------------------------------------------------------------------------------------------
// The raw server (the script's `net.createServer`).

#[derive(Clone, Default)]
struct Route {
    status: u16,
    reason: Option<&'static str>,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    chunked: bool,
    trickle: Option<usize>,
    every: u64,
    stall_after: Option<usize>,
}

fn route(status: u16, headers: &[(&'static str, &str)], body: &[u8]) -> Route {
    Route { status, headers: headers.iter().map(|(k, v)| (*k, v.to_string())).collect(), body: body.to_vec(), ..Route::default() }
}

#[derive(Clone)]
struct Server {
    port: u16,
    routes: Arc<Mutex<HashMap<String, Route>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Server { port: listener.local_addr().unwrap().port(), routes: Arc::default(), requests: Arc::default() };
        let s = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let s = s.clone();
                std::thread::spawn(move || s.serve(stream));
            }
        });
        server
    }

    fn serve(&self, mut socket: TcpStream) {
        let mut buffer: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 65536];
        loop {
            let n = match socket.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            buffer.extend_from_slice(&chunk[..n]);
            while let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                let head: String = buffer[..end].iter().map(|&b| b as char).collect();
                buffer.drain(..end + 4);
                self.requests.lock().unwrap().push(head.clone());
                let target = head.split("\r\n").next().unwrap().split(' ').nth(1).unwrap_or("").to_string();
                let path = target.split('?').next().unwrap().to_string();
                let found = self.routes.lock().unwrap().get(&path).cloned();
                let r = found.unwrap_or_else(|| route(404, &[("Content-Type", "text/plain")], b"no such file"));
                if !answer(&mut socket, &r) {
                    // A stalled answer: nothing more until the client goes.
                    while matches!(socket.read(&mut chunk), Ok(n) if n > 0) {}
                    return;
                }
            }
        }
    }
}

/// The script's `answer`; false when the answer stalls.
fn answer(socket: &mut TcpStream, r: &Route) -> bool {
    let status = if r.status == 0 { 200 } else { r.status };
    let reason = r.reason.unwrap_or(match status {
        200 => "OK",
        302 => "Found",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    });
    let mut head = format!("HTTP/1.1 {status} {reason}\r\n");
    for (k, v) in &r.headers {
        head += &format!("{k}: {v}\r\n");
    }
    if r.chunked {
        head += "Transfer-Encoding: chunked\r\n\r\n";
        let _ = socket.write_all(head.as_bytes());
        let _ = socket.write_all(format!("{:x}\r\n", r.body.len()).as_bytes());
        let _ = socket.write_all(&r.body);
        let _ = socket.write_all(b"\r\n0\r\n\r\n");
        return true;
    }
    if !r.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
        head += &format!("Content-Length: {}\r\n", r.body.len());
    }
    head += "\r\n";
    if let Some(pieces) = r.trickle {
        let _ = socket.write_all(head.as_bytes());
        let piece = r.body.len().div_ceil(pieces);
        let mut i = 0;
        loop {
            if r.stall_after.is_some_and(|s| i >= s) {
                return false;
            }
            let end = ((i + 1) * piece).min(r.body.len());
            if socket.write_all(&r.body[i * piece..end]).is_err() {
                return true;
            }
            i += 1;
            if i * piece >= r.body.len() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(r.every));
        }
    }
    let mut all = head.into_bytes();
    all.extend_from_slice(&r.body);
    let _ = socket.write_all(&all);
    true
}

// ---------------------------------------------------------------------------------------------
// What each scenario serves (the script's SCENARIOS); the feeds' texts are the golden's own.

fn payload(name: &str, stand_in: &str) -> Vec<u8> {
    if name == "stand-in" {
        return std::fs::read(stand_in).unwrap();
    }
    format!("installer {name} ").repeat(if name == "big" { 40000 } else { 200 }).into_bytes()
}

fn b64(bytes: &[u8]) -> String {
    ppo_main::update_engine::http::base64_engine::encode(bytes)
}

fn fill(text: &str, payload: &[u8]) -> String {
    use sha2::Digest;
    let s512 = sha2::Sha512::digest(payload);
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    text.replace("{sha512}", &b64(&s512))
        .replace("{sha512hex}", &hex(&s512))
        .replace("{sha256}", &hex(&sha2::Sha256::digest(payload)))
        .replace("{size}", &payload.len().to_string())
}

fn feed(version: &str, extra: &str) -> String {
    let file = format!("Brawl-Online-Setup-{version}.exe");
    format!("version: {version}\nfiles:\n  - url: {file}\n    sha512: {{sha512}}\n    size: {{size}}\n{extra}path: {file}\nsha512: {{sha512}}\nreleaseDate: '2026-12-01T10:00:00.000Z'\n")
}

#[derive(Default, Clone)]
struct Download {
    at: &'static str,
    redirect_to: Option<&'static str>,
    route: Option<Route>,
    chunked: bool,
    trickle: Option<usize>,
    every: u64,
    stall_after: Option<usize>,
}

#[derive(Default, Clone)]
struct Scenario {
    name: &'static str,
    payload: &'static str,
    feed_route: Option<Route>,
    feed_text: Option<String>,
    moved: bool,
    download: Option<Download>,
    same_updater_as: Option<&'static str>,
    cache_of: Option<&'static str>,
    base_query: &'static str,
    refused: bool,
    notify: bool,
    cancel_after_ms: Option<u64>,
}

fn at(file: &'static str) -> Option<Download> {
    Some(Download { at: file, ..Download::default() })
}

/// The scenario of this name (its feed text from the golden).
fn scenario(name: &'static str) -> Scenario {
    let s = Scenario { name, payload: "default", ..Scenario::default() };
    let setup = "Brawl-Online-Setup-0.2.41.exe";
    let yaml = [("Content-Type", "text/html")];
    match name {
        "update" | "not-newer" | "older" | "staging-out" | "min-os-above" | "bad-version" | "number-version" | "sha-mismatch" | "download-404" | "no-checksum"
        | "no-files" | "web-installer" | "notify-none" | "id-file" | "staging-in" | "staging-nan" | "min-os-bad" | "path-legacy" | "admin" | "sha512-hex"
        | "sha2-only" => Scenario {
            download: match name {
                "update" | "staging-in" | "staging-nan" | "min-os-bad" | "sha-mismatch" | "path-legacy" | "admin" | "sha512-hex" | "sha2-only" => at(setup),
                _ => None,
            },
            ..s
        },
        "again" => Scenario { same_updater_as: Some("update"), download: at(setup), ..s },
        "cached" => Scenario { cache_of: Some("update"), download: at(setup), ..s },
        "cached-other-sha" => Scenario { cache_of: Some("update"), payload: "other", download: at(setup), ..s },
        "prerelease-newer" => Scenario { download: at("Brawl-Online-Setup-0.2.41-beta.1.exe"), ..s },
        "feed-404" => Scenario { feed_route: Some(route(404, &yaml, b"<h1>Not here</h1>")), ..s },
        "feed-500" => Scenario { feed_route: Some(route(500, &[("Content-Type", "text/plain")], b"it broke")), ..s },
        "feed-500-json" => {
            Scenario { feed_route: Some(route(500, &[("Content-Type", "application/json")], br#"{"error":"it broke","token":"abc"}"#)), ..s }
        }
        "feed-503-empty" => Scenario { feed_route: Some(Route { status: 503, reason: Some("Service Unavailable"), ..Route::default() }), ..s },
        "feed-empty" => Scenario { feed_route: Some(route(200, &[], b"")), ..s },
        "refused" => Scenario { refused: true, ..s },
        "bad-yaml" => Scenario { feed_route: Some(route(200, &[], b"version: [0.2.41\nfiles: x\n")), ..s },
        "html" => Scenario { feed_route: Some(route(200, &yaml, b"<html><body>Maintenance</body></html>\n")), ..s },
        "redirect-feed" => {
            Scenario { feed_route: Some(route(302, &[("Location", "/moved/latest.yml")], b"")), moved: true, download: at(setup), ..s }
        }
        "redirect-download" => Scenario { download: Some(Download { at: setup, redirect_to: Some("/files/real.exe"), ..Download::default() }), ..s },
        "download-500" => Scenario { download: Some(Download { at: setup, route: Some(route(500, &[], b"no")), ..Download::default() }), ..s },
        "no-length" => Scenario { download: Some(Download { at: setup, chunked: true, ..Download::default() }), ..s },
        "url-encoded" => Scenario { download: at("Brawl%20Online%20Setup%200.2.41.exe"), ..s },
        "sub-folder" => Scenario { download: at("win/x64/Brawl-Online-Setup-0.2.41.exe"), ..s },
        "base-query" => Scenario { base_query: "?channel=beta", download: at(setup), ..s },
        "two-files" => Scenario { download: at("Brawl-Online-Setup-0.2.41-x64.exe"), ..s },
        "trickle" => Scenario { payload: "big", download: Some(Download { at: setup, trickle: Some(6), every: 450, ..Download::default() }), ..s },
        "cancel" => Scenario {
            payload: "big",
            download: Some(Download { at: setup, trickle: Some(10), every: 300, stall_after: Some(2), ..Download::default() }),
            cancel_after_ms: Some(1500),
            ..s
        },
        "notify" => Scenario { notify: true, download: at(setup), ..s },
        _ => panic!("no scenario {name}"),
    }
    .with_notify_none(name)
}

impl Scenario {
    fn with_notify_none(mut self, name: &str) -> Self {
        if name == "notify-none" {
            self.notify = true;
        }
        self
    }
}

fn set_routes(server: &Server, s: &Scenario, payload: &[u8], moved_feed: &str) {
    let base = format!("/s/{}", s.same_updater_as.unwrap_or(s.name));
    let mut routes = server.routes.lock().unwrap();
    routes.clear();
    server.requests.lock().unwrap().clear();
    let octet = [("Content-Type", "application/octet-stream")];
    if let Some(r) = &s.feed_route {
        routes.insert(format!("{base}/latest.yml"), r.clone());
    } else if let Some(text) = &s.feed_text {
        routes.insert(format!("{base}/latest.yml"), route(200, &[("Content-Type", "application/x-yaml")], text.as_bytes()));
    }
    if s.moved {
        routes.insert("/moved/latest.yml".into(), route(200, &[], moved_feed.as_bytes()));
        routes.insert("/moved/Brawl-Online-Setup-0.2.41.exe".into(), route(200, &octet, payload));
    }
    if let Some(d) = &s.download {
        let at = format!("{base}/{}", d.at);
        if let Some(to) = d.redirect_to {
            routes.insert(at, route(302, &[("Location", to)], b""));
            routes.insert(to.into(), route(200, &octet, payload));
        } else if let Some(r) = &d.route {
            routes.insert(at, r.clone());
        } else {
            let mut r = route(200, &octet, payload);
            r.chunked = d.chunked;
            r.trickle = d.trickle;
            r.every = d.every;
            r.stall_after = d.stall_after;
            routes.insert(at, r);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The engine's side: the log, the events and the app, recorded.

#[derive(Default)]
struct Record {
    logs: Mutex<Vec<(String, String)>>,
    events: Mutex<Vec<Value>>,
    quit_steps: Mutex<Vec<String>>,
    /// How many log lines and events there were when "before-quit-for-update" came.
    at_quit: Mutex<Option<(usize, usize)>>,
    notifications: Mutex<Vec<(String, String)>>,
    opened: Mutex<Vec<String>>,
    marks: Mutex<u32>,
}

fn is_install_line(m: &str) -> bool {
    ["Install", "Executing", "Cannot run installer", "isAdminRightsRequired"].iter().any(|p| m.starts_with(p))
}

fn logger(rec: &Arc<Record>) -> UpdaterLog {
    let at = |level: &'static str| {
        let rec = rec.clone();
        Arc::new(move |m: &str| {
            // app_updater.rs sends the install lines to warn; the golden's logger is electron-updater's own (info).
            let level = if level == "warn" && is_install_line(m) { "info" } else { level };
            rec.logs.lock().unwrap().push((level.to_string(), m.to_string()))
        }) as Arc<dyn Fn(&str) + Send + Sync>
    };
    UpdaterLog { debug: at("debug"), info: at("info"), warn: at("warn"), error: at("error") }
}

struct App(Arc<Record>);
impl EngineApp for App {
    fn before_quit_for_update(&self) {
        *self.0.at_quit.lock().unwrap() = Some((self.0.logs.lock().unwrap().len(), self.0.events.lock().unwrap().len()));
        self.0.quit_steps.lock().unwrap().push("before-quit-for-update".into());
    }
    fn quit(&self) {
        self.0.quit_steps.lock().unwrap().push("app.quit()".into());
    }
    fn show_notification(&self, title: &str, body: &str) {
        self.0.notifications.lock().unwrap().push((title.into(), body.into()));
    }
}

fn to_json(v: &JsValue) -> Value {
    serde_json::from_str(&json_stringify(v, "", &|_, _| None).unwrap()).unwrap()
}

fn error_json(e: &CodedError) -> Value {
    let mut o = json!({ "name": e.name, "message": e.message });
    if let Some(c) = &e.code {
        o["code"] = json!(c);
    }
    o
}

/// A number as JSON.stringify writes it.
fn num(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() < 9e15 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

struct Listener(Arc<Record>);
impl Listener {
    fn push(&self, v: Value) {
        self.0.events.lock().unwrap().push(v);
    }
}
impl EngineListener for Listener {
    fn checking_for_update(&self) {
        self.push(json!(["checking-for-update"]));
    }
    fn update_available(&self, info: &JsValue) {
        self.push(json!(["update-available", to_json(info)]));
    }
    fn update_not_available(&self, info: &JsValue) {
        self.push(json!(["update-not-available", to_json(info)]));
    }
    fn download_progress(&self, p: &DownloadProgress) {
        self.push(json!(["download-progress", { "total": num(p.total), "delta": num(p.delta), "transferred": num(p.transferred), "percent": num(p.percent), "bytesPerSecond": num(p.bytes_per_second) }]));
    }
    fn update_downloaded(&self, info: &JsValue) {
        self.push(json!(["update-downloaded", to_json(info)]));
    }
    fn update_cancelled(&self, info: &JsValue) {
        self.push(json!(["update-cancelled", to_json(info)]));
    }
    fn error(&self, e: &CodedError, message: &str) {
        self.push(json!(["error", { "error": error_json(e) }, message]));
    }
    fn appimage_filename_updated(&self, path: &str) {
        self.push(json!(["appimage-filename-updated", path]));
    }
}

/// The system's install steps, but shell.openPath recorded (it would open a missing file).
struct Ops(Arc<Record>);
impl InstallOps for Ops {
    fn spawn_detached(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        install::SystemOps.spawn_detached(cmd, args, env)
    }
    fn unlink_sync(&self, path: &str) -> Result<(), CodedError> {
        install::SystemOps.unlink_sync(path)
    }
    fn rename_sync(&self, from: &str, to: &str) -> Result<(), CodedError> {
        install::SystemOps.rename_sync(from, to)
    }
    fn exec_file_sync(&self, cmd: &str, args: &[String], env: Option<Vec<(String, String)>>) -> Result<(), CodedError> {
        install::SystemOps.exec_file_sync(cmd, args, env)
    }
    fn open_path(&self, path: &str) {
        self.0.opened.lock().unwrap().push(path.into());
    }
    fn env(&self) -> Vec<(String, String)> {
        install::SystemOps.env()
    }
}

fn random_bytes(n: usize) -> Vec<u8> {
    use std::sync::atomic::{AtomicU64, Ordering};
    // Any bytes: only the id's form is compared.
    static SEED: AtomicU64 = AtomicU64::new(0);
    let mut x = SEED.fetch_add(1, Ordering::SeqCst) ^ (std::process::id() as u64) << 20 ^ now_ms() as u64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as f64
}

fn new_updater(dir: &str, cache_root: &str, resources: &str, rec: &Arc<Record>, feed_url: String, auto_install_on_app_quit: bool) -> AutoUpdater {
    let env = EngineEnv {
        platform: "win32".into(),
        arch: "x64".into(),
        version: "0.2.40".into(),
        app_name: "Brawl Online".into(),
        // The recording ran unpackaged with forceDevUpdateConfig, as here.
        is_packaged: false,
        user_data: format!("{dir}\\userData"),
        base_cache_path: cache_root.into(),
        app_update_config_path: format!("{dir}\\dev-app-update.yml"),
        resources_path: resources.into(),
        // The golden machine's os.release() (it shows in min-os-above's log line).
        os_release: "10.0.22631".into(),
        accept_language: "en-US".into(),
        now: Arc::new(now_ms),
        random_bytes: Arc::new(random_bytes),
        log: logger(rec),
    };
    let updater = AutoUpdater::new(env, Arc::new(App(rec.clone())), Arc::new(Ops(rec.clone())), Some(Arc::new(|_, _| async { Ok(None) }.boxed())));
    updater.set_listener(Arc::new(Listener(rec.clone())));
    let marks = rec.clone();
    updater.set_install_hook(move || *marks.marks.lock().unwrap() += 1);
    updater.configure(EngineConfig {
        auto_install_on_app_quit,
        auto_download: true,
        disable_web_installer: true,
        disable_differential_download: true,
        feed_url,
        force_dev_update_config: true,
    });
    updater
}

// ---------------------------------------------------------------------------------------------
// The comparison.

struct Norm {
    dir: String,
    port: String,
    resources: Option<String>,
}

fn norm_text(text: &str, n: &Norm) -> String {
    let mut t = text.to_string();
    if let Some(r) = &n.resources {
        t = t.replace(r.as_str(), "<resources>");
    }
    t = t.split(&n.dir).collect::<Vec<_>>().join("<dir>");
    t = t.replace(&format!("127.0.0.1:{}", n.port), "127.0.0.1:<port>");
    let no_cache = regex::Regex::new(r"noCache=[0-9a-z]+").unwrap();
    t = no_cache.replace_all(&t, "noCache=<t>").into_owned();
    let lower = regex::Regex::new(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap();
    t = lower.replace_all(&t, "<uuid>").into_owned();
    let upper = regex::Regex::new(r"[0-9A-F]{8}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{4}-[0-9A-F]{12}").unwrap();
    t = upper.replace_all(&t, "<UUID>").into_owned();
    // The share of a staging id (each run makes its own id).
    let share = regex::Regex::new(r"percentage: 0\.[0-9]+").unwrap();
    t = share.replace_all(&t, "percentage: <share>").into_owned();
    // js-yaml's messages (with their snippets) are not compared, only that it fails; with the stack
    // of the YAMLException after it (frames, then ", rawData: ...").
    let yaml = regex::Regex::new(r"YAMLException: [\s\S]*$").unwrap();
    t = yaml.replace_all(&t, "YAMLException: <message>").into_owned();
    // Stack frames: V8's, which the Rust has none of.
    t.split('\n').filter(|l| !l.starts_with("    at ")).collect::<Vec<_>>().join("\n")
}

fn norm(v: &Value, n: &Norm) -> Value {
    match v {
        Value::String(s) => Value::String(norm_text(s, n)),
        Value::Array(a) => Value::Array(a.iter().map(|x| norm(x, n)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), norm(x, n))).collect()),
        x => x.clone(),
    }
}

/// A request's head as it arrived: its line and its header lines, names in their case and in their
/// order, values as sent.
fn request_shape(head: &str) -> Value {
    json!(head.split("\r\n").filter(|l| !l.is_empty()).collect::<Vec<_>>())
}

fn list_files(root: &str) -> Value {
    fn walk(root: &std::path::Path, d: &std::path::Path, out: &mut Vec<Value>) {
        let Ok(rd) = std::fs::read_dir(d) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                out.push(json!([format!("{rel}/"), null]));
                walk(root, &p, out);
            } else {
                out.push(json!([rel, std::fs::metadata(&p).map(|m| json!(m.len())).unwrap_or(json!("error"))]));
            }
        }
    }
    let mut out = Vec::new();
    walk(std::path::Path::new(root), std::path::Path::new(root), &mut out);
    Value::Array(out)
}

fn split_events(events: &[Value]) -> (Vec<Value>, Vec<Value>) {
    let (progress, other): (Vec<Value>, Vec<Value>) = events.iter().cloned().partition(|e| e[0] == "download-progress");
    (other, progress.into_iter().map(|e| e[1].clone()).collect())
}

fn logs_json(rec: &Record) -> Value {
    Value::Array(rec.logs.lock().unwrap().drain(..).map(|(l, m)| json!([l, m])).collect())
}

fn check_eq(differ: &mut Vec<String>, what: &str, mine: &Value, expected: &Value) {
    if !ppo_common::testing::same_json(mine, expected) {
        differ.push(format!("{what}:\n  rust:     {mine}\n  recorded: {expected}"));
    }
}

fn stand_in_path() -> String {
    // The profile's folder (target\<profile>) holds examples\. A test program is in its deps\ up to
    // Rust 1.98, and deeper since cargo's build-dir layout (CI's 1.100: build\<crate>\<hash>\out\).
    let exe = std::env::current_exe().unwrap();
    let path = |dir: &std::path::Path| dir.join("examples").join("installer_stand_in.exe");
    let found = exe.ancestors().skip(1).map(path).find(|p| p.exists());
    found.unwrap_or_else(|| path(exe.parent().unwrap().parent().unwrap())).to_string_lossy().into_owned()
}

/// The feed's check, the decision and the download: the 46 scenarios of the golden's "checks" run.
async fn the_checks(scratch: &str, differ: &mut Vec<String>) {
    let g = golden();
    let run = &g["runs"]["checks"];
    let golden_scenarios = run["scenarios"].as_array().unwrap();
    let server = Server::start();
    let refused_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let dir = format!("{scratch}\\checks");
    std::fs::create_dir_all(format!("{dir}\\userData")).unwrap();
    std::fs::write(format!("{dir}\\dev-app-update.yml"), "provider: generic\nurl: https://example.invalid/unused\nupdaterCacheDirName: brawl-online-launcher-updater\n").unwrap();
    let rec = Arc::new(Record::default());
    let mine_norm = Norm { dir: dir.clone(), port: server.port.to_string(), resources: None };
    let moved_feed = golden_scenarios.iter().find(|s| s["name"] == "update").unwrap()["feedText"].as_str().unwrap().to_string();
    let mut updaters: HashMap<&str, AutoUpdater> = HashMap::new();
    let mut id_files = 0;
    let mut updater_id = String::new();
    for gs in golden_scenarios {
        let name: &'static str = Box::leak(gs["name"].as_str().unwrap().to_string().into_boxed_str());
        let golden_norm = Norm { dir: "\u{0}".into(), port: gs["port"].to_string(), resources: None };
        let mut s = scenario(name);
        s.feed_text = gs["feedText"].as_str().map(String::from);
        if name == "id-file" {
            if id_files == 0 {
                updater_id = std::fs::read_to_string(format!("{dir}\\userData\\.updaterId")).unwrap();
                check_eq(differ, "the id file after the checks", &json!(norm_text(&updater_id, &mine_norm)), &json!(norm_text(run["updaterId"].as_str().unwrap(), &golden_norm)));
            }
            let content = match gs["idFileBefore"].as_str().unwrap() {
                "<upper>" => updater_id.to_uppercase(),
                "<id>\\n" => format!("{updater_id}\n"),
                other => other.to_string(),
            };
            std::fs::write(format!("{dir}\\userData\\.updaterId"), content).unwrap();
            id_files += 1;
        }
        let pay = payload(s.payload, "");
        set_routes(&server, &s, &pay, &moved_feed);
        let base = format!("/s/{}", s.same_updater_as.unwrap_or(name));
        let cache_root = format!("{dir}\\cache\\{}", s.cache_of.or(s.same_updater_as).unwrap_or(name));
        let updater = match s.same_updater_as.and_then(|n| updaters.get(n)) {
            Some(u) => u.clone(),
            None => {
                let port = if s.refused { refused_port } else { server.port };
                let u = new_updater(&dir, &cache_root, &dir, &rec, format!("http://127.0.0.1:{port}{base}{}", s.base_query), false);
                updaters.insert(name, u.clone());
                u
            }
        };

        let started = Instant::now();
        let mut out = serde_json::Map::new();
        if s.notify {
            match updater.check_for_updates_and_notify().await {
                Ok(Some(c)) => {
                    out.insert("check".into(), json!({ "isUpdateAvailable": c.is_update_available, "hasDownload": c.download.is_some() }));
                    if let Some(d) = c.download {
                        out.insert("downloadOk".into(), json!(d.promise.await.is_ok()));
                    }
                }
                Ok(None) => {
                    out.insert("check".into(), Value::Null);
                }
                Err(e) => {
                    out.insert("checkError".into(), json!({ "message": e.message }));
                }
            }
        } else {
            match updater.check().await {
                Ok(Some(c)) => {
                    out.insert(
                        "check".into(),
                        json!({ "isUpdateAvailable": c.is_update_available, "updateInfo": to_json(&c.update_info), "hasDownload": c.download.is_some(), "hasToken": c.token.is_some() }),
                    );
                    if let Some((_, download)) = c.download {
                        if let (Some(ms), Some(token)) = (s.cancel_after_ms, c.token.clone()) {
                            tokio::spawn(async move {
                                tokio::time::sleep(Duration::from_millis(ms)).await;
                                token.cancel();
                            });
                        }
                        match download.await {
                            Ok(files) => out.insert("download".into(), json!({ "files": files })),
                            Err(e) => out.insert("download".into(), json!({ "error": error_json(&e) })),
                        };
                    }
                }
                Ok(None) => {
                    out.insert("check".into(), Value::Null);
                }
                Err(e) => {
                    out.insert("checkError".into(), error_json(&e));
                }
            }
        }
        let over_three = started.elapsed() > Duration::from_secs(3);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let what = |k: &str| format!("{name}: {k}");

        // The answer of the check and of the download.
        let mine = norm(&Value::Object(out.clone()), &mine_norm);
        if s.notify {
            let gc = &gs["check"];
            check_eq(differ, &what("check"), &mine["check"], &json!({ "isUpdateAvailable": gc["isUpdateAvailable"], "hasDownload": gc["hasDownload"] }));
            if gs.get("download").is_some() {
                check_eq(differ, &what("download"), &mine["downloadOk"], &json!(gs["download"].get("files").is_some()));
            }
            let shown = rec.notifications.lock().unwrap().drain(..).count();
            check_eq(differ, &what("notifications"), &json!(shown), &json!(if gc["hasDownload"] == true { 1 } else { 0 }));
        } else {
            let mut gc = gs["check"].clone();
            if let Some(o) = gc.as_object_mut() {
                o.shift_remove("versionInfoSame");
            }
            check_eq(differ, &what("check"), mine.get("check").unwrap_or(&Value::Null), &norm(&gc, &golden_norm));
            check_eq(differ, &what("download"), mine.get("download").unwrap_or(&Value::Null), &norm(&gs["download"], &golden_norm));
            check_eq(differ, &what("check error"), mine.get("checkError").unwrap_or(&Value::Null), &norm(&gs["checkError"], &golden_norm));
        }
        check_eq(differ, &what("over three seconds"), &json!(over_three), &gs["overThreeSeconds"]);

        // The requests.
        let mine_requests: Vec<Value> = server.requests.lock().unwrap().iter().map(|r| request_shape(&norm_text(r, &mine_norm))).collect();
        let golden_requests: Vec<Value> = gs["requests"].as_array().unwrap().iter().map(|r| request_shape(&norm_text(r.as_str().unwrap(), &golden_norm))).collect();
        check_eq(differ, &what("requests"), &json!(mine_requests), &json!(golden_requests));

        // The events (the progress events apart: their number depends on the timing).
        let events: Vec<Value> = rec.events.lock().unwrap().drain(..).collect();
        let (mine_events, mine_progress) = split_events(&norm(&json!(events), &mine_norm).as_array().unwrap().clone());
        let (golden_events, golden_progress) = split_events(&norm(&gs["events"], &golden_norm).as_array().unwrap().clone());
        check_eq(differ, &what("events"), &json!(mine_events), &json!(golden_events));
        let shape = |p: &[Value]| json!({ "some": !p.is_empty(), "total": p.last().map(|x| x["total"].clone()), "last": p.last().map(|x| x["transferred"].clone()) });
        check_eq(differ, &what("progress"), &shape(&mine_progress), &shape(&golden_progress));
        if mine_progress.len().abs_diff(golden_progress.len()) > 1 {
            differ.push(format!("{name}: {} progress events against {}", mine_progress.len(), golden_progress.len()));
        }

        // The log.
        check_eq(differ, &what("log"), &norm(&logs_json(&rec), &mine_norm), &norm(&gs["logs"], &golden_norm));

        // The cache folder and update-info.json (a cancelled download's temporary file: the
        // recording's was deleted but still open when listed, delete pending; the engine's is gone).
        let cache = list_files(&cache_root);
        let golden_cache: Vec<Value> = gs["cache"].as_array().unwrap().iter().filter(|f| f[1] != "EPERM").cloned().collect();
        let golden_cache = json!(golden_cache);
        check_eq(differ, &what("cache"), &cache, &golden_cache);
        let info = std::fs::read(format!("{cache_root}\\brawl-online-launcher-updater\\pending\\update-info.json")).ok();
        let info = info.map(|b| b.iter().map(|&c| c as char).collect::<String>());
        check_eq(differ, &what("update-info.json"), &norm(&json!(info), &mine_norm), &norm(&gs["updateInfoJson"], &golden_norm));
        if name == "id-file" {
            let after = std::fs::read_to_string(format!("{dir}\\userData\\.updaterId")).unwrap();
            check_eq(differ, &what("id file"), &json!(norm_text(&after, &mine_norm)), &json!(norm_text(gs["idFileAfter"].as_str().unwrap(), &golden_norm)));
        }
    }
    for u in updaters.values() {
        let _ = u.close_connections().await;
    }
}

/// The install runs: the stand-in downloaded as the installer and started as the recording started it.
async fn an_install(scratch: &str, run_name: &str, differ: &mut Vec<String>) {
    let g = golden();
    let run = &g["runs"][if run_name == "elevate-present" { "elevate" } else { run_name }];
    let gs = &run["scenarios"][0];
    let server = Server::start();
    let dir = format!("{scratch}\\{run_name}");
    std::fs::create_dir_all(format!("{dir}\\userData")).unwrap();
    std::fs::write(format!("{dir}\\dev-app-update.yml"), "provider: generic\nurl: https://example.invalid/unused\nupdaterCacheDirName: brawl-online-launcher-updater\n").unwrap();
    let stand_in = stand_in_path();
    assert!(std::path::Path::new(&stand_in).exists(), "{stand_in}: cargo test builds the examples");
    // The recording could not move its resources folder: its elevate.exe was looked for in the
    // runtime's own resources, where there is none. "elevate-present" is the run with elevate.exe there.
    let resources = format!("{dir}\\resources");
    std::fs::create_dir_all(&resources).unwrap();
    if run_name == "elevate-present" {
        std::fs::copy(&stand_in, format!("{resources}\\elevate.exe")).unwrap();
    }
    let out_file = format!("{dir}\\started.jsonl");
    std::env::set_var("PPO_STAND_IN_OUT", &out_file);

    let pay = payload("stand-in", &stand_in);
    let admin = run_name.starts_with("elevate");
    let text = if admin {
        "version: 0.2.41\nfiles:\n  - url: Brawl-Online-Setup-0.2.41.exe\n    sha512: {sha512}\n    size: {size}\n    isAdminRightsRequired: true\n".to_string()
    } else {
        feed("0.2.41", "")
    };
    let s = Scenario { name: "install", payload: "stand-in", feed_text: Some(fill(&text, &pay)), download: at("Brawl-Online-Setup-0.2.41.exe"), ..Scenario::default() };
    set_routes(&server, &s, &pay, "");
    let rec = Arc::new(Record::default());
    let cache_root = format!("{dir}\\cache\\install");
    let updater = new_updater(&dir, &cache_root, &resources, &rec, format!("http://127.0.0.1:{}/s/install", server.port), run_name == "install-on-quit");
    let check = updater.check().await.unwrap().unwrap();
    let files = check.download.unwrap().1.await.unwrap();
    let recorded_resources = r"D:\code\pm_rollback\.claude\worktrees\tauri-launcher\launcher\node_modules\electron\dist\resources".to_string();
    let mine_norm = Norm { dir: dir.clone(), port: server.port.to_string(), resources: Some(resources.clone()) };
    let golden_norm = Norm { dir: "\u{0}".into(), port: gs["port"].to_string(), resources: Some(recorded_resources) };
    let what = |k: &str| format!("{run_name}: {k}");
    check_eq(differ, &what("download log"), &norm(&logs_json(&rec), &mine_norm), &norm(&gs["logs"], &golden_norm));
    rec.events.lock().unwrap().clear();

    if run_name == "enoent" {
        std::fs::remove_file(&files[0]).unwrap();
    }
    if run_name == "install-on-quit" {
        rec.quit_steps.lock().unwrap().push("app.quit()".into());
    } else {
        updater.quit_and_install(false, true);
    }
    // The app's quit (its "quit" event with exit code 0) once app.quit() is called.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !rec.quit_steps.lock().unwrap().iter().any(|s| s == "app.quit()") && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    updater.on_app_quit(0);

    let expected_steps: Vec<Value> = run["quitSteps"].as_array().unwrap().iter().filter(|s| *s == "before-quit-for-update" || *s == "app.quit()").cloned().collect();
    let mut expected_steps = expected_steps;
    if run_name != "install-on-quit" {
        expected_steps.push(json!("app.quit()"));
    }
    check_eq(differ, &what("quit steps"), &json!(*rec.quit_steps.lock().unwrap()), &json!(expected_steps));
    check_eq(differ, &what("marked as started"), &json!(*rec.marks.lock().unwrap()), &json!(1));

    // The installer's start.
    let expect_start = run_name != "enoent" && run_name != "elevate";
    let deadline = Instant::now() + Duration::from_secs(if expect_start { 20 } else { 2 });
    let mut started: Vec<Value> = Vec::new();
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
        started = std::fs::read_to_string(&out_file).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        if !started.is_empty() {
            tokio::time::sleep(Duration::from_millis(300)).await;
            break;
        }
    }
    // process.env (without Windows' hidden `=C:`-like names), as the recorded run's is.
    let own_env: HashMap<String, String> = ppo_common::node_spawn::process_env().into_iter().collect();
    let cwd = std::env::current_dir().unwrap().to_string_lossy().into_owned();
    let mine_started: Vec<Value> = started
        .iter()
        .map(|s| {
            let env = s["env"].as_object().unwrap();
            let mut added: Vec<(String, String)> = env
                .iter()
                .filter(|(k, v)| own_env.get(*k).map(String::as_str) != v.as_str() && *k != "PPO_STAND_IN_OUT")
                .map(|(k, v)| (k.clone(), norm_text(v.as_str().unwrap(), &mine_norm)))
                .collect();
            added.sort();
            let missing: Vec<&String> = own_env.keys().filter(|k| !env.contains_key(*k)).collect();
            json!({ "exe": norm_text(s["exe"].as_str().unwrap(), &mine_norm), "args": norm(&s["args"], &mine_norm), "cwdIsRunners": s["cwd"] == cwd.as_str(), "envAdded": added, "envMissing": missing })
        })
        .collect();
    let golden_started: Vec<Value> = if run_name == "elevate-present" {
        // Not in the golden (the recording's elevate.exe could not be put there): elevate.exe started with
        // the installer and its switches, as the elevate run's log line says.
        vec![json!({ "exe": "<resources>\\elevate.exe", "args": ["<dir>\\cache\\install\\brawl-online-launcher-updater\\pending\\Brawl-Online-Setup-0.2.41.exe", "--updated", "--force-run"], "cwdIsRunners": true, "envAdded": [["ORIGINAL_XDG_CURRENT_DESKTOP", "undefined"]], "envMissing": [] })]
    } else {
        run["started"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| {
                let mut s = norm(s, &golden_norm);
                // The runner set these two in the recorded process; this test's process is the runner here.
                let added: Vec<Value> = s["envAdded"].as_array().unwrap().iter().filter(|e| e[0] != "BRAWL_ONLINE_UPDATE_DIR" && e[0] != "LOCALAPPDATA").cloned().collect();
                s["envAdded"] = json!(added);
                s
            })
            .collect()
    };
    check_eq(differ, &what("started"), &json!(mine_started), &json!(golden_started));

    // An installer that does not start: its lines and "error" event come before the quit steps, as
    // recorded (the spawn's error is in the next tick, the quit in a setImmediate after it; 3 runs of
    // 3 for each case).
    if run_name == "elevate" || run_name == "enoent" {
        let at_quit = *rec.at_quit.lock().unwrap();
        let all = (rec.logs.lock().unwrap().len(), rec.events.lock().unwrap().len());
        check_eq(differ, &what("log lines and events before the quit"), &json!(at_quit), &json!(Some(all)));
    }

    // The install's log and events.
    let logs = norm(&logs_json(&rec), &mine_norm);
    let events = norm(&json!(*rec.events.lock().unwrap()), &mine_norm);
    if run_name == "elevate-present" {
        let elevate_logs: Vec<Value> = run["installLogs"].as_array().unwrap().iter().filter(|l| l[0] != "error").map(|l| norm(l, &golden_norm)).collect();
        check_eq(differ, &what("install log"), &logs, &json!(elevate_logs));
        check_eq(differ, &what("install events"), &events, &json!([]));
    } else {
        check_eq(differ, &what("install log"), &logs, &norm(&run["installLogs"], &golden_norm));
        check_eq(differ, &what("install events"), &events, &norm(&run["installEvents"], &golden_norm));
    }
    let opened = norm(&json!(*rec.opened.lock().unwrap()), &mine_norm);
    let expected_opened = if run_name == "enoent" { json!(["<dir>\\cache\\install\\brawl-online-launcher-updater\\pending\\Brawl-Online-Setup-0.2.41.exe"]) } else { json!([]) };
    check_eq(differ, &what("shell.openPath"), &opened, &expected_opened);
    let _ = updater.close_connections().await;
}

// Windows' answer: the golden file is what electron-updater's Windows updater (NsisUpdater, latest.yml,
// the Setup .exe) did in an earlier launcher build on Windows. macOS and Linux run other updater
// classes, and nothing recorded them.
#[cfg(windows)]
#[test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
fn the_engine_does_what_was_recorded() {
    // The engine reaches the feed over TCP (Chromium's net, which has no socketPath): run again only when
    // connections of this computer to itself did not get through while it ran (ppo_common::testing::loopback).
    ppo_common::testing::loopback::again_when_held_up_blocking("the_engine_does_what_was_recorded", the_engine_once);
}

#[cfg(windows)]
fn the_engine_once() {
    let scratch = std::env::temp_dir().join(format!("ppo-update-live-{}", std::process::id()));
    let scratch = scratch.to_string_lossy().trim_end_matches('\\').to_string();
    // (what a run that failed left)
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let mut differ = Vec::new();
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(300), async {
            the_checks(&scratch, &mut differ).await;
            if cfg!(windows) {
                for run in ["install", "install-on-quit", "elevate", "elevate-present", "enoent"] {
                    an_install(&scratch, run, &mut differ).await;
                }
            }
        })
        .await
        .expect("the runs end within 5 minutes");
    });
    drop(rt);
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(differ.is_empty(), "{} differ:\n{}", differ.len(), differ.join("\n"));
}

// ---------------------------------------------------------------------------------------------
// A download that fails after the launcher's check with the notification.

struct Settings;
impl ppo_main::app_updater::UpdaterSettings for Settings {
    fn auto_update_launcher(&self) -> bool {
        true
    }
    fn pending_update_version(&self) -> Option<String> {
        None
    }
    fn clear_pending_update_version(&self) -> futures::future::BoxFuture<'static, ppo_main::MainResult<()>> {
        async { Ok(()) }.boxed()
    }
}

/// app_updater.rs' `check_for_updates(true)` (the start's and the header button's check) through the
/// engine, whose download fails: dev-app-update.yml is missing, as in an end-to-end run on
/// 2026-12-15, whose earlier launcher's main.log has, after "Downloading update from ...",
/// electron-updater's "Error: Error: ENOENT: ..." line, the AppUpdater's retry line and then
/// `[error] Unhandled rejection Error: ENOENT: ...` (unscoped): `checkForUpdatesAndNotify` leaves
/// `void it.downloadPromise.then(...)` unhandled, Node reports it once the reactions queued with
/// the rejection (watchDownload's `.catch`) have run, and electron-log's
/// `errorHandler.startCatching()` logs it with `log.error("Unhandled rejection", error)`.
#[cfg(windows)]
#[test]
fn a_download_that_fails_after_a_check_with_the_notification_is_an_unhandled_rejection() {
    ppo_common::testing::loopback::again_when_held_up_blocking(
        "a_download_that_fails_after_a_check_with_the_notification_is_an_unhandled_rejection",
        a_failed_notified_download_once,
    );
}

#[cfg(windows)]
fn a_failed_notified_download_once() {
    let scratch = std::env::temp_dir().join(format!("ppo-update-unhandled-{}", std::process::id()));
    let dir = scratch.to_string_lossy().trim_end_matches('\\').to_string();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(format!("{dir}\\userData")).unwrap();
    let server = Server::start();
    let pay = payload("default", "");
    let feed_text = fill(&feed("0.2.41", ""), &pay);
    server.routes.lock().unwrap().insert("/s/notify-fails/latest.yml".into(), route(200, &[("Content-Type", "application/x-yaml")], feed_text.as_bytes()));
    let feed_url = format!("http://127.0.0.1:{}/s/notify-fails", server.port);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let rec = Arc::new(Record::default());
    let lines = rt.block_on(async {
        let engine = new_updater(&dir, &format!("{dir}\\cache"), &dir, &rec, feed_url.clone(), true);
        let failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let failed_event = failed.clone();
        let env = ppo_main::app_updater::UpdaterEnv {
            platform: "win32".into(),
            is_packaged: false,
            version: "0.2.40".into(),
            exec_path: format!("{dir}\\Brawl Online.exe"),
            state_dir: format!("{dir}\\userData"),
            temp_dir: dir.clone(),
            updates_url: feed_url.clone(),
            updates_url_overridden: true,
            now: Arc::new(now_ms),
            log: logger(&rec),
            failed_event: Arc::new(move || {
                failed_event.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
        };
        let app = ppo_main::app_updater::AppUpdater::new(Arc::new(engine.clone()), Arc::new(Settings), env);
        assert!(app.check_for_updates(true).await.unwrap());
        // The retry is 5 s away; the lines come at once.
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(3) && !rec.logs.lock().unwrap().iter().any(|(_, m)| m.starts_with("Unhandled rejection")) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        app.stop();
        let _ = engine.close_connections().await;
        rec.logs.lock().unwrap().clone()
    });
    drop(rt);
    let _ = std::fs::remove_dir_all(&dir);
    let from = lines.iter().position(|(_, m)| m.starts_with("Downloading update from")).expect("the download starts");
    let enoent = format!("ENOENT: no such file or directory, open '{dir}\\dev-app-update.yml'");
    let expected = vec![
        ("info".to_string(), "Downloading update from Brawl-Online-Setup-0.2.41.exe".to_string()),
        ("error".to_string(), format!("Error: Error: {enoent}")),
        ("warn".to_string(), format!("Launcher update download failed ({enoent}): trying again in 5 s")),
        ("error".to_string(), format!("Unhandled rejection Error: {enoent}")),
    ];
    assert_eq!(lines[from..].to_vec(), expected);
}
