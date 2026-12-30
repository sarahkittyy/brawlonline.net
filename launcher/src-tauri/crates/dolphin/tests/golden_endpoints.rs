//! tests/golden/endpoints.json, recorded reference data, replayed on setup.rs: every channel invoked with the recorded
//! payloads, stand-ins and scratch folder gives the recorded answers as the bridge sends them (or the rejection's
//! text), events sent to the windows, folders opened, log lines and files. One test in a binary of its own: it
//! collects the process's log.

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
}

impl Run {
    fn at(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dir.as_str()];
        all.extend_from_slice(parts);
        join(&all)
    }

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

    async fn invoke_until(&mut self, channel: &str, payload: Value, settle: impl Fn(&DolphinManager) -> bool) {
        let answer = self.registry.invoke(channel, payload.clone()).expect("a handler").await;
        let (key, value) = match answer {
            Ok(v) => ("result", self.told(&v)),
            Err(err) => ("error", json!(self.scrub(&err.js_string()))),
        };
        for _ in 0..400 {
            if settle(&self.manager) {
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
        let mut step = serde_json::Map::new();
        step.insert("channel".into(), json!(channel));
        step.insert("payload".into(), self.told(&payload));
        step.insert(key.into(), value);
        step.insert("events".into(), self.told(&Value::Array(events)));
        step.insert("opened".into(), self.told(&json!(opened)));
        step.insert("log".into(), self.told(&Value::Array(log)));
        step.insert("tree".into(), self.listing());
        self.steps.push(Value::Object(step));
    }

    async fn invoke(&mut self, channel: &str, payload: Value) {
        self.invoke_until(channel, payload, |_| true).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_channel_answers_as_recorded() {
    let golden: Value =
        serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/golden/{}", env!("CARGO_MANIFEST_DIR"), ppo_common::testing::platform_golden("endpoints.json"))).unwrap())
            .unwrap();
    let tmp = tempfile::Builder::new().prefix("endpoints-").tempdir().unwrap();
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
    // A move sets the Dolphins up again in the new folder, which gets Project+'s files (a download): these two stand
    // in, as in the recording, and say in the log that they were called.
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
    // (setup gives the manager back.)
    let _returned: DolphinManager = setup(&mut registry, Events::new(recorded.clone()), manager.clone(), host.clone());
    log.take();
    recorded.take();

    let mut want_channels: Vec<String> =
        golden["steps"][0]["channels"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_owned()).collect();
    want_channels.sort();
    assert_eq!(registry.channels(), want_channels);
    assert_eq!(golden["steps"][0]["returned"], json!(["dolphinManager"]));

    let mut r = Run { dir, host, log, registry, recorded, manager, steps: Vec::new() };

    for dolphin_type in ["netplay", "playback"] {
        r.invoke("getDolphinPaths", json!({ "dolphinType": dolphin_type })).await;
    }
    r.invoke("openDolphinSettingsFolder", json!({ "dolphinType": "netplay" })).await;
    r.invoke("openDolphinSettingsFolder", json!({ "dolphinType": "playback" })).await;
    r.invoke("getDolphinPaths", json!({ "dolphinType": "nonsense" })).await;
    r.invoke("getDolphinPaths", json!({})).await;
    r.invoke("getDolphinPaths", json!({ "dolphinType": 5 })).await;
    r.invoke("openDolphinSettingsFolder", json!({ "dolphinType": "nonsense" })).await;

    let key = json!({ "uid": "u1", "playKey": "k1", "connectCode": "AB#1", "displayName": "Ab" });
    r.invoke("checkPlayKeyExists", json!({ "key": key })).await;
    r.invoke("storePlayKeyFile", json!({ "key": key })).await;
    r.invoke("checkPlayKeyExists", json!({ "key": key })).await;
    r.invoke("checkPlayKeyExists", json!({ "key": { "displayName": "Ab", "connectCode": "AB#1", "playKey": "k1", "uid": "u1" } }))
        .await;
    r.invoke("checkPlayKeyExists", json!({ "key": { "uid": "u1", "playKey": "k2", "connectCode": "AB#1", "displayName": "Ab" } }))
        .await;
    r.invoke("checkPlayKeyExists", json!({ "key": [1, 2] })).await;
    r.invoke("removePlayKeyFile", json!({})).await;
    r.invoke("checkPlayKeyExists", json!({ "key": key })).await;
    r.invoke("removePlayKeyFile", json!({})).await;
    // A play key file that is no JSON: V8's SyntaxError in the log.
    for text in [r#"{"uid": "u1","#, "", "\u{FEFF}{}", r#"{"uid": 1e999}"#] {
        write(&join(&[&r.manager.netplay_online_dir(), "user.json"]), text);
        r.invoke("checkPlayKeyExists", json!({ "key": key })).await;
    }
    r.invoke("removePlayKeyFile", json!({})).await;

    r.invoke("moveMainFolder", json!({ "folder": r.at(&["Main"]) })).await;
    r.invoke("moveMainFolder", json!({ "folder": r.at(&["Main"]) })).await;
    write(&r.at(&["a file"]), "x");
    r.invoke("moveMainFolder", json!({ "folder": r.at(&["a file"]) })).await;

    write(&r.at(&["none.brep"]), "not a replay");
    r.invoke("playHighlights", json!({ "items": [], "commandId": "c2", "updateOnly": true })).await;
    let item = json!({ "path": r.at(&["none.brep"]), "startFrame": 10, "endFrame": 200 });
    r.invoke("playHighlights", json!({ "items": [item], "commandId": "c3", "updateOnly": true })).await;
    r.invoke("renderHighlights", json!({ "request": { "items": [], "names": [], "music": true, "combo": false } })).await;
    r.invoke(
        "renderHighlights",
        json!({
            "request": { "items": [item], "names": ["clip"], "music": false, "combo": false, "wholeMatch": true },
            "choice": "current",
        }),
    )
    .await;
    // No names: the render queue's safeFileName of undefined throws, before anything is queued or played.
    r.invoke(
        "renderHighlights",
        json!({ "request": { "items": [item], "names": [], "music": false, "combo": false }, "choice": "current" }),
    )
    .await;
    r.invoke("renderHighlights", json!({ "request": { "items": [item], "names": [], "music": true, "combo": true }, "choice": "current" }))
        .await;
    r.invoke("setPlaybackOverlay", json!({ "overlay": { "accent": "#12abef", "clip": "#ef5412", "toasts": [] } })).await;
    r.invoke("setPlaybackOverlay", json!({ "overlay": null })).await;
    r.invoke("setPlaybackOverlay", json!({ "overlay": { "accent": "#12abef" } })).await;
    r.invoke("setPlaybackOverlay", json!({ "overlay": { "toasts": [], "mine": 1 } })).await;
    r.invoke("setPlaybackOverlay", json!({})).await;
    r.invoke("getRenderJobs", json!({})).await;
    r.invoke("cancelRender", json!({ "jobId": "nope" })).await;
    r.invoke("findMissingDlls", json!({ "dolphinType": "netplay" })).await;
    r.invoke("findMissingDlls", json!({ "dolphinType": "nonsense" })).await;

    r.invoke("getPPlusVersions", json!({})).await;
    r.invoke("removePPlusRelease", json!({ "release": "2.3" })).await;
    r.invoke("removeProjectPlus", json!({})).await;
    r.invoke("closeNetplayIfIdle", json!({})).await;
    r.invoke("prepareSearchGames", json!({ "ids": [] })).await;
    r.invoke("prepareSearchGames", json!({ "ids": ["pplus", "nothing"], "looks": { "pplus": { "color": "#fff" } } })).await;
    r.invoke("gameSwitchRequest", json!({})).await;
    r.invoke("closeNetplayForSwitch", json!({})).await;
    r.invoke("netplayFocused", json!({})).await;

    r.invoke("joinRoomInGame", json!({ "code": "not a code" })).await;
    r.invoke("joinRoomInGame", json!({ "code": "AB#1" })).await;
    r.invoke("prepareRoomLaunch", json!({ "code": "AB#1", "ruleset": "BCDFGH", "visibility": "private" })).await;
    let request_file = join(&[&r.manager.netplay_online_dir(), "join-room.json"]);
    let id = match std::fs::read_to_string(&request_file) {
        Ok(text) => serde_json::from_str::<Value>(&text).unwrap()["id"].clone(),
        Err(_) => json!("none"),
    };
    r.invoke("prepareRoomLaunch", json!({ "code": "bad" })).await;
    r.invoke("cancelRoomLaunch", json!({ "id": "someone else's" })).await;
    r.invoke("cancelRoomLaunch", json!({ "id": id })).await;
    r.invoke("prepareRoomLaunch", json!({ "code": "AB#12" })).await;
    r.invoke("cancelRoomLaunch", json!({ "id": "" })).await;

    r.invoke("getChatKey", json!({})).await;
    r.invoke("setChatKey", json!({ "press": { "code": "KeyT", "key": "t" } })).await;
    r.invoke("getChatKey", json!({})).await;
    r.invoke("setChatKey", json!({ "press": { "code": "Enter", "key": "Enter", "shiftKey": true } })).await;
    r.invoke("setChatKey", json!({ "press": { "code": "", "key": "" } })).await;
    r.invoke("installRosetta", json!({})).await;

    // Configure: the stand-in as the netplay Dolphin, until it closes.
    r.invoke_until("configureDolphin", json!({ "dolphinType": "netplay" }), |m| !m.is_netplay_running()).await;
    r.invoke("closeNetplayIfIdle", json!({})).await;
    r.invoke("configureDolphin", json!({ "dolphinType": "nonsense" })).await;
    r.invoke("configureDolphin", json!({})).await;

    r.invoke("downloadDolphin", json!({ "dolphinType": "netplay" })).await;
    r.invoke("softResetDolphin", json!({ "dolphinType": "playback" })).await;
    r.invoke("hardResetDolphin", json!({ "dolphinType": "playback" })).await;
    // A dolphinType that is neither, or none: passed on to the manager, and carried by its events.
    r.invoke("downloadDolphin", json!({ "dolphinType": "nonsense" })).await;
    r.invoke("downloadDolphin", json!({})).await;
    r.invoke("softResetDolphin", json!({ "dolphinType": "nonsense" })).await;
    r.invoke("hardResetDolphin", json!({ "dolphinType": 5 })).await;
    r.invoke("softResetDolphin", json!({})).await;
    r.invoke("hardResetDolphin", json!({ "dolphinType": [1, null] })).await;
    let none = r.at(&["none.brep"]);
    r.invoke("viewSlpReplay", json!({ "files": [{ "path": none }] })).await;
    r.invoke("launchNetplayDolphin", json!({ "bootGame": true })).await;

    // The Brawl Online folder moved with Project+ in it.
    let netplay = r.manager.netplay_folder();
    write(&join(&[&netplay, "User", "Wii", "sd.raw"]), "the card");
    write(&join(&[&netplay, "User", "Launcher", "Project+ Netplay Launcher.dol"]), "netplay dol");
    write(&join(&[&netplay, "User", "Launcher", "Project+ Offline Launcher.dol"]), "offline dol");
    write(&join(&[&netplay, "pplus", "pplus.json"]), r#"{"version":"v3.2.1"}"#);
    write(&join(&[&netplay, "pplus", "NetplaySave", "title", "00010000", "52534245", "data", "autosv0.bin"]), "save");
    r.invoke("moveMainFolder", json!({ "folder": r.at(&["With P+"]) })).await;
    r.invoke("getDolphinPaths", json!({ "dolphinType": "netplay" })).await;

    let want = &golden["steps"].as_array().unwrap()[1..];
    assert_eq!(r.steps.len(), want.len());
    let mut wrong = Vec::new();
    for (got, want) in r.steps.iter().zip(want) {
        for key in ["payload", "result", "error", "events", "opened", "log", "tree"] {
            if !same_json(got.get(key), want.get(key)) {
                wrong.push(format!("step {}, {key}:\n  got  {:?}\n  want {:?}", want["channel"], got.get(key), want.get(key)));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Equal values with their keys in the same order (serde_json's `Map` equality ignores the order;
/// the page and the files get the keys in the order they are written).
fn same_json(got: Option<&Value>, want: Option<&Value>) -> bool {
    got == want && got.map(Value::to_string) == want.map(Value::to_string)
}
