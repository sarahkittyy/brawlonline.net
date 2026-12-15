//! tests/golden/payload.json (made by golden/payload.golden.ts from setup.ts): every channel of setup.rs given
//! payloads of every odd shape (tools/golden/payload_cases.ts), with the stand-ins of golden_endpoints.rs: the same
//! answers as the bridge sends them (or the rejection's text), events, folders opened, log lines and files (where they
//! changed since the step before). A Date's text is compared without its zone's name (V8 writes ICU's long name).
//!
//! (A test binary of its own: it captures the log and sets TZ.)
#![cfg(windows)]

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::{AppInfo, Scope};
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions, TestHooks};
use ppo_dolphin::setup::{setup, DolphinIpcHost};
use ppo_dolphin_install::error::ErrorKind;
use ppo_dolphin_install::fetch::{Fetch, Request, Response};
use ppo_dolphin_install::InstallError;
use ppo_ipc::{Events, RecordedEvents, Registry};
use ppo_settings::SettingsManager;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ppo_common::js_payload::without_zone_names;

#[derive(Default)]
struct Host {
    env: Mutex<HashMap<String, String>>,
    opened: Mutex<Vec<String>>,
}

impl DolphinHost for Host {
    fn env(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap().get(name).cloned()
    }

    fn show_message_box(&self, _options: MessageBoxOptions) -> BoxFuture<'static, u32> {
        async { 0 }.boxed()
    }
}

impl DolphinIpcHost for Host {
    fn open_path(&self, path: String) -> BoxFuture<'static, String> {
        self.opened.lock().unwrap().push(path);
        async { String::new() }.boxed()
    }

    /// The script's machine was not a Mac: dolphin_base's answer there, 0. On a Mac the real call
    /// would ask for an administrator's password and run softwareupdate, which a test must never do.
    fn install_rosetta(&self) -> BoxFuture<'static, i32> {
        if cfg!(target_os = "macos") {
            return async { 0 }.boxed();
        }
        ppo_dolphin_base::rosetta::install_rosetta::install_rosetta_elevated().boxed()
    }
}

/// The script's `fetch`: offline.
struct Offline;

impl Fetch for Offline {
    fn fetch<'a>(&'a self, _request: Request<'a>) -> BoxFuture<'a, Result<Response, InstallError>> {
        async { Err(InstallError::of(ErrorKind::Type, "fetch failed")) }.boxed()
    }
}

fn write(p: &str, content: &str) {
    std::fs::create_dir_all(Path::new(p).parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

struct Run {
    dir: String,
    host: Arc<Host>,
    log: Arc<ppo_core::log::Captured>,
    registry: Registry,
    recorded: Arc<RecordedEvents>,
    manager: DolphinManager,
    steps: Vec<Value>,
    last_tree: String,
}

impl Run {
    fn scrub(&self, s: &str) -> String {
        let escaped = serde_json::to_string(&self.dir).unwrap();
        let escaped = &escaped[1..escaped.len() - 1];
        let s = s.replace(escaped, "<tmp>").replace(&self.dir, "<tmp>");
        let s = Regex::new("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap().replace_all(&s, "<uuid>");
        let s = Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z").unwrap().replace_all(&s, "<time>");
        let s = Regex::new(r#""at":\d{13}"#).unwrap().replace_all(&s, r#""at":0"#);
        // (How long a seed took: 0.0 s or 0.1 s, run by run.)
        Regex::new(r" in \d+\.\d s").unwrap().replace_all(&s, " in <s> s").into_owned()
    }

    fn told(&self, v: &Value) -> Value {
        serde_json::from_str(&self.scrub(&serde_json::to_string(v).unwrap())).unwrap()
    }

    fn listing(&self) -> Value {
        fn walk(run: &Run, d: &Path, rel: &str, out: &mut Vec<Value>) {
            let mut entries: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap()).collect();
            entries.sort_by_key(|e| e.file_name().to_string_lossy().into_owned());
            for e in entries {
                let name = e.file_name().to_string_lossy().into_owned();
                let p = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                if p == "bin" || p == "userData/Settings" || p == "temp" {
                    continue;
                }
                if e.file_type().unwrap().is_dir() {
                    if p != "userData" {
                        out.push(json!([format!("{p}/")]));
                    }
                    walk(run, &e.path(), &p, out);
                } else {
                    let content = if name.ends_with(".exe") {
                        "<binary>".to_owned()
                    } else {
                        run.scrub(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()))
                    };
                    out.push(json!([run.scrub(&p), content]));
                }
            }
        }
        let mut out = Vec::new();
        walk(self, Path::new(&self.dir), "", &mut out);
        Value::Array(out)
    }

    /// The step's payload (the golden's, its scratch folder written "<tmp>"), invoked as the page would.
    async fn invoke(&mut self, step: &Value) {
        let escaped = serde_json::to_string(&self.dir).unwrap();
        let payload: Value = serde_json::from_str(&step["payload"].to_string().replace("<tmp>", &escaped[1..escaped.len() - 1])).unwrap();
        let channel = step["channel"].as_str().unwrap();
        let answer = self.registry.invoke(channel, payload.clone()).expect("a handler").await;
        let (key, value) = match answer {
            Ok(v) => ("result", self.told(&v)),
            Err(err) => ("error", json!(self.scrub(&err.js_string()))),
        };
        for _ in 0..400 {
            if !self.manager.is_netplay_running() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let events: Vec<Value> = self.recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect();
        let opened = std::mem::take(&mut *self.host.opened.lock().unwrap());
        let log: Vec<Value> = self
            .log
            .take()
            .into_iter()
            .map(|line| format!("{} ({}): {}", line.level.name(), line.scope, line.text))
            .filter(|line| !line.starts_with("error (ipc)"))
            .map(Value::String)
            .collect();
        let mut got = serde_json::Map::new();
        got.insert(key.into(), value);
        got.insert("events".into(), self.told(&Value::Array(events)));
        got.insert("opened".into(), self.told(&json!(opened)));
        got.insert("log".into(), self.told(&Value::Array(log)));
        let tree = self.listing();
        let tree_text = tree.to_string();
        if tree_text != self.last_tree {
            got.insert("tree".into(), tree);
        }
        self.last_tree = tree_text;
        self.steps.push(Value::Object(got));
    }
}

/// The TypeScript's names in V8's texts, and the launcher's bundle's (release/app/dist/main/app.js), which the
/// Electron launcher runs and setup.rs gives.
const BUNDLE_NAMES: [(&str, &str); 6] = [
    ("files.map is not a function", "e.map is not a function"),
    ("items.map is not a function", "e.map is not a function"),
    ("ids is not iterable", "e is not iterable"),
    ("property 'names' of 'request' as", "property 'names' of 'e' as"),
    ("request.items.map is not a function", "e.items.map is not a function"),
    ("TypeError: items.map is not a function\"", "TypeError: o.map is not a function\""),
];

/// Numbers as doubles (the golden's 5 and the port's 5.0 are one value).
fn norm(v: Value) -> Value {
    match v {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => Value::Array(a.into_iter().map(norm).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, norm(v))).collect()),
        other => other,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_channel_takes_any_payload_as_setup_ts_does() {
    let text = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json.gz")).unwrap();
    let mut json = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(&text[..]), &mut json).unwrap();
    let golden: Value = serde_json::from_str(&json).unwrap();
    std::env::set_var("TZ", golden["zone"].as_str().unwrap());
    let tmp = tempfile::Builder::new().prefix("payload-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let bin = join(&[&dir, "bin"]);
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in"), join(&[&bin, "Dolphin.exe"])).unwrap();
    write(&join(&[&bin, "template", "Config", "Dolphin.ini"]), "[General]\n");
    let host = Arc::new(Host::default());
    {
        let mut env = host.env.lock().unwrap();
        env.insert("PPO_DOLPHIN_PATH".into(), join(&[&bin, "Dolphin.exe"]));
        env.insert("PPO_DOLPHIN_USER_TEMPLATE".into(), join(&[&bin, "template"]));
    }
    let app = AppInfo::for_tests(&dir);
    let recorded = RecordedEvents::new();
    let settings = SettingsManager::new(&app, Events::new(recorded.clone())).unwrap();
    let manager = DolphinManager::new(settings, app, host.clone());
    const STAND_IN: Scope = Scope::new("stand-in");
    manager.set_test_hooks(TestHooks {
        install_dolphin: Some(Arc::new(|t| {
            STAND_IN.info(format!("installDolphin {}", t.js_string()));
            async { Ok(()) }.boxed()
        })),
        bundled_dolphin_ready: Some(Arc::new(|| {
            STAND_IN.info("bundledDolphinReady");
            async {}.boxed()
        })),
        pplus_versions_fetch: Some(Arc::new(Offline)),
        ..TestHooks::default()
    });
    let mut registry = Registry::new();
    let log = ppo_core::log::capture();
    let _returned: DolphinManager = setup(&mut registry, Events::new(recorded.clone()), manager.clone(), host.clone());
    log.take();
    recorded.take();
    write(&join(&[&dir, "none.brep"]), "not a replay");

    let mut r = Run { dir, host, log, registry, recorded, manager, steps: Vec::new(), last_tree: String::new() };
    let steps = golden["steps"].as_array().unwrap();
    r.last_tree = r.listing().to_string();
    assert_eq!(r.last_tree, steps[0]["tree"].to_string(), "the scratch folder at the start");
    for step in &steps[1..] {
        r.invoke(step).await;
    }
    let mut wrong = Vec::new();
    for (i, (got, want)) in r.steps.iter().zip(&steps[1..]).enumerate() {
        let mut expected = serde_json::Map::new();
        for key in ["result", "error", "events", "opened", "log", "tree"] {
            if let Some(v) = want.get(key) {
                expected.insert(key.into(), v.clone());
            }
        }
        let got = without_zone_names(&norm(got.clone()).to_string());
        let mut expected = without_zone_names(&norm(Value::Object(expected)).to_string());
        for (source, bundle) in BUNDLE_NAMES {
            // (renderHighlights' `items` is the bundle's `o`; playHighlights' is `e`.)
            if want["channel"] == "renderHighlights" && source.starts_with("items.map") {
                continue;
            }
            expected = expected.replace(source, bundle);
        }
        if got != expected {
            wrong.push(format!("step {} {} {}:\n   got: {got}\n  want: {expected}", i + 1, want["channel"], want["name"]));
        }
    }
    assert!(wrong.is_empty(), "{} of {} differ:\n{}", wrong.len(), steps.len() - 1, wrong.join("\n"));
}
