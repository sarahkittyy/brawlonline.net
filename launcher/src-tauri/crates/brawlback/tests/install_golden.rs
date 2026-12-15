//! tests/golden/install.json: install.ts and match.ts (install.golden.ts).

use ppo_brawlback::install::*;
use ppo_brawlback::r#match::{carry_over_settings, CarrySettings};
use ppo_common::fetch_error::JsError;
use ppo_common::node_path::join;
use ppo_dolphin_install::error::InstallResult;
use ppo_dolphin_install::fetch::{Body, Fetch, Request, Response};
use ppo_dolphin_install::remote_zip::{RemoteZip, ZipEntry};
use ppo_dolphin_install::BoxFuture;
use ppo_settings::js_value::JsValue;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

fn golden() -> Value {
    // Paths and the video backend are the system's (install.ts, match.ts): the file made on this system.
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(ppo_common::testing::platform_golden("install.json"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The settings as state.json's text has them (`JSON.stringify`, numbers included), and the golden's
/// value written the same way: the golden holds what Node wrote, so the texts are compared.
fn settings_text(s: &ReleaseSettings) -> String {
    ppo_settings::js_json::stringify(&s.to_js()).unwrap()
}

fn golden_text(v: &Value) -> String {
    ppo_common::js_json::stringify_value(v)
}

#[test]
fn checked_settings_and_names_as_the_original() {
    let g = golden();
    for case in g["checked"].as_array().unwrap() {
        assert_eq!(settings_text(&checked_settings(&JsValue::from_wire(&case["value"]))), golden_text(&case["settings"]), "{}", case["value"]);
    }
    let windows = platform_package("win32", "x64").unwrap();
    let linux = platform_package("linux", "x64").unwrap();
    for case in g["assets"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        ppo_common::assert_json_eq!(json!(is_release_asset(&windows, name)), case["windows"], "{name}");
        ppo_common::assert_json_eq!(json!(is_release_asset(&linux, name)), case["linux"], "{name}");
    }
    for case in g["assetNames"].as_array().unwrap() {
        assert_eq!(release_asset_name(&windows, case["version"].as_str().unwrap()), case["name"].as_str().unwrap());
    }
    let files = BrawlbackFiles::new(join(&["X", "brawlback"]), "Dolphin.exe");
    for case in g["items"].as_array().unwrap() {
        let zip = RemoteZip {
            url: String::new(),
            size: 0,
            entries: case["names"].as_array().unwrap().iter().map(|n| ZipEntry { name: n.as_str().unwrap().into(), method: 8, crc32: 0, compressed_size: 1, size: 1, offset: 0 }).collect(),
        };
        let got = match install_items(&zip, &files, "Dolphin.exe") {
            Ok(items) => json!(items.iter().map(|i| i.file.clone()).collect::<Vec<_>>()),
            Err(e) => json!(e.message),
        };
        ppo_common::assert_json_eq!(got, case["items"], "{}", case["names"]);
    }
}

struct Bytes(Option<Vec<u8>>);

impl Body for Bytes {
    fn chunk(&mut self) -> BoxFuture<'_, Result<Option<Vec<u8>>, JsError>> {
        Box::pin(async move { Ok(self.0.take()) })
    }
}

fn respond(answer: &Value) -> Response {
    if answer.is_null() {
        return Response { status: 404, status_text: String::new(), url: String::new(), headers: vec![], body: Some(Box::new(Bytes(Some(b"Not Found".to_vec())))) };
    }
    Response {
        status: answer["status"].as_u64().unwrap() as u16,
        status_text: String::new(),
        url: String::new(),
        headers: answer["headers"].as_object().map(|h| h.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string())).collect()).unwrap_or_default(),
        body: answer["body"].as_str().map(|b| Box::new(Bytes(Some(b.as_bytes().to_vec()))) as Box<dyn Body>),
    }
}

/// A stand-in GitHub (or raw source) with the requests noted as the golden script notes them.
struct Stand {
    answer: Box<dyn Fn(&str) -> Response + Send + Sync>,
    requests: Mutex<Vec<Value>>,
}

impl Fetch for Stand {
    fn fetch<'a>(&'a self, request: Request<'a>) -> BoxFuture<'a, InstallResult<Response>> {
        let init = if request.headers.is_empty() {
            Value::Null
        } else {
            json!({"headers": request.headers.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<serde_json::Map<_, _>>()})
        };
        self.requests.lock().unwrap().push(json!({"url": request.url, "init": init}));
        let response = (self.answer)(request.url);
        Box::pin(async move { Ok(response) })
    }

    fn fetch_manual<'a>(&'a self, url: &'a str) -> BoxFuture<'a, InstallResult<Response>> {
        self.requests.lock().unwrap().push(json!({"url": url, "init": {"redirect": "manual"}}));
        let response = (self.answer)(url);
        Box::pin(async move { Ok(response) })
    }
}

#[tokio::test]
async fn release_lookups_as_the_original() {
    let g = golden();
    for case in g["releaseSettings"].as_array().unwrap() {
        let files = case["files"].clone();
        let stand = Stand {
            answer: Box::new(move |url: &str| {
                let found = files.as_object().unwrap().iter().find(|(name, _)| url.ends_with(&format!("/{name}")));
                match found {
                    None => respond(&json!({"status": 404, "body": ""})),
                    Some((_, text)) => respond(&json!({"status": 200, "body": text})),
                }
            }),
            requests: Mutex::default(),
        };
        let got = release_settings(case["version"].as_str().unwrap(), &stand).await;
        assert_eq!(settings_text(&got), golden_text(&case["settings"]), "{}", case["files"]);
        let urls: Vec<Value> = stand.requests.lock().unwrap().iter().map(|r| r["url"].clone()).collect();
        ppo_common::assert_json_eq!(json!(urls), case["requests"]);
    }
    let windows = platform_package("win32", "x64").unwrap();
    for case in g["latest"].as_array().unwrap() {
        let answers = case["answers"].clone();
        let stand = Stand {
            answer: Box::new(move |url: &str| {
                if url.starts_with("https://api.github.com/") {
                    respond(&answers["api"])
                } else if url.ends_with("/SHA256SUMS") {
                    respond(&answers["sums"])
                } else {
                    respond(&answers["page"])
                }
            }),
            requests: Mutex::default(),
        };
        let got = match latest_release(&windows, &stand).await {
            Ok(r) => json!({"ok": r}),
            Err(e) => json!({"error": e.message}),
        };
        ppo_common::assert_json_eq!(got, case["release"], "{}", case["answers"]);
        ppo_common::assert_json_eq!(json!(*stand.requests.lock().unwrap()), case["requests"], "{}", case["answers"]);
    }
}

#[tokio::test]
async fn state_files_as_the_original() {
    let dir = tempfile::tempdir().unwrap();
    for case in golden()["states"].as_array().unwrap() {
        let files = BrawlbackFiles::new(join(&[&dir.path().to_string_lossy(), "state"]), "Dolphin.exe");
        let _ = std::fs::remove_dir_all(&files.root);
        std::fs::create_dir_all(&files.root).unwrap();
        std::fs::write(files.state_file(), case["text"].as_str().unwrap()).unwrap();
        files.update(|_| {}).await.unwrap();
        assert_eq!(std::fs::read_to_string(files.state_file()).unwrap(), case["written"].as_str().unwrap(), "{}", case["text"]);
    }
}

#[tokio::test]
async fn carried_settings_as_the_original() {
    let dir = tempfile::tempdir().unwrap();
    for (n, case) in golden()["carry"].as_array().unwrap().iter().enumerate() {
        let base = join(&[&dir.path().to_string_lossy(), &format!("carry{n}")]);
        let (our_user, their_user) = (join(&[&base, "ours"]), join(&[&base, "theirs"]));
        for (user, files) in [(&our_user, &case["ours"]), (&their_user, &case["theirs"])] {
            std::fs::create_dir_all(join(&[user, "Config"])).unwrap();
            for (name, text) in files.as_object().unwrap() {
                std::fs::write(join(&[user, "Config", name]), text.as_str().unwrap()).unwrap();
            }
        }
        let said = Arc::new(Mutex::new(Vec::<String>::new()));
        let s = said.clone();
        let controls = CarrySettings { log: Some(Arc::new(move |m: &str| s.lock().unwrap().push(m.to_string()))), ..Default::default() };
        let overrides = if case["overrides"].as_bool().unwrap() {
            vec![("DSP".to_string(), vec![("Volume".to_string(), "0".to_string())]), ("Extra".to_string(), vec![("A".to_string(), "1".to_string())])]
        } else {
            vec![]
        };
        let video = match carry_over_settings(&our_user, &their_user, &overrides, &controls).await {
            // (The numbers reach the ticket through protocol's `n`, written as JavaScript writes them.)
            Ok(v) => json!({"ok": {"backend": v.backend, "internalResolution": ppo_common::js_number::value(v.internal_resolution), "aspectRatio": ppo_common::js_number::value(v.aspect_ratio), "fullscreen": v.fullscreen}}),
            Err(e) => json!({"error": e.message}),
        };
        ppo_common::assert_json_eq!(video, case["video"], "case {n}");
        ppo_common::assert_json_eq!(json!(*said.lock().unwrap()), case["said"], "case {n}");
        let mut names: Vec<String> = std::fs::read_dir(join(&[&their_user, "Config"])).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        for name in &names {
            assert_eq!(std::fs::read_to_string(join(&[&their_user, "Config", name])).unwrap(), case["left"][name].as_str().unwrap_or("<missing>"), "case {n}: {name}");
        }
        assert_eq!(names.len(), case["left"].as_object().unwrap().len(), "case {n}");
        ppo_common::assert_json_eq!(json!(Path::new(&join(&[&their_user, "Logs"])).exists()), case["logs"]);
    }
}
