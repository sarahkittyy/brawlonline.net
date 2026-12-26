//! tests/golden/launch.json, recorded reference data, replayed on the manager: the launch paths on a made-up
//! installed Project+ v3.2.1 with the stand-in as both Dolphins give the recorded answers or errors, events, log
//! lines, message boxes, settings, files (a FAT card as its files) and the stand-in's command line, BRAWL_ONLINE_*
//! environment and working folder.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_brawl_assets::fat32::FatImage;
use ppo_brawl_assets::fat32_writer::Fat32Volume;
use ppo_brawl_assets::testing::fat_image::{make_empty_fat32_image, EmptyFat32};
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{DolphinHost, DolphinManager, MessageBoxOptions};
use ppo_dolphin_base::render_queue::{RenderJob, RenderJobPiece};
use ppo_common::fetch_error::JsError;
use ppo_emissary::emissary::{EmissaryOptions, EmissaryRecomp};
use ppo_emissary::fetch::{Fetch, FetchInit, Response as FetchResponse};
use ppo_ipc::{Events, RecordedEvents};
use ppo_settings::SettingsManager;
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Host {
    env: Mutex<HashMap<String, String>>,
    answers: Mutex<VecDeque<u32>>,
    dialogs: Mutex<Vec<Value>>,
}

impl DolphinHost for Host {
    fn env(&self, name: &str) -> Option<String> {
        self.env.lock().unwrap().get(name).cloned()
    }

    fn show_message_box(&self, o: MessageBoxOptions) -> BoxFuture<'static, u32> {
        // (As the recording has the options object: `title` only when given.)
        let mut d = serde_json::Map::new();
        d.insert("type".into(), json!(o.kind));
        d.insert("buttons".into(), json!(o.buttons));
        d.insert("defaultId".into(), json!(o.default_id));
        d.insert("cancelId".into(), json!(o.cancel_id));
        if let Some(title) = o.title {
            d.insert("title".into(), json!(title));
        }
        d.insert("message".into(), json!(o.message));
        d.insert("detail".into(), json!(o.detail));
        self.dialogs.lock().unwrap().push(Value::Object(d));
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or(0);
        async move { answer }.boxed()
    }
}

const SETTING_KEYS: [&str; 6] = ["rootSlpPath", "isoPath", "enableMusic", "disableChat", "potatoMode", "enableNetplayReplays"];

struct Run {
    dir: String,
    host: Arc<Host>,
    log: Arc<ppo_core::log::Captured>,
    manager: DolphinManager,
    settings: SettingsManager,
    events: Arc<Mutex<Vec<Value>>>,
    /// Every log line since the step began (for waits).
    lines: Vec<String>,
    calls: Arc<Mutex<Vec<String>>>,
    steps: Vec<Value>,
}

fn write(p: &str, content: &str) {
    std::fs::create_dir_all(Path::new(p).parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

type Outcome = Result<Value, ppo_dolphin_install::InstallError>;

fn card_files(file: &Path, scrub: &dyn Fn(&str) -> String) -> Option<Vec<Value>> {
    let mut image = FatImage::open(file).ok()?;
    fn walk(image: &mut FatImage, d: &str, out: &mut Vec<Value>, scrub: &dyn Fn(&str) -> String) {
        let mut entries: Vec<_> = image.readdir(d).unwrap().into_iter().filter(|e| e.name != "." && e.name != "..").collect();
        entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
        for e in entries {
            let p = format!("{}/{}", if d == "/" { "" } else { d }, e.name);
            if e.is_directory {
                out.push(json!([format!("{p}/")]));
                walk(image, &p, out, scrub);
            } else {
                let data = image.read_file(&p).unwrap();
                out.push(json!([p, scrub(&String::from_utf8_lossy(&data))]));
            }
        }
    }
    let mut out = Vec::new();
    walk(&mut image, "/", &mut out, scrub);
    image.close().unwrap();
    Some(out)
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
        let s = s.replace(escaped, "<tmp>").replace(&self.dir, "<tmp>").replace(&self.dir.replace('\\', "/"), "<tmp>");
        let s = Regex::new("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap().replace_all(&s, "<uuid>");
        let s = Regex::new(r"\b\d+ ms\b").unwrap().replace_all(&s, "N ms");
        let s = Regex::new(r"\b\d+\.\d s\b").unwrap().replace_all(&s, "N s");
        let s = Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z").unwrap().replace_all(&s, "<time>");
        let s = Regex::new(r"\d{4}-\d{2}-\d{2}-\d{6}").unwrap().replace_all(&s, "<date>");
        let s = Regex::new("playback-comms-[0-9a-f]{24}").unwrap().replace_all(&s, "playback-comms-<id>");
        let s = Regex::new(r"render-[0-9a-z]+-(\d+)").unwrap().replace_all(&s, "render-<t>-$1");
        // (The instance's random commandId, base-36 digits of a random number; the steps' own ids are shorter.)
        Regex::new(r#"(\\?"commandId\\?":\s*\\?")[0-9a-z]{8,}(\\?")"#).unwrap().replace_all(&s, "$1<random>$2").into_owned()
    }

    /// What reaches the page (an answer, an event) as the bridge has it: a key whose value is `undefined`
    /// stays (`{"$ppo": "undefined"}`), as in the golden file's bridge-form answers and events.
    fn told_page(&self, v: &Value) -> Value {
        serde_json::from_str(&self.scrub(&serde_json::to_string(v).unwrap())).unwrap()
    }

    fn told(&self, v: &Value) -> Value {
        /// `JSON.stringify` drops a key whose value is `undefined` (the bridge's `{"$ppo": "undefined"}`).
        fn drop_undefined(v: &mut Value) {
            match v {
                Value::Object(map) => {
                    map.retain(|_, v| *v != json!({ "$ppo": "undefined" }));
                    map.values_mut().for_each(drop_undefined);
                }
                Value::Array(items) => items.iter_mut().for_each(drop_undefined),
                _ => {}
            }
        }
        let mut v = self.told_page(v);
        drop_undefined(&mut v);
        v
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
                if e.file_type().unwrap().is_symlink() {
                    // (A link or junction, as EmissaryRecomp's Brawl save is: not followed.)
                    out.push(json!([run.scrub(&p), { "link": true }]));
                } else if e.file_type().unwrap().is_dir() {
                    if p != "userData" {
                        out.push(json!([format!("{p}/")]));
                    }
                    walk(run, &e.path(), &p, out);
                } else if name.ends_with(".exe") {
                    out.push(json!([run.scrub(&p), "<binary>"]));
                } else {
                    let card = if name.ends_with(".raw") { card_files(&e.path(), &|s| run.scrub(s)) } else { None };
                    let content = match card {
                        Some(card) => json!({ "card": card }),
                        None => json!(run.scrub(&String::from_utf8_lossy(&std::fs::read(e.path()).unwrap()))),
                    };
                    out.push(json!([run.scrub(&p), content]));
                }
            }
        }
        let mut out = Vec::new();
        walk(self, Path::new(&self.dir), "", &mut out);
        Value::Array(out)
    }

    fn take_log(&mut self) {
        for line in self.log.take() {
            self.lines.push(format!("{} ({}): {}", line.level.name(), line.scope, line.text));
        }
    }

    fn record(&mut self, name: &str, outcome: Outcome) {
        let mut step = serde_json::Map::new();
        step.insert("step".into(), json!(name));
        match outcome {
            Ok(v) => step.insert("result".into(), self.told_page(&v)),
            Err(e) => step.insert("error".into(), json!({ "name": e.name(), "message": self.scrub(&e.message) })),
        };
        let events = Value::Array(std::mem::take(&mut *self.events.lock().unwrap()));
        step.insert("events".into(), self.told_page(&events));
        self.take_log();
        let log: Vec<Value> = std::mem::take(&mut self.lines).into_iter().map(Value::String).collect();
        step.insert("log".into(), self.told(&Value::Array(log)));
        let dialogs = Value::Array(std::mem::take(&mut *self.host.dialogs.lock().unwrap()));
        step.insert("dialogs".into(), self.told(&dialogs));
        let calls = json!(std::mem::take(&mut *self.calls.lock().unwrap()));
        step.insert("calls".into(), self.told(&calls));
        let value = self.settings.get_value();
        let settings: serde_json::Map<String, Value> =
            SETTING_KEYS.iter().map(|k| (k.to_string(), value["settings"].get(*k).cloned().unwrap_or(Value::Null))).collect();
        step.insert("settings".into(), self.told(&Value::Object(settings)));
        step.insert("tree".into(), self.listing());
        self.steps.push(Value::Object(step));
    }

    /// Waits until `check` holds, a minute at most.
    async fn until(&mut self, check: impl Fn(&Run) -> bool) {
        for _ in 0..2400 {
            self.take_log();
            if check(self) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn of_type(&self, t: &str) -> Vec<Value> {
        self.events.lock().unwrap().iter().filter(|e| e["type"] == t).cloned().collect()
    }

    /// A CLOSED event came, and a playback Dolphin's comm files are gone (its own close handler deletes them after).
    fn closed(&self) -> bool {
        let left = std::fs::read_dir(self.at(&["userData", "temp"]))
            .is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("playback-comms-")));
        !self.of_type("CLOSED").is_empty() && !left
    }

    /// Whether the playback comm file (`userData/temp/playback-comms-*.json`) has all these texts.
    fn comm_has(&self, texts: &[&str]) -> bool {
        let Ok(entries) = std::fs::read_dir(self.at(&["userData", "temp"])) else { return false };
        let name = Regex::new(r"^playback-comms-[0-9a-f]+\.json$").unwrap();
        entries.flatten().filter(|e| name.is_match(&e.file_name().to_string_lossy())).any(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            texts.iter().all(|t| text.contains(t))
        })
    }

    fn status_of(&self, id: &str) -> bool {
        self.of_type("PLAYBACK_STATUS").iter().any(|e| e["status"]["commandId"] == id)
    }

    /// The stand-in's arguments for its next start.
    fn stand_in(&self, args: &[&str]) {
        let out = self.at(&["bin", "run.json"]);
        let mut all = vec!["--version", "0.1.0", "--out", &out];
        all.extend_from_slice(args);
        write(&self.at(&["bin", "stand-in.args"]), &all.join("\n"));
    }

    /// How the stand-in was started last (and that file gone).
    async fn ran(&mut self) -> Value {
        let file = self.at(&["bin", "run.json"]);
        let f = file.clone();
        // (Whole: the file is there, empty, before the stand-in has written it.)
        self.until(move |_| std::fs::read_to_string(&f).is_ok_and(|text| serde_json::from_str::<Value>(&text).is_ok())).await;
        let run: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        std::fs::remove_file(&file).unwrap();
        let env: Vec<Value> =
            run["env"].as_array().unwrap().iter().filter(|e| e[0].as_str().unwrap().starts_with("BRAWL_ONLINE")).cloned().collect();
        let own = std::env::current_dir().unwrap().to_string_lossy().into_owned();
        let cwd = if run["cwd"] == own.as_str() { json!("<own>") } else { run["cwd"].clone() };
        json!({ "argv": run["argv"], "env": env, "cwd": cwd, "cmdline": run["cmdline"] })
    }

    fn state(&self) -> Value {
        json!({
            "running": self.manager.is_netplay_running(),
            "busy": self.manager.is_busy(),
            "message": self.manager.netplay_open_message(),
        })
    }

    fn merged(&self, a: Value) -> Value {
        let mut a = a;
        if let (Value::Object(a), Value::Object(b)) = (&mut a, self.state()) {
            a.extend(b);
        }
        a
    }

    /// A fresh scratch folder (but the stand-in), Settings and manager, with Project+ v3.2.1 installed.
    async fn installed(&mut self) {
        for e in std::fs::read_dir(&self.dir).unwrap() {
            let e = e.unwrap();
            if e.file_name() != "bin" {
                let p = e.path();
                if p.is_dir() {
                    std::fs::remove_dir_all(p).unwrap();
                } else {
                    std::fs::remove_file(p).unwrap();
                }
            }
        }
        let app = AppInfo::for_tests(&self.dir);
        self.settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
        self.manager = DolphinManager::new(self.settings.clone(), app, self.host.clone());
        let events = self.events.clone();
        std::mem::forget(self.manager.subscribe(move |e| events.lock().unwrap().push(serde_json::to_value(e).unwrap())));
        let exe = self.at(&["bin", "Dolphin.exe"]);
        self.settings.update_setting("netplayDolphinPath", &exe).await.unwrap();
        self.settings.update_setting("playbackDolphinPath", &exe).await.unwrap();
        let netplay = self.at(&["userData", "netplay"]);
        let card = join(&[&netplay, "User", "Wii", "sd.raw"]);
        std::fs::create_dir_all(Path::new(&card).parent().unwrap()).unwrap();
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file("/Project+/pf/info.txt", b"Project+ v3.2.1").unwrap();
        vol.close().unwrap();
        write(&join(&[&netplay, "User", "Launcher", "Project+ Netplay Launcher.dol"]), "netplay dol");
        write(&join(&[&netplay, "User", "Launcher", "Project+ Offline Launcher.dol"]), "offline dol");
        write(&join(&[&netplay, "pplus", "pplus.json"]), r#"{"version":"v3.2.1"}"#);
        let save = join(&[&netplay, "pplus", "NetplaySave", "title", "00010000", "52534245", "data"]);
        write(&join(&[&save, "banner.bin"]), &"b".repeat(0x72a0));
        write(&join(&[&save, "autosv0.bin"]), "save");
        write(&self.at(&["disc.iso"]), "disc");
        self.log.take();
        self.lines.clear();
        self.events.lock().unwrap().clear();
    }

    async fn set(&self, key: &str, value: Value) {
        self.settings.update_setting(key, value).await.unwrap();
    }
}

/// The stand-in lingering on `go` goes; the step waits for its CLOSED event.
async fn close(r: &mut Run, name: &str, go: String) {
    write(&go, "x");
    r.until(|r| r.closed()).await;
    std::fs::remove_file(&go).unwrap();
    let o = Ok(r.state());
    r.record(name, o);
}

async fn play(r: &mut Run) {
    r.installed().await;
    let go = r.at(&["bin", "go-play"]);
    r.stand_in(&["--linger", &go]);
    let m = r.manager.clone();
    let o = m.launch_netplay_dolphin(Some(true)).await.map(|v| json!(v));
    r.record("play: no disc set", o);
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    let o = m.launch_netplay_dolphin(Some(true)).await;
    let o = match o {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: the game starts", o);
    let o = m.launch_netplay_dolphin(Some(true)).await.map(|v| json!(v));
    r.record("play: again while it starts", o);
    close(r, "play: it closes", go.clone()).await;

    r.set("launchGameOnPlay", json!(true)).await;
    r.set("enableMusic", json!(false)).await;
    r.set("disableChat", json!(true)).await;
    r.set("potatoMode", json!(true)).await;
    r.set("enableRankDisplay", json!(true)).await;
    r.set("redFlashLCancel", json!(true)).await;
    r.set("inputDelay", json!(5)).await;
    r.set("quickChat", json!(["gg", "one more?"])).await;
    r.set("inputDisplay", json!({ "enabled": true, "x": 12, "y": 34, "width": 200 })).await;
    {
        let mut env = r.host.env.lock().unwrap();
        env.insert("PPO_HARNESS_PORT".into(), "20817".into());
        env.insert("PPO_DOLPHIN_EXTRA_ARGS".into(), r#"["-C","Dolphin.Core.Extra=1"]"#.into());
    }
    let o = match m.launch_netplay_dolphin(None).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: the Play button's setting, the settings and test mode", o);
    close(r, "play: it closes again", go.clone()).await;
    {
        let mut env = r.host.env.lock().unwrap();
        env.remove("PPO_HARNESS_PORT");
        env.remove("PPO_DOLPHIN_EXTRA_ARGS");
    }

    r.set("launchGameOnPlay", json!(false)).await;
    let o = match m.launch_netplay_dolphin(None).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: Dolphin without the game", o);
    close(r, "play: Dolphin without the game closes", go.clone()).await;

    // The launcher quits with the game open: its exit lines come before the quit's last line, also
    // when the close listener is slow between taking the instance out and logging them (here it
    // waits 400 ms there, while the quit looks every 100 ms whether the game is gone).
    r.set("launchGameOnPlay", json!(true)).await;
    let online = m.netplay_online_dir();
    r.stand_in(&["--online", &online, "--answer", "closing"]);
    let o = match m.launch_netplay_dolphin(None).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: the game open when the launcher quits", o);
    m.set_test_hooks(ppo_dolphin::manager::TestHooks {
        netplay_exit_lines: Some(Arc::new(|| tokio::time::sleep(Duration::from_millis(400)).boxed())),
        ..Default::default()
    });
    let o = m.close_netplay_for_quit().await;
    r.until(|r| r.closed()).await;
    m.set_test_hooks(ppo_dolphin::manager::TestHooks::default());
    let o = o.map(|()| r.state());
    r.record("play: the launcher quits", o);
    r.set("launchGameOnPlay", json!(false)).await;

    write(&r.at(&["userData", "netplay", "User", "Logs", "dolphin.log"]), "the crashed run");
    r.stand_in(&["--exit", "3221225477"]);
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            r.until(|r| r.closed()).await;
            r.until(|r| r.lines.iter().any(|l| l.contains("Kept the crashed run's log"))).await;
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: a crash with a Windows code past 2^31", o);
}

fn comm(v: Value) -> serde_json::Map<String, Value> {
    let Value::Object(map) = v else { unreachable!() };
    map
}

async fn playback(r: &mut Run) {
    r.installed().await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    r.manager.set_replay_marks(Some(Arc::new(|replays: Vec<String>| {
        // The marks as the replays module makes them, handed over as the app's adapter does (through
        // their JSON).
        let marks = replays
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let i = i as f64;
                let mark = ppo_replays::highlights::replay_marks::PlaybackMark { path: p.clone(), start_frame: 10.0 * i, end_frame: 10.0 * i + 5.0, position: 0 };
                serde_json::from_value(serde_json::to_value(&mark).unwrap()).unwrap()
            })
            .collect();
        async move { Ok(marks) }.boxed()
    })));
    let go = r.at(&["bin", "go-playback"]);
    r.stand_in(&["--play", &go]);
    let m = r.manager.clone();
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c1" })), None, None).await {
        Ok(()) => {
            let run = r.ran().await;
            r.until(|r| r.status_of("c1") && r.comm_has(&["\"c1\"", "\"marks\""])).await;
            Ok(json!({ "run": run, "open": m.is_playback_open("p1"), "busy": m.is_busy() }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: a replay with a disc", o);
    let queue = json!([
        { "path": r.at(&["a.brep"]), "startFrame": 0, "endFrame": 100 },
        { "path": r.at(&["b.brep"]), "startFrame": 0, "endFrame": 100 },
    ]);
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "queue", "queue": queue, "commandId": "c2" })), None, None).await {
        Ok(()) => {
            r.until(|r| r.status_of("c2") && r.comm_has(&["\"c2\"", "\"marks\""])).await;
            Ok(json!({ "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: two replays in the same Dolphin", o);
    m.set_playback_overlay_undefined().await;
    m.set_playback_overlay(None).await;
    r.record("playback: an overlay of undefined, then of null", Ok(json!({ "open": m.is_playback_open("p1") })));
    write(&go, "x");
    r.until(|r| r.closed()).await;
    std::fs::remove_file(&go).unwrap();
    let o = Ok(json!({ "open": m.is_playback_open("p1"), "busy": m.is_busy() }));
    r.record("playback: it closes", o);
    // A request without a commandId: play gives it a random one (scrubbed), which the stars use.
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]) })), None, None).await {
        Ok(()) => {
            let run = r.ran().await;
            r.until(|r| !r.of_type("PLAYBACK_STATUS").is_empty() && r.comm_has(&["\"commandId\"", "\"marks\""])).await;
            Ok(json!({ "run": run, "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: a replay without a commandId", o);
    write(&go, "x");
    r.until(|r| r.closed()).await;
    std::fs::remove_file(&go).unwrap();
    let o = Ok(json!({ "open": m.is_playback_open("p1"), "busy": m.is_busy() }));
    r.record("playback: it closes again", o);

    // (No stars from here: their write and play anyway's race for the comm file, in either order.)
    m.set_replay_marks(None);
    r.stand_in(&["--play", &go, "--refuse", "Recorded on Project+ v3.0."]);
    r.host.answers.lock().unwrap().push_back(0);
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c3" })), None, None).await {
        Ok(()) => {
            r.ran().await;
            r.until(|r| r.status_of("c3+anyway") && r.comm_has(&["\"c3+anyway\""])).await;
            Ok(json!({ "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: played anyway", o);
    r.host.answers.lock().unwrap().push_back(1);
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c4" })), None, None).await {
        Ok(()) => {
            let host = r.host.clone();
            r.until(move |r| !host.dialogs.lock().unwrap().is_empty() && r.status_of("c4")).await;
            Ok(json!({ "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: not played anyway", o);
    m.close_playback_dolphin("p1");
    r.until(|r| r.closed()).await;
    let o = Ok(json!({ "open": m.is_playback_open("p1"), "busy": m.is_busy() }));
    r.record("playback: closed by the manager", o);

    // A status file is taken as it was parsed: fields of other types, and a list.
    r.stand_in(&["--play", &go, "--status", r#"{"error":7,"commandId":"$id","needsPlayAnyway":"yes","index":"two","state":5}"#]);
    r.host.answers.lock().unwrap().push_back(1);
    let before = r.host.dialogs.lock().unwrap().len();
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c5" })), None, None).await {
        Ok(()) => {
            r.ran().await;
            let host = r.host.clone();
            r.until(move |r| host.dialogs.lock().unwrap().len() > before && r.status_of("c5")).await;
            Ok(json!({ "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: a status whose fields are of other types", o);
    m.close_playback_dolphin("p1");
    r.until(|r| r.closed()).await;
    let o = Ok(json!({ "open": m.is_playback_open("p1"), "busy": m.is_busy() }));
    r.record("playback: closed by the manager again", o);
    r.stand_in(&["--play", &go, "--status", r#"["$id",{"commandId":"$id"}]"#]);
    let o = match m.launch_playback_dolphin("p1", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c6" })), None, None).await {
        Ok(()) => {
            r.ran().await;
            r.until(|r| r.of_type("PLAYBACK_STATUS").iter().any(|e| e["status"].is_array())).await;
            Ok(json!({ "open": m.is_playback_open("p1") }))
        }
        Err(e) => Err(e),
    };
    r.record("playback: a status that is a list", o);
    m.close_playback_dolphin("p1");
    r.until(|r| r.closed()).await;
    let o = Ok(json!({ "open": m.is_playback_open("p1"), "busy": m.is_busy() }));
    r.record("playback: closed by the manager a third time", o);
}

async fn render(r: &mut Run) {
    r.installed().await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    let go = r.at(&["bin", "go-render"]);
    let job = |r: &Run, name: &str| RenderJob {
        name: Some(name.into()),
        music: false,
        play_anyway: false,
        resolution: 720,
        pieces: vec![RenderJobPiece {
            release: None,
            items: vec![serde_json::from_value(json!({ "path": r.at(&["r.brep"]), "startFrame": 60, "endFrame": 300 })).unwrap()],
        }],
        whole_match: None,
    };
    let finished = |r: &Run| {
        let queue = r.manager.renders();
        queue.jobs().iter().all(|j| ["done", "error", "cancelled"].contains(&json!(j.state).as_str().unwrap())) && !queue.busy() && r.closed()
    };
    r.stand_in(&["--play", &go, "--render", "ended"]);
    let added = r.manager.renders().add(vec![job(r, "a clip")]).unwrap();
    let run = r.ran().await;
    r.until(finished).await;
    let o = Ok(json!({ "added": added, "run": run, "jobs": r.manager.renders().jobs(), "open": r.manager.is_playback_open("render") }));
    r.record("render: a job to its end", o);
    r.stand_in(&["--play", &go, "--render", "error"]);
    r.manager.renders().add(vec![job(r, "a failed clip")]).unwrap();
    r.ran().await;
    r.until(finished).await;
    let o = Ok(json!({ "jobs": r.manager.renders().jobs(), "open": r.manager.is_playback_open("render") }));
    r.record("render: a job that fails", o);
    r.stand_in(&["--play", &go, "--render", "error", "--status", r#"{"commandId":"$id","state":"error","error":7}"#]);
    r.manager.renders().add(vec![job(r, "a clip with a number")]).unwrap();
    r.ran().await;
    r.until(finished).await;
    let o = Ok(json!({ "jobs": r.manager.renders().jobs(), "open": r.manager.is_playback_open("render") }));
    r.record("render: a job whose status has a number for its error", o);
}

/// "Play Project+ with: EmissaryRecomp" when it can't play: Dolphin plays, and the answer or the log says why.
async fn emissary_fallbacks(r: &mut Run) {
    r.installed().await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    r.set("playProjectPlusWith", json!("emissary")).await;
    let go = r.at(&["bin", "go-emissary"]);
    r.stand_in(&["--linger", &go]);
    let m = r.manager.clone();
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary: not set up, Dolphin plays", o);
    close(r, "emissary: not set up, Dolphin closes", go.clone()).await;
    let root = r.at(&["userData", "netplay", "emissary-recomp"]);
    m.set_emissary(Arc::new(move || {
        let mut options = EmissaryOptions::new(root.clone(), Arc::new(|| None), Arc::new(|| false), Arc::new(String::new));
        options.platform = Some("aix".into());
        EmissaryRecomp::new(options)
    }));
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary: not made for this computer, Dolphin plays", o);
    close(r, "emissary: not made for this computer, Dolphin closes", go.clone()).await;
    r.stand_in(&["--play", &go]);
    let o = match m.launch_playback_dolphin("p2", comm(json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "e1" })), None, None).await {
        Ok(()) => {
            let run = r.ran().await;
            r.until(|r| !r.of_type("PLAYBACK_STATUS").is_empty()).await;
            Ok(json!({ "run": run, "open": m.is_playback_open("p2") }))
        }
        Err(e) => Err(e),
    };
    r.record("emissary: a replay in Dolphin, not EmissaryRecomp", o);
    close(r, "emissary: the replay's Dolphin closes", go.clone()).await;
}

/// The latest-release answers of emissary_plays: each asked URL told in `calls` as `fetch <url>`, held while
/// `gate` names a file that is not there yet (which it then deletes), answered with `latest`'s release.
struct GitHub {
    calls: Arc<Mutex<Vec<String>>>,
    latest: Arc<Mutex<String>>,
    gate: Arc<Mutex<Option<String>>>,
}

impl Fetch for GitHub {
    fn fetch(&self, url: String, _init: FetchInit) -> BoxFuture<'static, Result<FetchResponse, JsError>> {
        self.calls.lock().unwrap().push(format!("fetch {url}"));
        let gate = self.gate.lock().unwrap().clone();
        let latest = self.latest.lock().unwrap().clone();
        async move {
            if let Some(g) = gate {
                let started = std::time::Instant::now();
                while !Path::new(&g).exists() && started.elapsed() < Duration::from_secs(60) {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                let _ = std::fs::remove_file(&g);
            }
            let name = format!("EmissaryRecomp-{latest}-Windows.zip");
            let body = json!({
                "tag_name": latest,
                "assets": [{
                    "name": name,
                    "size": 10,
                    "browser_download_url": format!("https://github.com/kalomaze/EmissaryRecomp/releases/download/{latest}/{name}"),
                }],
            });
            Ok(FetchResponse::new(200, body.to_string()))
        }
        .boxed()
    }
}

/// "Play Project+ with: EmissaryRecomp" with a ready install made up here (the recording's EmissaryRecomp plays).
async fn emissary_plays(r: &mut Run) {
    r.installed().await;
    // the card's made-up codes are the release's here
    r.manager.set_test_hooks(ppo_dolphin::manager::TestHooks {
        pplus_builds: Some(Arc::new([ppo_dolphin_install::pplus_builds::PPlusBuild {
            release: "v3.2.1".into(),
            published_at: "2026-10-19".into(),
            netplay_gct: ppo_dolphin_install::sd_card::sha256(b"the netplay codes"),
            netboost_gct: None,
            info_version: Some("3.2".into()),
        }])),
        ..Default::default()
    });
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    r.set("playProjectPlusWith", json!("emissary")).await;
    let card = r.at(&["userData", "netplay", "User", "Wii", "sd.raw"]);
    make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
    let mut vol = Fat32Volume::open_with(&card, true).unwrap();
    vol.write_file("/Project+/pf/info.txt", b"Project+ v3.2.1").unwrap();
    vol.write_file("/Project+/NETPLAY.GCT", b"the netplay codes").unwrap();
    vol.write_file("/Project+/gc.txt", b"RSBE01:\r\ncodeliststart = 80570000\r\n").unwrap();
    vol.write_file("/Project+/info.xml", b"<info>\n  <version> 3.2 </version>\n</info>\n").unwrap();
    vol.close().unwrap();
    let root = r.at(&["userData", "netplay", "emissary-recomp"]);
    let disc_time = std::time::UNIX_EPOCH + Duration::from_millis(1_767_225_600_000);
    std::fs::OpenOptions::new().write(true).open(r.at(&["disc.iso"])).unwrap().set_modified(disc_time).unwrap();
    let record = |version: &str| {
        json!({
            "v": 1,
            "version": version,
            "programBytes": 10,
            "installedAt": "2026-01-02T00:00:00.000Z",
            "features": { "readOnlyCard": true, "core": true, "playback": true, "discImages": false, "plusFamily": true },
            "program": "Stand-in.exe",
        })
        .to_string()
    };
    let out = r.at(&["bin", "run.json"]);
    let emissary_args = |version: &str, args: &[&str]| {
        let mut all = vec!["--out", out.as_str()];
        all.extend_from_slice(args);
        write(&join(&[&root, "versions", version, "stand-in.args"]), &all.join("\n"));
    };
    let add_version = |version: &str| {
        std::fs::copy(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in"), join(&[&root, "versions", version, "Stand-in.exe"])).unwrap();
    };
    let go = r.at(&["bin", "go-emissary"]);
    emissary_args("v1.0.0", &["--linger", &go]);
    add_version("v1.0.0");
    write(&join(&[&root, "current.json"]), &record("v1.0.0"));
    let game = json!({
        "v": 1,
        "iso": r.at(&["disc.iso"]),
        "size": 4,
        "mtimeMs": 1_767_225_600_000_i64,
        "bytes": 4,
        "extractedAt": "2026-01-02T00:00:00.000Z",
    });
    write(&join(&[&root, "game.json"]), &game.to_string());
    write(&join(&[&root, "game", "DATA", "sys", "main.dol"]), "the game");
    let latest = Arc::new(Mutex::new("v1.0.0".to_owned()));
    let gate: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    {
        let (root, iso, calls, latest, gate) = (root.clone(), r.at(&["disc.iso"]), r.calls.clone(), latest.clone(), gate.clone());
        r.manager.set_emissary(Arc::new(move || {
            let iso = iso.clone();
            let mut options = EmissaryOptions::new(root.clone(), Arc::new(move || Some(iso.clone())), Arc::new(|| true), Arc::new(String::new));
            options.platform = Some("win32".into());
            options.arch = Some("x64".into());
            let told = calls.clone();
            options.log = Some(Arc::new(move |message: &str| told.lock().unwrap().push(format!("emissary: {message}"))));
            options.fetch = Some(Arc::new(GitHub { calls: calls.clone(), latest: latest.clone(), gate: gate.clone() }));
            EmissaryRecomp::new(options)
        }));
    }
    let m = r.manager.clone();

    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: the game starts", o);
    let o = val(m.launch_netplay_dolphin(Some(true)).await);
    r.record("emissary plays: Play again while it runs", o);
    close(r, "emissary plays: it closes by itself", go.clone()).await;

    let core_log = r.at(&["userData", "netplay", "User", "Logs", "dolphin.log"]);
    write(&core_log, "the crashed run's core log");
    emissary_args("v1.0.0", &["--exit", "3221225477"]);
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            r.until(|r| r.closed() && r.lines.iter().any(|l| l.contains("Kept the EmissaryRecomp run's core log"))).await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: a crash with a Windows code past 2^31", o);
    std::fs::remove_file(&core_log).unwrap();

    emissary_args("v1.0.0", &["--linger", &go]);
    let gate_file = r.at(&["bin", "gate-emissary"]);
    *gate.lock().unwrap() = Some(gate_file.clone());
    let playing = {
        let m = m.clone();
        tokio::spawn(async move { m.launch_netplay_dolphin(Some(true)).await })
    };
    let calls = r.calls.clone();
    r.until(move |_| calls.lock().unwrap().iter().any(|c| c.starts_with("fetch"))).await;
    let o = match m.close_netplay_for_brawlback(None).await {
        Ok(()) => {
            let closed_first = r.state();
            write(&gate_file, "x");
            match playing.await.unwrap() {
                Ok(result) => {
                    let run = r.ran().await;
                    Ok(r.merged(json!({ "closedFirst": closed_first, "result": result, "run": run })))
                }
                Err(e) => Err(e),
            }
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: closed for a Brawlback match while it starts", o);
    *gate.lock().unwrap() = None;

    emissary_args("v1.1.0", &["--linger", &go]);
    add_version("v1.1.0");
    write(&join(&[&root, "staged.json"]), &record("v1.1.0"));
    *latest.lock().unwrap() = "v1.1.0".into();
    let status_file = join(&[&m.netplay_online_dir(), "game-status.json"]);
    let game_status = |state: &str| {
        let now = ppo_dolphin_base::js::to_iso_string(ppo_dolphin_base::js::date_now());
        write(&status_file, &json!({ "state": state, "screen": "css", "updatedAt": now }).to_string());
    };
    game_status("busy");
    let o = match m.close_emissary_for_update().await {
        Ok(closed) => Ok(r.merged(json!({ "closed": closed }))),
        Err(e) => Err(e),
    };
    r.record("emissary plays: an update staged, its game busy: it stays", o);
    game_status("idle");
    let o = match m.close_emissary_for_update().await {
        Ok(closed) => {
            let calls = r.calls.clone();
            r.until(move |r| r.closed() && calls.lock().unwrap().iter().any(|c| c.contains("replaced v1.0.0"))).await;
            Ok(r.merged(json!({ "closed": closed })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: an update staged, its game idle: it closes and the update is switched to", o);
    std::fs::remove_file(&status_file).unwrap();

    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: the update plays", o);
    r.set("launchGameOnPlay", json!(true)).await;
    let o = match m.close_netplay_for_quit().await {
        Ok(()) => {
            r.until(|r| r.closed()).await;
            Ok(r.state())
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: the launcher quits", o);
    r.set("launchGameOnPlay", json!(false)).await;

    std::fs::remove_file(join(&[&root, "versions", "v1.1.0", "Stand-in.exe"])).unwrap();
    r.stand_in(&["--linger", &go]);
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("emissary plays: its program gone, Dolphin plays", o);
    close(r, "emissary plays: that Dolphin closes", go.clone()).await;
    r.manager.set_test_hooks(ppo_dolphin::manager::TestHooks::default());
}

/// A server for the test mode's Project+ release: each request is told in `calls` as `fetch <url>`, held until
/// `go` is there, and answered 404 Not Found. It stops listening when the guard it answers is dropped (also when
/// the run fails, so that a run again can listen on the same port).
fn hold_then_refuse(port: u16, url: String, go: String, calls: Arc<Mutex<Vec<String>>>) -> StopListening {
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let stop = StopListening(Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let stopped = stop.0.clone();
    std::thread::spawn(move || {
        while !stopped.load(std::sync::atomic::Ordering::SeqCst) {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(25));
                    continue;
                }
                Err(_) => return,
            };
            let _ = stream.set_nonblocking(false);
            use std::io::{Read, Write};
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            calls.lock().unwrap().push(format!("fetch {url}"));
            let started = std::time::Instant::now();
            while !Path::new(&go).exists() && started.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(25));
            }
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    });
    stop
}

/// Stops `hold_then_refuse`'s listener when dropped.
struct StopListening(Arc<std::sync::atomic::AtomicBool>);

impl Drop for StopListening {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        // (its thread sees it within 25 ms and lets the port go)
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// The moves refused while a render waits to start and while Project+'s files come down.
async fn refusals(r: &mut Run) {
    r.installed().await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    let gate = r.at(&["bin", "gate"]);
    let (calls, g) = (r.calls.clone(), gate.clone());
    r.manager.set_launch_gate(Arc::new(move || {
        calls.lock().unwrap().push("gate".into());
        let g = g.clone();
        async move {
            let started = std::time::Instant::now();
            while !Path::new(&g).exists() && started.elapsed() < Duration::from_secs(60) {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let _ = std::fs::remove_file(&g);
            Err(ppo_dolphin_install::InstallError::named(
                "LauncherUpdateRequiredError",
                "Version 9.9.9 of the launcher is out. Update before starting Dolphin.",
            ))
        }
        .boxed()
    }));
    r.manager.renders().add(vec![RenderJob {
        name: Some("waiting".into()),
        music: true,
        play_anyway: false,
        resolution: 480,
        pieces: vec![RenderJobPiece {
            release: None,
            items: vec![serde_json::from_value(json!({ "path": r.at(&["r.brep"]), "startFrame": 0, "endFrame": 60 })).unwrap()],
        }],
        whole_match: None,
    }])
    .unwrap();
    let calls = r.calls.clone();
    r.until(move |_| calls.lock().unwrap().iter().any(|c| c == "gate")).await;
    let o = val(r.manager.move_main_folder(&r.at(&["Z"])).await);
    r.record("main folder: refused while a render waits to start", o);
    write(&gate, "x");
    r.until(|r| {
        let q = r.manager.renders();
        q.jobs().iter().all(|j| json!(j.state) == "error") && !q.busy()
    })
    .await;
    let o = Ok(json!({ "jobs": r.manager.renders().jobs(), "open": r.manager.is_playback_open("render") }));
    r.record("render: its start refused by the launch gate", o);
    write(&gate, "x");
    let o = val(r.manager.launch_netplay_dolphin(Some(true)).await);
    r.record("play: refused by the launch gate", o);

    r.installed().await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    std::fs::remove_file(r.at(&["userData", "netplay", "User", "Wii", "sd.raw"])).unwrap();
    let url = "http://127.0.0.1:20818/pplus.zip".to_owned();
    let release = json!({ "version": "v3.2.1", "url": url, "size": 4, "sha256": "0".repeat(64) });
    r.host.env.lock().unwrap().insert("PPO_PPLUS_RELEASE".into(), release.to_string());
    let go = r.at(&["bin", "go-download"]);
    let _listening = hold_then_refuse(20818, url, go.clone(), r.calls.clone());
    let m = r.manager.clone();
    let playing = tokio::spawn(async move { m.launch_netplay_dolphin(Some(true)).await });
    let calls = r.calls.clone();
    r.until(move |_| calls.lock().unwrap().iter().any(|c| c.starts_with("fetch"))).await;
    let o = val(r.manager.move_main_folder(&r.at(&["Z"])).await);
    r.record("main folder: refused while Project+'s files come down", o);
    let o = val(r.manager.move_game_files(Some(&r.at(&["Z"]))).await);
    r.record("game files: refused while Project+'s files come down", o);
    write(&go, "x");
    let outcome = match playing.await.unwrap() {
        Ok(result) => json!({ "result": result }),
        Err(e) => json!({ "error": { "name": e.name(), "message": r.scrub(&e.message) } }),
    };
    std::fs::remove_file(&go).unwrap();
    r.record("play: Project+'s download refused", Ok(outcome));
    r.host.env.lock().unwrap().remove("PPO_PPLUS_RELEASE");
}

/// A packaged launcher's bundled Dolphin whose executable has gone: Play installs it again, then starts it.
async fn repair(r: &mut Run) {
    r.installed().await;
    r.set("netplayDolphinPath", Value::Null).await;
    r.set("playbackDolphinPath", Value::Null).await;
    r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
    let stand_in = env!("CARGO_BIN_EXE_ppo-dolphin-stand-in");
    let size = std::fs::metadata(stand_in).unwrap().len();
    let manifest = json!({ "version": "0.1.0", "executable": "Dolphin.exe", "entries": ["Dolphin.exe"], "files": 1, "size": size });
    write(&r.at(&["bin", "bundle", "dolphin.json"]), &manifest.to_string());
    std::fs::copy(stand_in, r.at(&["bin", "bundle", "Dolphin.exe"])).unwrap();
    r.host.env.lock().unwrap().insert("PPO_BUNDLED_DOLPHIN".into(), r.at(&["bin", "bundle"]));
    // (A packaged launcher: a manager of its own on the same folders.)
    let mut app = AppInfo::for_tests(&r.dir);
    app.packaged = true;
    r.manager = DolphinManager::new(r.settings.clone(), app, r.host.clone());
    let events = r.events.clone();
    std::mem::forget(r.manager.subscribe(move |e| events.lock().unwrap().push(serde_json::to_value(e).unwrap())));
    let go = r.at(&["bin", "go-repair"]);
    let out = r.at(&["bin", "run.json"]);
    write(&r.at(&["userData", "netplay", "stand-in.args"]), &["--version", "0.1.0", "--out", &out, "--linger", &go].join("\n"));
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: installed at start", Ok(Value::Null));
    std::fs::remove_file(r.at(&["userData", "netplay", "Dolphin.exe"])).unwrap();
    let m = r.manager.clone();
    let o = match m.launch_netplay_dolphin(Some(true)).await {
        Ok(result) => {
            let run = r.ran().await;
            Ok(r.merged(json!({ "result": result, "run": run })))
        }
        Err(e) => Err(e),
    };
    r.record("play: the bundled Dolphin's executable gone, installed again", o);
    close(r, "play: the repaired Dolphin closes", go).await;
    r.host.env.lock().unwrap().remove("PPO_BUNDLED_DOLPHIN");
}

/// A card whose NETPLAY.GCT is no release's: refused, whether its info.xml names an older version than v3.2.1's
/// or the same.
async fn other_build(r: &mut Run) {
    let go = r.at(&["bin", "go-other"]);
    for (name, version) in [("an older Project+", "3.0"), ("the same Project+ with the player's own codes", "3.2")] {
        r.installed().await;
        r.set("isoPath", json!(r.at(&["disc.iso"]))).await;
        let card = r.at(&["userData", "netplay", "User", "Wii", "sd.raw"]);
        make_empty_fat32_image(&card, EmptyFat32::default()).unwrap();
        let mut vol = Fat32Volume::open_with(&card, true).unwrap();
        vol.write_file("/Project+/pf/info.txt", b"Project+ v3.2.1").unwrap();
        vol.write_file("/Project+/NETPLAY.GCT", b"a player's own codes").unwrap();
        vol.write_file("/Project+/info.xml", format!("<info>\n  <version> {version} </version>\n</info>\n").as_bytes()).unwrap();
        vol.close().unwrap();
        r.stand_in(&["--linger", &go]);
        let m = r.manager.clone();
        let o = match m.launch_netplay_dolphin(Some(true)).await {
            Ok(result) => {
                let started = json!(result)["status"] == "started";
                let mut out = json!({ "result": result });
                if started {
                    out["run"] = r.ran().await;
                }
                Ok(r.merged(out))
            }
            Err(e) => Err(e),
        };
        r.record(&format!("play: a card of {name}"), o);
        if m.is_netplay_running() {
            close(r, &format!("play: a card of {name} closes"), go.clone()).await;
        }
    }
}

fn val<T: serde::Serialize>(r: Result<T, ppo_dolphin_install::InstallError>) -> Outcome {
    r.map(|v| serde_json::to_value(v).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_launch_paths_are_as_recorded() {
    // One step's Project+ download reaches its server over TCP (the release's URL comes from the
    // environment and goes to the crate's own fetch, which has no socketPath): run again only when
    // connections of this computer to itself did not get through (ppo_common::testing::loopback).
    ppo_common::testing::loopback::again_when_held_up("the_launch_paths_are_as_recorded", the_launch_paths_once).await;
}

async fn the_launch_paths_once() {
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/golden/{}", env!("CARGO_MANIFEST_DIR"), ppo_common::testing::platform_golden("launch.json"))).unwrap()).unwrap();
    let tmp = tempfile::Builder::new().prefix("launch-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    // macOS's temp folder is behind a link (/var is /private/var) and a child reads its working
    // folder as the real path; the golden's scratch folder had no link in it: the real path here.
    #[cfg(unix)]
    let dir = std::fs::canonicalize(&dir).unwrap().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let host = Arc::new(Host::default());
    let mut run = Run {
        dir: dir.clone(),
        host: host.clone(),
        log: ppo_core::log::capture(),
        manager: DolphinManager::new(settings.clone(), app, host.clone()),
        settings,
        events: Arc::new(Mutex::new(Vec::new())),
        lines: Vec::new(),
        calls: Arc::new(Mutex::new(Vec::new())),
        steps: Vec::new(),
    };
    std::fs::create_dir_all(run.at(&["bin"])).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in"), run.at(&["bin", "Dolphin.exe"])).unwrap();
    write(&run.at(&["bin", "PPOnline.rel"]), "the plugin");
    write(&run.at(&["bin", "template", "Config", "Dolphin.ini"]), "[General]\n");
    {
        let mut env = host.env.lock().unwrap();
        env.insert("PPO_PLUGIN_PATH".into(), run.at(&["bin", "PPOnline.rel"]));
        env.insert("PPO_DOLPHIN_USER_TEMPLATE".into(), run.at(&["bin", "template"]));
    }
    play(&mut run).await;
    playback(&mut run).await;
    render(&mut run).await;
    emissary_fallbacks(&mut run).await;
    emissary_plays(&mut run).await;
    refusals(&mut run).await;
    repair(&mut run).await;
    other_build(&mut run).await;

    let want = golden["steps"].as_array().unwrap();
    // The golden was made with one build of the stand-in, and another can differ in size (off Windows a
    // workspace build links it with other features unified; CI tests a release build, with its own
    // compiler): the run's sizes are told as the golden's build had them.
    let steps: Vec<Value> = {
        let got_size = std::fs::metadata(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in")).unwrap().len();
        let want_size = golden_stand_in_size(want);
        run.steps.iter().map(|s| stand_in_size_as_golden(s, got_size, want_size)).collect()
    };
    let mut wrong = Vec::new();
    for (got, want) in steps.iter().zip(want) {
        for key in ["step", "result", "error", "events", "log", "dialogs", "calls", "settings", "tree"] {
            // (The answer and the events are what the page receives: compared as it reads them.)
            let same = match (key, got.get(key), want.get(key)) {
                ("result" | "events", Some(a), Some(b)) => ppo_common::testing::page_difference(a, b).is_none(),
                (_, a, b) => same_json(a, b),
            };
            if !same {
                wrong.push(format!("step {}, {key}:\n  got  {}\n  want {}", want["step"], got.get(key).map(|v| v.to_string()).unwrap_or_default(), want.get(key).map(|v| v.to_string()).unwrap_or_default()));
            }
        }
    }
    assert_eq!(steps.len(), want.len(), "{}", wrong.join("\n"));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The stand-in's size when the golden was made: the bundled dolphin.json's `size` in its tree.
fn golden_stand_in_size(steps: &[Value]) -> u64 {
    let step = steps.iter().find(|s| s["step"] == "bundled: installed at start").expect("the bundled install step");
    let manifest = step["tree"].as_array().unwrap().iter().find(|e| e[0].as_str().is_some_and(|p| p.ends_with("dolphin.json"))).expect("dolphin.json in the tree");
    serde_json::from_str::<Value>(manifest[1].as_str().unwrap()).unwrap()["size"].as_u64().unwrap()
}

/// `value` with the stand-in's size as the golden's: a number from the run's size up to 1 MiB over it (the bundled
/// install's total adds the other files) moved by the difference, and the size's digits in a text replaced.
fn stand_in_size_as_golden(value: &Value, got: u64, want: u64) -> Value {
    match value {
        Value::Number(n) if n.as_u64().is_some_and(|n| n >= got && n < got + (1 << 20)) => json!(n.as_u64().unwrap() - got + want),
        Value::String(s) => Value::String(s.replace(&got.to_string(), &want.to_string())),
        Value::Array(a) => Value::Array(a.iter().map(|v| stand_in_size_as_golden(v, got, want)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), stand_in_size_as_golden(v, got, want))).collect()),
        other => other.clone(),
    }
}

/// Equal values with their keys in the same order (serde_json's `Map` equality ignores the order;
/// the page and the files get the keys in the order they are written).
fn same_json(got: Option<&Value>, want: Option<&Value>) -> bool {
    got == want && got.map(Value::to_string) == want.map(Value::to_string)
}
