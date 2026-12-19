//! pplus_release.json.gz (recorded): the same installs from the same raw local server, with the
//! same zips and clock, must send the recorded requests and leave the recorded files, with the
//! recorded answers, errors, log lines and progress calls; the smaller functions must give the
//! recorded answers.

use crate::support::join;
use crate::support::TempDir;
use crate::{base64, golden_gz};
use ppo_dolphin_install::disk_space::FreeBytes;
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::pplus_release::*;
use ppo_dolphin_install::sd_card::sha256;
use ppo_dolphin_install::{clock, BoxFuture, InstallError};
use serde_json::{json, Map, Value};
use ppo_common::download::{Body, FetchResponse, Transport};
use ppo_common::fetch_error::JsError;
use ppo_http::undici::{HeadersInit, RequestInit};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use std::time::Duration;

const PIECE: usize = 4096;

#[derive(Clone)]
struct Served {
    body: Vec<u8>,
    cut_once: bool,
    status: Option<&'static str>,
}

type Requests = Arc<Mutex<Vec<Vec<String>>>>;

/// The port in the stand-in's address. On Windows nothing listens on it (the pipe does): it only
/// names the server in the requests' `Host`, as the recording's port did (masked as `<port>`).
#[cfg(windows)]
const STAND_PORT: u16 = 24101;

/// The recording's server. On Windows behind a named pipe, reached by Node's fetch with undici's
/// `connect: { socketPath }` (the same request bytes): connections to 127.0.0.1 on this PC are at
/// times held up for seconds under load, or their packets lost, and the golden run then hung or
/// failed (an install that ends in an error where the recording has a result). Elsewhere on
/// 127.0.0.1. Its answers are the recording's: the head, then a piece of 4096 bytes every 100 ms.
struct Stand {
    port: u16,
    transport: &'static StandFetch,
}

/// Node's fetch to the stand-in (`ppo_common::node_fetch::NodeFetch`'s requests, made by the same
/// undici on its own dispatcher).
struct StandFetch(ppo_http::undici::Fetch);

struct StandBody(ppo_http::undici::Response);

impl Body for StandBody {
    fn chunk(&mut self) -> ppo_common::download::BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { self.0.chunk().await.map_err(JsError::from) })
    }
}

impl Transport for StandFetch {
    fn fetch<'a>(&'a self, url: &'a str, headers: &'a [(&'static str, String)]) -> ppo_common::download::BoxFuture<'a, Result<FetchResponse, JsError>> {
        Box::pin(async move {
            let headers: Vec<(String, String)> = headers.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
            let headers = if headers.is_empty() { HeadersInit::None } else { HeadersInit::List(headers) };
            let response = self.0.fetch(url, RequestInit { headers, ..RequestInit::default() }).await?;
            Ok(FetchResponse {
                status: response.status,
                status_text: response.status_text.clone(),
                headers: response.headers.clone(),
                body: if response.has_body() { Some(Box::new(StandBody(response)) as Box<dyn Body>) } else { None },
            })
        })
    }
}

#[derive(Clone)]
struct Serving {
    served: Arc<HashMap<String, Served>>,
    requests: Requests,
    cut_done: Arc<Mutex<HashSet<String>>>,
}

/// Until the client has read what was written (FlushFileBuffers on a pipe waits for that), so that
/// each piece reaches it alone, as the recording's did 100 ms apart, however busy the PC is.
#[cfg(windows)]
async fn delivered(stream: &tokio::net::windows::named_pipe::NamedPipeServer) {
    use std::os::windows::io::AsRawHandle;
    let handle = stream.as_raw_handle() as usize;
    let flushed = tokio::task::spawn_blocking(move || {
        // SAFETY: the pipe's handle stays open until this returns (the caller awaits it before dropping the pipe).
        unsafe { windows_sys::Win32::Storage::FileSystem::FlushFileBuffers(handle as windows_sys::Win32::Foundation::HANDLE) };
    });
    let _ = tokio::time::timeout(Duration::from_secs(60), flushed).await;
}

impl Serving {
    #[cfg(windows)]
    async fn answer(self, mut stream: tokio::net::windows::named_pipe::NamedPipeServer) {
        let Some(lines) = self.head(&mut stream).await else { return };
        let mut parts = self.parts(&lines).into_iter().peekable();
        while let Some(part) = parts.next() {
            match part {
                Part::Pause => tokio::time::sleep(Duration::from_millis(100)).await,
                Part::Write(bytes) => {
                    if stream.write_all(&bytes).await.is_err() {
                        return;
                    }
                    delivered(&stream).await;
                }
                // (the end of the pipe is the end of the connection: socket.end and socket.destroy alike)
                Part::End | Part::Destroy => {
                    if parts.peek().is_none() {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    return;
                }
            }
        }
    }

    #[cfg(not(windows))]
    async fn answer(self, mut stream: tokio::net::TcpStream) {
        let Some(lines) = self.head(&mut stream).await else { return };
        for part in self.parts(&lines) {
            match part {
                Part::Pause => tokio::time::sleep(Duration::from_millis(100)).await,
                Part::Write(bytes) => {
                    let _ = stream.write_all(&bytes).await;
                }
                Part::End => {
                    let _ = stream.shutdown().await;
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    return;
                }
                Part::Destroy => return,
            }
        }
    }

    /// The request's head, its lines noted.
    async fn head(&self, stream: &mut (impl AsyncRead + Unpin)) -> Option<Vec<String>> {
        let mut got = Vec::new();
        let mut buf = [0u8; 4096];
        let end = loop {
            let n = stream.read(&mut buf).await.ok()?;
            if n == 0 {
                return None;
            }
            got.extend_from_slice(&buf[..n]);
            if let Some(end) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                break end;
            }
        };
        let lines: Vec<String> = String::from_utf8_lossy(&got[..end]).split("\r\n").map(str::to_owned).collect();
        self.requests.lock().unwrap().push(lines.clone());
        Some(lines)
    }

    /// What the recording's server does for a request, in order.
    fn parts(&self, lines: &[String]) -> Vec<Part> {
        let target = lines[0].split(' ').nth(1).unwrap_or("").to_owned();
        let s = match self.served.get(&target) {
            Some(s) if s.status.is_none() => s.clone(),
            other => {
                let status = other.and_then(|s| s.status).unwrap_or("404 Not Found");
                return vec![Part::Write(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()), Part::End];
            }
        };
        let range = lines.iter().find_map(|l| {
            let lower = l.to_ascii_lowercase();
            lower.strip_prefix("range: bytes=").and_then(|r| r.strip_suffix('-')).and_then(|n| n.parse::<usize>().ok())
        });
        let from = range.unwrap_or(0);
        let body = &s.body[from..];
        let head = match range {
            Some(_) => format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {from}-{}/{}\r\nConnection: close\r\n\r\n",
                body.len(),
                s.body.len() - 1,
                s.body.len()
            ),
            None => format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()),
        };
        let mut parts = vec![Part::Write(head.into_bytes())];
        let cut = s.cut_once && self.cut_done.lock().unwrap().insert(target.clone());
        let mut at = 0;
        while at < body.len() {
            if cut && at >= PIECE * 2 {
                parts.extend([Part::Pause, Part::Destroy]);
                return parts;
            }
            parts.extend([Part::Pause, Part::Write(body[at..(at + PIECE).min(body.len())].to_vec())]);
            at += PIECE;
        }
        parts.extend([Part::Pause, Part::End]);
        parts
    }
}

enum Part {
    Pause,
    Write(Vec<u8>),
    /// `socket.end()`
    End,
    /// `socket.destroy()`
    Destroy,
}

#[cfg(windows)]
async fn serve(served: HashMap<String, Served>, requests: Requests) -> Stand {
    use tokio::net::windows::named_pipe::ServerOptions;
    let serving = Serving { served: Arc::new(served), requests, cut_done: Arc::default() };
    let pipe = format!(r"\\.\pipe\ppo-dolphin-install-pplus-release-{}", std::process::id());
    let mut waiting = ServerOptions::new().first_pipe_instance(true).create(&pipe).unwrap();
    let path = pipe.clone();
    tokio::spawn(async move {
        while waiting.connect().await.is_ok() {
            let next = ServerOptions::new().create(&path).unwrap();
            tokio::spawn(serving.clone().answer(std::mem::replace(&mut waiting, next)));
        }
    });
    Stand { port: STAND_PORT, transport: Box::leak(Box::new(StandFetch(ppo_http::undici::Fetch::with_socket_path(pipe)))) }
}

#[cfg(not(windows))]
async fn serve(served: HashMap<String, Served>, requests: Requests) -> Stand {
    let serving = Serving { served: Arc::new(served), requests, cut_done: Arc::default() };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serving.clone().answer(stream));
        }
    });
    Stand { port, transport: Box::leak(Box::new(StandFetch(ppo_http::undici::Fetch::default()))) }
}

struct Ctx {
    root: TempDir,
    port: u16,
}

impl Ctx {
    fn masked(&self, text: &str) -> String {
        let escaped = serde_json::to_string(&self.root.str()).unwrap();
        let drive = format!(" {}", &self.root.str()[..2]);
        text.replace(&self.root.str(), "<root>")
            .replace(&escaped[1..escaped.len() - 1], "<root>")
            .replace(&self.port.to_string(), "<port>")
            .replace(&drive, " <drive>")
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
        let class = match err.kind {
            ErrorKind::DiskSpace => "DiskSpaceError",
            ErrorKind::Type => "TypeError",
            _ => "Error",
        };
        json!({ "class": class, "message": self.masked(&err.message), "code": err.code })
    }
}

fn release_json(r: &PPlusRelease, c: &Ctx) -> Value {
    let mut v = json!({ "version": r.version, "url": c.masked(&r.url), "size": r.size, "sha256": r.sha256 });
    if let Some(u) = r.unpacked_size {
        v["unpackedSize"] = json!(u);
    }
    v
}

/// Copies a folder as `fs.cpSync(.., { recursive: true })` does here (files and folders only).
fn copy_dir(from: &str, to: &str) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let (f, t) = (join(&[from, &e.file_name().to_string_lossy()]), join(&[to, &e.file_name().to_string_lossy()]));
        if e.file_type().unwrap().is_dir() {
            copy_dir(&f, &t);
        } else {
            std::fs::copy(&f, &t).unwrap();
        }
    }
}

/// The steps as they are: each request's lines compared exactly (the request line and every header's name,
/// case, value and place), as ppo-common's NodeFetch writes them as Node's fetch does.
fn as_recorded(step: Value) -> Value {
    step
}

#[derive(Default)]
struct Install {
    zip: Option<&'static str>,
    url: Option<&'static str>,
    reuse: Option<&'static str>,
    small: bool,
}

#[tokio::test]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn pplus_release_as_recorded() {
    let _globals = crate::CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let expected = golden_gz("pplus_release.json.gz");
    let want = expected["steps"].as_array().unwrap();
    clock::fix_for_tests(Some(expected["clock"].as_i64().unwrap()));

    let zips: HashMap<String, Vec<u8>> =
        want[0]["zips"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), base64(v.as_str().unwrap()))).collect();
    let mut served: HashMap<String, Served> = HashMap::new();
    for (name, body) in &zips {
        served.insert(format!("/zips/{name}/Project%2B.v9.0.1.zip"), Served { body: body.clone(), cut_once: false, status: None });
    }
    let good = zips["good"].clone();
    served.insert("/cut/Project%2B.v9.0.1.zip".into(), Served { body: good.clone(), cut_once: true, status: None });
    let mut corrupt = good.clone();
    corrupt[100] = 7;
    served.insert("/corrupt/Project%2B.v9.0.1.zip".into(), Served { body: corrupt, cut_once: false, status: None });
    served.insert("/short/Project%2B.v9.0.1.zip".into(), Served { body: good[..good.len() - 10].to_vec(), cut_once: false, status: None });
    served.insert("/missing/Project%2B.v9.0.1.zip".into(), Served { body: good.clone(), cut_once: false, status: Some("404 Not Found") });
    let requests: Requests = Arc::default();
    let stand = serve(served, requests.clone()).await;
    let port = stand.port;
    let transport = stand.transport;
    let through_stand: &Downloader<'_> = &move |request: DownloadRequest<'_>| http_download_with(transport, request);
    let c = Ctx { root: TempDir::new("pplus-release-"), port };
    let base = format!("http://127.0.0.1:{port}");
    let release_of = |name: &str| PPlusRelease {
        version: "v9.0.1".into(),
        url: format!("{base}/zips/{name}/Project%2B.v9.0.1.zip"),
        size: zips[name].len() as u64,
        sha256: sha256(&zips[name]),
        unpacked_size: None,
    };

    let mut steps: Vec<Value> = vec![want[0].clone()];
    let roomy: &FreeBytes = &|_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(100.0 * 1024.0 * 1024.0 * 1024.0) }) };
    let small: &FreeBytes = &|_: &str| -> BoxFuture<'static, Option<f64>> { Box::pin(async { Some(1024.0) }) };
    let slug = |name: &str| {
        let mut out = String::new();
        for ch in name.chars() {
            let ch = if ch.is_ascii_alphanumeric() { ch } else { '-' };
            if !(ch == '-' && out.ends_with('-')) {
                out.push(ch);
            }
        }
        out
    };

    // The cards a step puts in the way, made as the recording made them.
    let make_card = |file: &str, files: &[(&str, Vec<u8>)]| {
        ppo_brawl_assets::testing::fat_image::make_empty_fat32_image(file, Default::default()).unwrap();
        for (sd_path, data) in files {
            let mut vol = clock::open_writable(file).unwrap();
            vol.write_file(sd_path, data).unwrap();
            vol.flush().unwrap();
            vol.close().unwrap();
        }
        std::fs::read(file).unwrap()
    };
    let pattern = ppo_brawl_assets::testing::fat_image::pattern;
    let cards = c.root.join(&["cards"]);
    std::fs::create_dir_all(&cards).unwrap();
    let sd = make_card(&join(&[&cards, "pplus.raw"]), &[("/Project+/NETPLAY.GCT", pattern(3000, 1)), ("/Project+/pf/plugins/other.rel", pattern(2000, 2))]);
    let blank = make_card(&join(&[&cards, "blank.raw"]), &[]);
    let other_card = make_card(&join(&[&cards, "other.raw"]), &[("/private/wii/x.bin", pattern(100, 3))]);

    let installs: Vec<(&str, Install)> = vec![
        ("fresh", Install::default()),
        ("present", Install { reuse: Some("fresh"), ..Install::default() }),
        ("resumed from a part", Install::default()),
        ("a part too long", Install::default()),
        ("broken off, tried again", Install { url: Some("/cut/Project%2B.v9.0.1.zip"), ..Install::default() }),
        ("not found", Install { url: Some("/missing/Project%2B.v9.0.1.zip"), ..Install::default() }),
        ("corrupt", Install { url: Some("/corrupt/Project%2B.v9.0.1.zip"), ..Install::default() }),
        ("short", Install { url: Some("/short/Project%2B.v9.0.1.zip"), ..Install::default() }),
        ("a verified zip reused", Install::default()),
        ("a stale zip discarded", Install::default()),
        ("a blank card in the way", Install::default()),
        ("another card in the way", Install::default()),
        ("no card in the zip", Install { zip: Some("noCard"), ..Install::default() }),
        ("no save in the zip", Install { zip: Some("noSave"), ..Install::default() }),
        ("a bad save entry", Install { zip: Some("badSave"), ..Install::default() }),
        ("no room", Install { small: true, ..Install::default() }),
        ("one DOL missing", Install { reuse: Some("fresh"), ..Install::default() }),
        ("another release's marker", Install { reuse: Some("fresh"), ..Install::default() }),
    ];
    for (name, how) in installs {
        let dir = c.root.join(&["installs", &slug(name)]);
        let target = PPlusTarget::new(join(&[&dir, "User"]), join(&[&dir, "store"]), join(&[&dir, "dl"]));
        if let Some(from) = how.reuse {
            copy_dir(&c.root.join(&["installs", from]), &dir);
        }
        let part = join(&[&target.download_dir, "pplus-v9.0.1.zip.part"]);
        let zip_file = join(&[&target.download_dir, "pplus-v9.0.1.zip"]);
        let wii = join(&[&target.user_folder, "Wii"]);
        match name {
            "resumed from a part" => {
                std::fs::create_dir_all(&target.download_dir).unwrap();
                std::fs::write(&part, &good[..20000]).unwrap();
            }
            "a part too long" => {
                std::fs::create_dir_all(&target.download_dir).unwrap();
                std::fs::write(&part, [&good[..], &[0u8; 5]].concat()).unwrap();
            }
            "a verified zip reused" => {
                std::fs::create_dir_all(&target.download_dir).unwrap();
                std::fs::write(&zip_file, &good).unwrap();
            }
            "a stale zip discarded" => {
                std::fs::create_dir_all(&target.download_dir).unwrap();
                std::fs::write(&zip_file, "old").unwrap();
            }
            "a blank card in the way" => {
                std::fs::create_dir_all(&wii).unwrap();
                std::fs::write(sd_card_path(&target.user_folder), &blank).unwrap();
            }
            "another card in the way" => {
                std::fs::create_dir_all(&wii).unwrap();
                std::fs::write(sd_card_path(&target.user_folder), &other_card).unwrap();
                std::fs::write(join(&[&wii, "sd (not Project+).raw"]), "taken").unwrap();
            }
            "one DOL missing" => {
                std::fs::remove_file(launcher_dol_path(&target.user_folder, PPLUS_LAUNCHER_DOL_ENTRIES[1])).unwrap();
            }
            "another release's marker" => {
                std::fs::write(join(&[&target.store_dir, "pplus.json"]), r#"{"version":"v9.0.0","sha256":"x","installedAt":"y"}"#).unwrap();
            }
            _ => {}
        }
        let mut release = release_of(how.zip.unwrap_or("good"));
        if let Some(url) = how.url {
            release.url = format!("{base}{url}");
        }
        let logs: Arc<Mutex<Vec<String>>> = Arc::default();
        let l = logs.clone();
        let log = move |m: String| l.lock().unwrap().push(m);
        let progress: Arc<Mutex<Vec<Value>>> = Arc::default();
        let p = progress.clone();
        // `total` as JSON.stringify writes a JavaScript number.
        let mut on_progress = move |pr: PPlusProgress| {
            let total = if pr.total.is_finite() && pr.total.fract() == 0.0 && pr.total.abs() < 9e15 { json!(pr.total as i64) } else { json!(pr.total) };
            p.lock().unwrap().push(json!([pr.phase.as_str(), pr.current, total]))
        };
        requests.lock().unwrap().clear();
        // (a run takes about 30 s: an install that hangs fails the test after 3 minutes, so that the
        // scratch folder is removed as the test unwinds, where a run stopped from outside left it)
        let install = install_project_plus_files(InstallProjectPlusFiles {
            release: Some(&release),
            on_progress: Some(&mut on_progress),
            log: Some(&log),
            download_options: PPlusDownloadOptions { attempts: None, retry_delay_ms: Some(0.0), overlap_bytes: Some(1000) },
            // `http_download`, its requests to the stand-in.
            download_file: Some(through_stand),
            free_bytes: Some(if how.small { small } else { roomy }),
            ..InstallProjectPlusFiles::new(&target)
        });
        let result = tokio::time::timeout(Duration::from_secs(180), install).await.unwrap_or_else(|_| panic!("install {name:?} hung"));
        let mut s = Map::new();
        s.insert("name".into(), json!(name));
        s.insert("release".into(), release_json(&release, &c));
        match result {
            Ok(r) => {
                s.insert("result".into(), json!(r.as_str()));
            }
            Err(err) => {
                s.insert("error".into(), c.error(&err));
            }
        }
        s.insert("logs".into(), json!(logs.lock().unwrap().iter().map(|l| c.masked(l)).collect::<Vec<_>>()));
        s.insert("progress".into(), Value::Array(progress.lock().unwrap().clone()));
        let reqs: Vec<Vec<String>> = requests.lock().unwrap().iter().map(|r| r.iter().map(|l| c.masked(l)).collect()).collect();
        s.insert("requests".into(), json!(reqs));
        s.insert("tree".into(), c.tree(&dir));
        steps.push(Value::Object(s));
    }

    // The smaller functions.
    let lone = c.root.join(&["lone"]);
    let user = join(&[&lone, "User"]);
    let store = join(&[&lone, "store"]);
    let t = PPlusTarget::new(user.clone(), store.clone(), join(&[&lone, "dl"]));
    let good_release = release_of("good");
    let fn_step = |c: &Ctx, name: &str, r: Result<Value, InstallError>| {
        let mut s = Map::new();
        s.insert("name".into(), json!(name));
        match r {
            Ok(v) => {
                let text = c.masked(&v.to_string());
                s.insert("result".into(), serde_json::from_str(&text).unwrap());
            }
            Err(err) => {
                s.insert("error".into(), c.error(&err));
            }
        }
        s.insert("tree".into(), c.tree(&lone));
        Value::Object(s)
    };
    let not_pplus = |r: Option<NotProjectPlus>| json!(r.map(|n| n.as_str()));
    let wii = join(&[&user, "Wii"]);
    let sd_path = sd_card_path(&user);
    steps.push(fn_step(&c, "missingProjectPlusFiles: nothing", Ok(json!(missing_project_plus_files(&t, Some(&good_release)).await))));
    std::fs::create_dir_all(&wii).unwrap();
    std::fs::write(&sd_path, &blank).unwrap();
    steps.push(fn_step(&c, "missingProjectPlusFiles: a blank card", Ok(json!(missing_project_plus_files(&t, Some(&good_release)).await))));
    steps.push(fn_step(&c, "notProjectPlusCard: blank", Ok(not_pplus(not_project_plus_card(&sd_path).await))));
    std::fs::write(&sd_path, &other_card).unwrap();
    steps.push(fn_step(&c, "notProjectPlusCard: other", Ok(not_pplus(not_project_plus_card(&sd_path).await))));
    std::fs::write(&sd_path, &sd).unwrap();
    steps.push(fn_step(&c, "notProjectPlusCard: Project+", Ok(not_pplus(not_project_plus_card(&sd_path).await))));
    let none_path = join(&[&cards, "..", "zips-none"]);
    steps.push(fn_step(&c, "notProjectPlusCard: not FAT", Ok(not_pplus(not_project_plus_card(&none_path).await))));
    steps.push(fn_step(&c, "missingProjectPlusFiles: a card", Ok(json!(missing_project_plus_files(&t, Some(&good_release)).await))));
    let r = set_aside_project_plus_card(&user, "v3.1.5 (beta)/x").await.map(|p| json!(p));
    steps.push(fn_step(&c, "setAsideProjectPlusCard", r));
    std::fs::write(&sd_path, &sd).unwrap();
    let r = set_aside_project_plus_card(&user, "v3.1.5 (beta)/x").await.map(|p| json!(p));
    steps.push(fn_step(&c, "setAsideProjectPlusCard again", r));
    std::fs::write(join(&[&wii, "sd (Project+ v2.0).raw"]), "x").unwrap();
    std::fs::write(join(&[&wii, "sd (Project+ v2.0) x.raw"]), "x").unwrap();
    std::fs::create_dir_all(join(&[&wii, "sd (Project+ v4.0).raw"])).unwrap();
    let aside = |v: Vec<AsideProjectPlusCard>| json!(v.iter().map(|a| json!({ "release": a.release, "path": a.path, "bytes": a.bytes })).collect::<Vec<_>>());
    steps.push(fn_step(&c, "asideProjectPlusCards", Ok(aside(aside_project_plus_cards(&user).await))));
    steps.push(fn_step(&c, "asideProjectPlusCards: none", Ok(aside(aside_project_plus_cards(&join(&[&lone, "nobody"])).await))));
    steps.push(fn_step(&c, "projectPlusRemoved: no", Ok(json!(project_plus_removed(&store).await))));
    let r = mark_project_plus_removed(&store, "v9.0.1").await.map(|_| Value::Null);
    steps.push(fn_step(&c, "markProjectPlusRemoved", r));
    steps.push(fn_step(&c, "projectPlusRemoved: yes", Ok(json!(project_plus_removed(&store).await))));
    let r = clear_project_plus_removed(&store).await.map(|_| Value::Null);
    steps.push(fn_step(&c, "clearProjectPlusRemoved", r));
    let marker = |m: Option<PPlusMarker>| m.map(|m| m.value).unwrap_or(Value::Null);
    steps.push(fn_step(&c, "readMarker: none", Ok(marker(read_marker(&store).await))));
    std::fs::write(join(&[&store, "pplus.json"]), "{ broken").unwrap();
    steps.push(fn_step(&c, "readMarker: broken", Ok(marker(read_marker(&store).await))));
    std::fs::write(join(&[&store, "pplus.json"]), r#"{"version":"v9.0.1","sha256":"s","installedAt":"t","extra":1}"#).unwrap();
    steps.push(fn_step(&c, "readMarker", Ok(marker(read_marker(&store).await))));
    let r = ensure_netplay_save(&store, &user).await.map(|b| json!(b));
    steps.push(fn_step(&c, "ensureNetplaySave: no template", r));
    let save_store = netplay_save_store(&store);
    std::fs::create_dir_all(join(&[&save_store, "a"])).unwrap();
    std::fs::write(join(&[&save_store, "a", "f.bin"]), "save").unwrap();
    let r = ensure_netplay_save(&store, &user).await.map(|b| json!(b));
    steps.push(fn_step(&c, "ensureNetplaySave: copied", r));
    let r = ensure_netplay_save(&store, &user).await.map(|b| json!(b));
    steps.push(fn_step(&c, "ensureNetplaySave: there", r));
    let zip_file = join(&[&lone, "z.zip"]);
    std::fs::write(&zip_file, &good).unwrap();
    let r = verify_release_zip(&zip_file, &good_release, None).await.map(|_| Value::Null);
    steps.push(fn_step(&c, "verifyReleaseZip: good", r));
    let r = verify_release_zip(&zip_file, &PPlusRelease { size: 5, ..good_release.clone() }, None).await.map(|_| Value::Null);
    steps.push(fn_step(&c, "verifyReleaseZip: size", r));
    let r = verify_release_zip(&zip_file, &PPlusRelease { sha256: "0".repeat(64), ..good_release.clone() }, None).await.map(|_| Value::Null);
    steps.push(fn_step(&c, "verifyReleaseZip: hash", r));
    let r = verify_release_zip(&join(&[&lone, "none.zip"]), &good_release, None).await.map(|_| Value::Null);
    steps.push(fn_step(&c, "verifyReleaseZip: missing", r));
    let paths = json!({
        "dol": PPLUS_LAUNCHER_DOL_ENTRIES.iter().map(|e| launcher_dol_path("C:\\Users\\Ünï\\User", e)).collect::<Vec<_>>(),
        "sd": sd_card_path("/home/x/User"),
        "store": netplay_save_store("E:\\store"),
        "pinned": release_json(pplus_release(), &c),
    });
    steps.push(fn_step(&c, "paths", Ok(paths)));
    clock::fix_for_tests(None);

    for (i, w) in want.iter().enumerate().filter(|(_, w)| !crate::windows_answer(w)) {
        let got = steps.get(i).cloned().map(as_recorded);
        ppo_common::assert_json_eq!(got, Some(as_recorded(w.clone())), "step {}", w["name"]);
    }
    assert_eq!(steps.len(), want.len());
}
