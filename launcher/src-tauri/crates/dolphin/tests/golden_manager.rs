//! tests/golden/manager.json, recorded reference data, replayed on the manager: the recorded answers or
//! errors, events, log lines, message boxes, stand-ins called, settings and files.

use futures::future::BoxFuture;
use futures::FutureExt;
use ppo_common::node_path::join;
use ppo_core::AppInfo;
use ppo_dolphin::manager::{ConfigureOptions, DolphinHost, DolphinManager, MessageBoxOptions, OnClosed, TestHooks};
use ppo_dolphin_base::input_delay_handoff::InputDelayChange;
use ppo_dolphin_base::snapshot_makers::{SnapshotEngine, SnapshotTarget};
use ppo_emissary::emissary::{EmissaryOptions, EmissaryRecomp};
use ppo_dolphin_base::types::{DolphinTypeValue, ReplayPlayChoice, SearchGameLook};
use ppo_dolphin_mods::mods_args::ModsOfflineSaves;
use ppo_dolphin_mods::types::ModBuild;
use ppo_dolphin_base::types::DolphinLaunchType::{Netplay, Playback};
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
        self.dialogs.lock().unwrap().push(json!({
            "type": o.kind, "buttons": o.buttons, "defaultId": o.default_id, "cancelId": o.cancel_id,
            "message": o.message, "detail": o.detail,
        }));
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or(0);
        async move { answer }.boxed()
    }
}

const SETTING_KEYS: [&str; 13] = [
    "mainFolder",
    "gameFilesFolder",
    "rootSlpPath",
    "favoriteHighlights",
    "clipsFolder",
    "netplayDolphinPath",
    "playbackDolphinPath",
    "enableMusic",
    "disableChat",
    "potatoMode",
    "enableNetplayReplays",
    "useMonthlySubfolders",
    "enableStreamGames",
];

struct Run {
    dir: String,
    host: Arc<Host>,
    log: Arc<ppo_core::log::Captured>,
    manager: DolphinManager,
    settings: SettingsManager,
    events: Arc<Mutex<Vec<Value>>>,
    calls: Arc<Mutex<Vec<String>>>,
    steps: Vec<Value>,
}

fn write(p: &str, content: &str) {
    std::fs::create_dir_all(Path::new(p).parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

type Outcome = Result<Value, ppo_dolphin_install::InstallError>;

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
        let s = Regex::new(r"\b\d+ ms\b").unwrap().replace_all(&s, "N ms");
        let s = Regex::new(r"\b\d+\.\d s\b").unwrap().replace_all(&s, "N s");
        let s = Regex::new(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z").unwrap().replace_all(&s, "<time>");
        let s = Regex::new(r"\d{4}-\d{2}-\d{2}-\d{6}").unwrap().replace_all(&s, "<date>");
        Regex::new("playback-comms-[0-9a-f]{24}").unwrap().replace_all(&s, "playback-comms-<id>").into_owned()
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

    fn record(&mut self, name: &str, outcome: Outcome) {
        let mut step = serde_json::Map::new();
        step.insert("step".into(), json!(name));
        match outcome {
            Ok(v) => step.insert("result".into(), self.told_page(&v)),
            Err(e) => step.insert("error".into(), json!({ "name": e.name(), "message": self.scrub(&e.message) })),
        };
        let events = Value::Array(std::mem::take(&mut *self.events.lock().unwrap()));
        step.insert("events".into(), self.told_page(&events));
        let log: Vec<Value> = self
            .log
            .take()
            .into_iter()
            .map(|line| json!(format!("{} ({}): {}", line.level.name(), line.scope, line.text)))
            .collect();
        step.insert("log".into(), self.told(&Value::Array(log)));
        let dialogs = Value::Array(std::mem::take(&mut *self.host.dialogs.lock().unwrap()));
        step.insert("dialogs".into(), self.told(&dialogs));
        step.insert("calls".into(), json!(std::mem::take(&mut *self.calls.lock().unwrap())));
        let value = self.settings.get_value();
        let settings: serde_json::Map<String, Value> =
            SETTING_KEYS.iter().map(|k| (k.to_string(), value["settings"].get(*k).cloned().unwrap_or(Value::Null))).collect();
        step.insert("settings".into(), self.told(&Value::Object(settings)));
        step.insert("tree".into(), self.listing());
        self.steps.push(Value::Object(step));
    }

    /// A fresh scratch folder (but the stand-in), Settings and manager.
    fn fresh(&mut self, packaged: bool, stubs: bool) {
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
        let mut app = AppInfo::for_tests(&self.dir);
        app.packaged = packaged;
        self.settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
        self.manager = DolphinManager::new(self.settings.clone(), app, self.host.clone());
        let events = self.events.clone();
        std::mem::forget(self.manager.subscribe(move |e| events.lock().unwrap().push(serde_json::to_value(e).unwrap())));
        if stubs {
            let (a, b) = (self.calls.clone(), self.calls.clone());
            self.manager.set_test_hooks(TestHooks {
                install_dolphin: Some(Arc::new(move |t| {
                    a.lock().unwrap().push(format!("installDolphin {}", t.js_string()));
                    async { Ok(()) }.boxed()
                })),
                bundled_dolphin_ready: Some(Arc::new(move || {
                    b.lock().unwrap().push("bundledDolphinReady".into());
                    async {}.boxed()
                })),
                ..TestHooks::default()
            });
        }
        let calls = self.calls.clone();
        let dir = self.dir.clone();
        self.manager.set_replay_path_rebaser(Arc::new(move |m| {
            calls.lock().unwrap().push(format!("rebase {} -> {}", m.from.replace(&dir, "<tmp>"), m.to.replace(&dir, "<tmp>")));
            async { Ok(()) }.boxed()
        }));
        self.log.take();
        self.events.lock().unwrap().clear();
    }

    async fn legacy_layout(&self) {
        let netplay = self.at(&["userData", "netplay"]);
        write(&join(&[&netplay, "User", "Config", "Dolphin.ini"]), "[General]\n");
        write(&join(&[&netplay, "User", "Wii", "sd.raw"]), "card");
        write(&join(&[&netplay, "pplus", "pplus.json"]), "{}");
        write(&join(&[&netplay, "Dolphin.exe"]), "exe");
        write(
            &join(&[&netplay, "dolphin.json"]),
            r#"{"version":"1","executable":"Dolphin.exe","entries":["Dolphin.exe"],"files":1,"size":3}"#,
        );
        let replays = self.settings.get_root_slp_path();
        let replay = join(&[&replays, "2026-10", "Game_1.brep"]);
        write(&replay, "replay");
        write(&join(&[&replays, "Highlights", "combo.mp4"]), "video");
        write(&join(&[&replays, "Spectated", "s.brep"]), "spectated");
        self.settings.update_setting("favoriteHighlights", vec![format!("{replay}|combo|10")]).await.unwrap();
    }

    fn stand_in(&self, args: &[&str]) {
        write(&self.at(&["bin", "stand-in.args"]), &args.join("\n"));
    }

    async fn until(&self, check: impl Fn(&DolphinManager) -> bool) {
        for _ in 0..400 {
            if check(&self.manager) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn state(&self) -> Value {
        json!({
            "running": self.manager.is_netplay_running(),
            "busy": self.manager.is_busy(),
            "message": self.manager.netplay_open_message(),
            "refusedBy": self.manager.hand_off_refused_by(),
        })
    }

    fn merged(&self, mut a: Value) -> Value {
        if let (Value::Object(a), Value::Object(b)) = (&mut a, self.state()) {
            a.extend(b);
        }
        a
    }
}

fn val<T: serde::Serialize>(r: Result<T, ppo_dolphin_install::InstallError>) -> Outcome {
    r.map(|v| serde_json::to_value(v).unwrap())
}

async fn moves(r: &mut Run) {
    r.fresh(false, true);
    r.legacy_layout().await;
    let o = val(r.manager.move_main_folder(&r.at(&["D", "Brawl"])).await);
    r.record("main folder: moves the game files and the replays", o);
    let o = val(r.manager.move_main_folder(&r.at(&["D", "Brawl"])).await);
    r.record("main folder: already there", o);
    let o = val(r.manager.move_main_folder(&r.at(&["second"])).await);
    r.record("main folder: moves everything again", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    write(&r.at(&["Games", "other.txt"]), "x");
    let o = val(r.manager.move_main_folder(&r.at(&["Games"])).await);
    r.record("main folder: a folder with other things gets a Brawl Online folder", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    write(&r.at(&["My Replays", "a.brep"]), "x");
    r.settings.update_setting("rootSlpPath", r.at(&["My Replays"])).await.unwrap();
    let o = val(r.manager.move_main_folder(&r.at(&["D", "Brawl"])).await);
    r.record("main folder: the player's replay folder stays", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    write(&r.at(&["D", "Brawl", "Replays", "someone else's.brep"]), "x");
    let o = val(r.manager.move_main_folder(&r.at(&["D", "Brawl"])).await);
    r.record("main folder: its Replays folder has things", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    let inside = join(&[&r.settings.get_root_slp_path(), "BO"]);
    let o = val(r.manager.move_main_folder(&inside).await);
    r.record("main folder: inside the replay folder", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    write(&r.at(&["X", "Game Files", "User", "Config", "Dolphin.ini"]), "[Core]\n");
    r.host.answers.lock().unwrap().push_back(1);
    let o = val(r.manager.move_main_folder(&r.at(&["X"])).await);
    r.record("main folder: game files there, not taken", o);
    r.host.answers.lock().unwrap().push_back(0);
    let o = val(r.manager.move_main_folder(&r.at(&["X"])).await);
    r.record("main folder: game files there, taken", o);

    r.fresh(false, true);
    write(&r.at(&["My Replays", "a.brep"]), "x");
    write(&r.at(&["Y", "Game Files", "User", "Wii", "sd.raw"]), "card");
    r.settings.update_setting("rootSlpPath", r.at(&["My Replays"])).await.unwrap();
    r.settings.update_setting("gameFilesFolder", r.at(&["Y", "Game Files"])).await.unwrap();
    let o = val(r.manager.move_main_folder(&r.at(&["Y"])).await);
    r.record("main folder: nothing to move", o);
    let o = val(r.manager.move_main_folder(&r.at(&["Y"])).await);
    r.record("main folder: nothing to move again", o);

    r.fresh(false, true);
    r.legacy_layout().await;
    r.settings.update_setting("netplayDolphinPath", r.at(&["userData", "netplay", "Dolphin.exe"])).await.unwrap();
    let o = val(r.manager.move_game_files(Some(&r.at(&["E", "Games"]))).await);
    r.record("game files: moved", o);
    let o = val(r.manager.move_game_files(Some(&r.at(&["E", "Games"]))).await);
    r.record("game files: already there", o);
    let o = val(r.manager.move_game_files(Some(&r.at(&["E", "Games", "sub"]))).await);
    r.record("game files: inside them", o);
    let o = val(r.manager.move_game_files(None).await);
    r.record("game files: back to the default", o);
    let o = val(r.manager.move_game_files(None).await);
    r.record("game files: the default again", o);
    write(&r.at(&["F", "x.txt"]), "x");
    let o = val(r.manager.move_game_files(Some(&r.at(&["F"]))).await);
    r.record("game files: a folder with other things", o);
    write(&r.at(&["userData", "netplay", "User", "Config", "Dolphin.ini"]), "[Core]\n");
    r.host.answers.lock().unwrap().push_back(1);
    let o = val(r.manager.move_game_files(None).await);
    r.record("game files: a copy in the default, not taken", o);
    r.host.answers.lock().unwrap().push_back(0);
    let o = val(r.manager.move_game_files(None).await);
    r.record("game files: a copy in the default, taken", o);

    r.fresh(true, true);
    r.legacy_layout().await;
    let o = val(r.manager.move_main_folder(&r.at(&["app", "sub"])).await);
    r.record("main folder: inside the install folder", o);
    let o = val(r.manager.move_game_files(Some(&r.at(&["app", "g"]))).await);
    r.record("game files: inside the install folder", o);
}

async fn closing(r: &mut Run) {
    r.fresh(false, false);
    std::fs::create_dir_all(r.at(&["bin"])).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_ppo-dolphin-stand-in"), r.at(&["bin", "Dolphin.exe"])).unwrap();
    write(&r.at(&["bin", "template", "Config", "Dolphin.ini"]), "[General]\n");
    {
        let mut env = r.host.env.lock().unwrap();
        env.insert("PPO_DOLPHIN_PATH".into(), r.at(&["bin", "Dolphin.exe"]));
        env.insert("PPO_DOLPHIN_USER_TEMPLATE".into(), r.at(&["bin", "template"]));
    }
    r.fresh(false, false);
    let online = r.manager.netplay_online_dir();
    let user = r.manager.netplay_user_folder();
    let m = r.manager.clone();

    let o: Outcome = async {
        let if_idle = m.close_netplay_if_idle().await?;
        let other_game = m.close_netplay_for_other_game().await?;
        m.close_netplay_for_quit().await?;
        m.close_netplay_for_switch().await?;
        m.close_netplay_for_brawlback(None).await?;
        let emissary_update = m.close_emissary_for_update().await?;
        m.send_input_delay_to_game(InputDelayChange { input_delay: Some(3.0), offline_delay: None }).await?;
        m.send_rank_display_to_game(true).await?;
        m.send_clip_hotkey_to_game(5).await?;
        let display = ppo_common::input_display::InputDisplaySettings { enabled: true, x: 1, y: 2, width: 3, replays: None };
        m.send_input_display_to_game(display).await?;
        let v = json!({
            "ifIdle": if_idle, "otherGame": other_game, "quit": null, "switch": null, "brawlback": null,
            "emissaryUpdate": emissary_update, "inputDelay": null, "rank": null, "hotkey": null, "display": null,
        });
        Ok(r.merged(v))
    }
    .await;
    r.record("nothing open", o);

    r.stand_in(&["--online", &online, "--answer", "closing"]);
    let o = m.configure_dolphin(Netplay, ConfigureOptions::default()).await.map(|_| r.state());
    r.record("configure: the netplay Dolphin starts", o);
    let o: Outcome = async {
        m.send_input_delay_to_game(InputDelayChange { input_delay: Some(4.0), offline_delay: Some(2.0) }).await?;
        m.send_input_display_to_game(ppo_common::input_display::InputDisplaySettings { enabled: true, x: 10, y: 20, width: 300, replays: None }).await?;
        m.send_rank_display_to_game(false).await?;
        m.send_clip_hotkey_to_game(96).await?;
        m.send_chat_settings_to_game(true).await?;
        m.write_quick_chat().await?;
        Ok(Value::Null)
    }
    .await;
    r.record("settings sent to the running game", o);
    let closed = m.close_netplay_if_idle().await;
    r.until(|m| !m.is_netplay_running()).await;
    let o = closed.map(|closed| r.merged(json!({ "closed": closed })));
    r.record("close if idle: it closes", o);

    r.stand_in(&["--online", &online, "--answer", "in-game"]);
    m.configure_dolphin(Netplay, ConfigureOptions::default()).await.unwrap();
    let o: Outcome = async {
        let if_idle = m.close_netplay_if_idle().await?;
        let other_game = m.close_netplay_for_other_game().await?;
        Ok(r.merged(json!({ "ifIdle": if_idle, "otherGame": other_game })))
    }
    .await;
    r.record("close if idle: in its game", o);
    let quit = m.close_netplay_for_quit().await;
    r.until(|m| !m.is_netplay_running()).await;
    r.record("quit: closed though in its game", quit.map(|_| r.state()));

    let go = r.at(&["bin", "go"]);
    r.stand_in(&["--online", &online, "--answer", "none", "--linger", &go]);
    m.configure_dolphin(Netplay, ConfigureOptions::default()).await.unwrap();
    let switch = m.close_netplay_for_switch().await;
    r.until(|m| !m.is_netplay_running()).await;
    r.record("switch: no answer, ended", switch.map(|_| r.state()));

    r.stand_in(&["--online", &online, "--answer", "closing"]);
    m.configure_dolphin(Netplay, ConfigureOptions::default()).await.unwrap();
    let brawlback = m.close_netplay_for_brawlback(None).await;
    r.until(|m| !m.is_netplay_running()).await;
    r.record("brawlback: it closes", brawlback.map(|_| r.state()));

    let go2 = r.at(&["bin", "go2"]);
    r.stand_in(&["--linger", &go2]);
    m.configure_dolphin(Netplay, ConfigureOptions { extra_args: Some(vec!["--extra".into()]), on_close: None }).await.unwrap();
    let o: Outcome = async {
        m.reinstall_dolphin(Netplay, true).await?;
        m.configure_dolphin(Netplay, ConfigureOptions::default()).await?;
        write(&go2, "x");
        r.until(|m| !m.is_netplay_running()).await;
        Ok(r.state())
    }
    .await;
    r.record("reset while open", o);

    write(&join(&[&user, "Logs", "dolphin.log"]), "the crashed run");
    let ini = join(&[&user, "Config", "Dolphin.ini"]);
    let mut args = vec!["--exit".to_owned(), "3".to_owned(), "--edit".to_owned(), ini];
    for key in ["Music", "DisableChat", "PotatoMode", "SaveReplays"] {
        let on = key == "DisableChat" || key == "PotatoMode";
        let (a, b) = if on { ("False", "True") } else { ("True", "False") };
        args.extend(["--from".to_owned(), format!("{key} = {a}"), "--to".to_owned(), format!("{key} = {b}")]);
    }
    r.stand_in(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let o: Outcome = async {
        m.configure_dolphin(Netplay, ConfigureOptions::default()).await?;
        r.until(|m| !m.is_netplay_running()).await;
        // (The kept log is the close handler's last act.)
        let logs = join(&[&user, "Logs"]);
        r.until(|_| {
            std::fs::read_dir(&logs).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("crash-")))
        })
        .await;
        Ok(r.state())
    }
    .await;
    r.record("a crash", o);

    r.stand_in(&["--exit", "0"]);
    let o: Outcome = async {
        m.configure_dolphin(Playback, ConfigureOptions::default()).await?;
        r.until(|m| !m.is_busy()).await;
        Ok(r.state())
    }
    .await;
    r.record("configure: the playback Dolphin", o);
    r.host.env.lock().unwrap().clear();
}

async fn bundled(r: &mut Run) {
    let bundle = |r: &Run, version: &str, exe: &str, manifest: bool| {
        let _ = std::fs::remove_dir_all(r.at(&["bundle"]));
        write(&r.at(&["bundle", "Dolphin.exe"]), exe);
        if manifest {
            let text = json!({ "version": version, "executable": "Dolphin.exe", "entries": ["Dolphin.exe"], "files": 1, "size": exe.len() });
            write(&r.at(&["bundle", "dolphin.json"]), &text.to_string());
        }
    };
    let source = r.at(&["bundle"]);
    r.host.env.lock().unwrap().insert("PPO_BUNDLED_DOLPHIN".into(), source);
    r.fresh(true, false);
    bundle(r, "1.0.0", "exe1", true);
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: installed", Ok(Value::Null));
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: done already", Ok(Value::Null));
    std::fs::remove_file(r.at(&["userData", "netplay", "Dolphin.exe"])).unwrap();
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: its executable gone", Ok(Value::Null));
    let kept = std::fs::read_to_string(r.at(&["userData", "netplay", "dolphin.json"])).unwrap();
    r.fresh(true, false);
    write(&r.at(&["userData", "netplay", "dolphin.json"]), &kept);
    write(&r.at(&["userData", "netplay", "Dolphin.exe"]), "exe1");
    bundle(r, "1.0.1", "exe22", true);
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: a newer bundle", Ok(Value::Null));
    r.fresh(true, false);
    bundle(r, "1.0.2", "exe333", false);
    r.manager.bundled_dolphin_ready().await;
    let busy = r.manager.is_busy();
    r.record("bundled: no manifest", Ok(json!(busy)));
    r.manager.bundled_dolphin_ready().await;
    r.record("bundled: no manifest, tried again", Ok(Value::Null));
    let o = r.manager.install_dolphin(Netplay).await.map(|_| Value::Null);
    r.record("set-up: the bundle has no manifest", o);

    let template = r.at(&["bin", "template"]);
    r.host.env.lock().unwrap().insert("PPO_DOLPHIN_USER_TEMPLATE".into(), template);
    r.fresh(false, false);
    bundle(r, "1.0.3", "exe4444", true);
    let exe = r.at(&["bin", "Dolphin.exe"]);
    r.settings.update_setting("netplayDolphinPath", &exe).await.unwrap();
    r.settings.update_setting("playbackDolphinPath", &exe).await.unwrap();
    r.settings.update_setting("onlineGame", "cobalt-1.35").await.unwrap();
    r.stand_in(&["--version", "0.1.0"]);
    write(&r.at(&["userData", "netplay", "User", "Launcher", "Project+ Netplay Launcher.dol"]), "dol");
    write(&r.at(&["userData", "netplay", "User", "Launcher", "Project+ Offline Launcher.dol"]), "dol");
    write(&r.at(&["userData", "netplay", "pplus", "pplus.json"]), r#"{"version":"v3.2.1"}"#);
    write(&r.at(&["userData", "netplay", "pplus", "NetplaySave", "save.bin"]), "save");
    let events = r.events.clone();
    let completes = move |n: usize| events.lock().unwrap().iter().filter(|e| e["type"] == "DOWNLOAD_COMPLETE").count() >= n;
    let o: Outcome = async {
        r.manager.install_dolphin(Netplay).await?;
        r.until(|_| completes(2)).await;
        Ok(json!(r.manager.cached_dolphin_version(Netplay)))
    }
    .await;
    r.record("set-up: switched to a mod, its files in place", o);
    let o: Outcome = async {
        r.manager.install_dolphin(Playback).await?;
        r.until(|_| completes(1)).await;
        Ok(json!(r.manager.cached_dolphin_version(Playback)))
    }
    .await;
    r.record("set-up: the playback Dolphin", o);
    // A dolphinType that is neither: getInstallation's other branch, the default executable (the stand-in, its
    // version cached), and the value in the events.
    r.host.env.lock().unwrap().insert("PPO_DOLPHIN_PATH".into(), exe.clone());
    let o: Outcome = async {
        r.manager.install_dolphin_of(DolphinTypeValue::Other(Some(json!("nonsense")))).await?;
        r.until(|_| completes(1)).await;
        Ok(Value::Null)
    }
    .await;
    r.record("set-up: a dolphinType that is neither", o);
    let o: Outcome = async {
        r.manager.reinstall_dolphin_of(DolphinTypeValue::Other(Some(json!(5))), true).await?;
        r.until(|_| completes(1)).await;
        Ok(Value::Null)
    }
    .await;
    r.record("reset: a dolphinType that is neither", o);
    r.host.env.lock().unwrap().clear();
}

async fn launching(r: &mut Run) {
    {
        let mut env = r.host.env.lock().unwrap();
        env.insert("PPO_DOLPHIN_PATH".into(), r.at(&["bin", "Dolphin.exe"]));
        env.insert("PPO_DOLPHIN_USER_TEMPLATE".into(), r.at(&["bin", "template"]));
    }
    r.fresh(false, false);
    let state = |r: &Run| {
        json!({
            "running": r.manager.is_netplay_running(),
            "busy": r.manager.is_busy(),
            "message": r.manager.netplay_open_message(),
            "otherGame": r.manager.running_other_game(),
        })
    };
    let m = r.manager.clone();
    let mod_build = |v: Value| -> ModBuild { serde_json::from_value(v).unwrap() };

    let (none, other) = (r.at(&["none.brep"]), r.at(&["other.brep"]));
    let o: Outcome = async {
        let play = m.decide_replay_release(&[none.clone(), other.clone()], ReplayPlayChoice::Auto).await?;
        let render = m.decide_render_releases(&[none.clone(), other.clone()], ReplayPlayChoice::Auto).await?;
        let current = m.decide_render_releases(&[none.clone()], ReplayPlayChoice::Current).await?;
        Ok(json!({ "play": play, "render": render, "current": current }))
    }
    .await;
    r.record("replays: files without a header", o);
    let o = val(m.prepare_search_games(&[], &HashMap::new()).await);
    r.record("search: no games", o);
    let looks = HashMap::from([("pplus".to_owned(), SearchGameLook { art: None, color: Some("#12abEF".into()) })]);
    let ids = ["pplus", "cobalt-1.35", "nothing"].map(String::from);
    let o = val(m.prepare_search_games(&ids, &looks).await);
    r.record("search: games not set up", o);
    let o = Ok(json!(m.game_switch_request().await));
    r.record("game switch: nothing open", o);
    let o = m.pplus_release_version().map(|version| {
        json!({ "version": version, "launcher": m.netplay_launcher_dol(), "card": m.plain_sd_card_image() })
    });
    r.record("release: what Play is on", o);
    let build = mod_build(json!({ "id": "cobalt-1.35", "name": "Cobalt", "discPath": r.at(&["disc.iso"]), "missing": true }));
    let o = val(m.launch_plus_family_dolphin(&build, None).await);
    r.record("plus family: its files missing", o);
    write(&r.at(&["userData", "netplay", "User", "Launcher", "Project+ Netplay Launcher.dol"]), "dol");
    r.stand_in(&["--version", "0.1.0"]);
    let build = mod_build(json!({ "id": "cobalt-1.35", "name": "Cobalt", "discPath": r.at(&["disc.iso"]), "sdPath": r.at(&["their", "sd.raw"]) }));
    let o = val(m.launch_plus_family_dolphin(&build, None).await);
    r.record("plus family: not a supported card", o);
    let o = val(m.launch_project_punch(&r.at(&["punch.raw"]), None).await);
    r.record("project punch: no disc", o);

    write(&r.at(&["other", "Dolphin.exe"]), "exe");
    write(&r.at(&["other", "portable.txt"]), "");
    write(&r.at(&["other", "User", "Config", "Dolphin.ini"]), "[Core]\nSaveReplays = False\n[Netplay]\nMusic = False\n");
    let o = m.import_config(Netplay, &r.at(&["other", "Dolphin.exe"])).await.map(|_| Value::Null);
    r.record("import config: another Dolphin's settings", o);

    write(&r.at(&["disc.iso"]), "disc");
    let go3 = r.at(&["bin", "go3"]);
    r.stand_in(&["--linger", &go3]);
    let some_mod = mod_build(json!({ "id": "m1", "name": "Some Mod", "discPath": r.at(&["disc.iso"]) }));
    let calls = r.calls.clone();
    let on_close: OnClosed = Arc::new(move || {
        calls.lock().unwrap().push("onClose".into());
        async { Ok(()) }.boxed()
    });
    let saves = ModsOfflineSaves::WiiNand(r.at(&["saves"]));
    let o = m.launch_mods_dolphin(&some_mod, None, Some(on_close), Some(&saves)).await.map(|_| state(r));
    r.record("mods: an Other Games game offline", o);
    let o = val(m.launch_mods_dolphin(&some_mod, None, None, None).await);
    r.record("mods: refused while it runs", o);
    let o = val(m.move_main_folder(&r.at(&["Z"])).await);
    r.record("main folder: refused while a Dolphin is open", o);
    let o = val(m.move_game_files(Some(&r.at(&["Z"]))).await);
    r.record("game files: refused while a Dolphin is open", o);
    let o = val(m.remove_project_plus().await);
    r.record("remove Project+: refused while a Dolphin is open", o);
    let o = Ok(json!(m.game_switch_request().await));
    r.record("game switch: open, no status", o);
    write(&go3, "x");
    r.until(|m| !m.is_netplay_running()).await;
    let calls = r.calls.clone();
    r.until(move |_| calls.lock().unwrap().iter().any(|c| c == "onClose")).await;
    let o = Ok(state(r));
    r.record("mods: it closes", o);

    let comm = json!({ "mode": "normal", "replay": r.at(&["r.brep"]), "commandId": "c0" });
    let Value::Object(comm) = comm else { unreachable!() };
    let o = val(m.launch_playback_dolphin("p0", comm, None, None).await);
    r.record("playback: no disc", o);
    m.close_playback_dolphin("p0");
    let o = Ok(json!({ "open": m.is_playback_open("p0"), "busy": m.is_busy() }));
    r.record("playback: nothing to close", o);

    write(&r.at(&["userData", "netplay", "User", "Wii", "sd.raw"]), "card");
    let o: Outcome = async {
        m.remove_project_plus().await?;
        Ok(json!(m.project_plus_removed().await))
    }
    .await;
    r.record("remove Project+", o);
    r.host.env.lock().unwrap().clear();
}

/// `fs.utimesSync(file, secs, secs)` (the modification time is what is read).
fn set_time(file: &str, secs: u64) {
    let time = std::time::UNIX_EPOCH + Duration::from_secs(secs);
    std::fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
}

async fn migration(r: &mut Run) {
    r.fresh(false, false);
    let netplay = r.at(&["userData", "netplay"]);
    let recomp = join(&[&netplay, "emissary-recomp"]);
    let root = recomp.clone();
    r.manager.set_emissary(Arc::new(move || {
        EmissaryRecomp::new(EmissaryOptions::new(root.clone(), Arc::new(|| None), Arc::new(|| false), Arc::new(String::new)))
    }));
    let manifest = |source: Value, extra: Value| -> String {
        let mut m = json!({ "version": 1, "source": source, "plugin": { "sdPath": "/a/PPOnline.rel", "sha256": "ab" } });
        if let (Value::Object(m), Value::Object(extra)) = (&mut m, extra) {
            m.extend(extra);
        }
        m.to_string()
    };
    write(&join(&[&netplay, "pponline-sd-a", "sd.raw"]), "copy a");
    std::fs::create_dir_all(join(&[&recomp, "playback", "UserData"])).unwrap();
    std::fs::hard_link(join(&[&netplay, "pponline-sd-a", "sd.raw"]), join(&[&recomp, "playback", "UserData", "sd.raw"])).unwrap();
    write(&join(&[&netplay, "pponline-sd-b", "sd.raw"]), "copy b");
    write(&join(&[&netplay, "pponline-sd-b", "manifest.json"]), &manifest(json!({ "path": r.at(&["gone", "sd.raw"]), "size": 1 }), json!({})));
    write(&r.at(&["theirs", "sd.raw"]), "their card");
    write(&join(&[&netplay, "pponline-sd-c", "sd.raw"]), "copy c");
    write(&join(&[&netplay, "pponline-sd-c", "manifest.json"]), &manifest(json!({ "path": r.at(&["theirs", "sd.raw"]), "size": 3 }), json!({})));
    write(&join(&[&netplay, "pponline-sd-d"]), "a file");
    write(&join(&[&netplay, "pponline-sd", "sd.raw"]), "P+ copy");
    write(
        &join(&[&netplay, "games", "rex", "installed.json"]),
        &json!({ "id": "rex", "complete": true, "own": { "sdPath": r.at(&["REX", "sd.raw"]) } }).to_string(),
    );
    write(&join(&[&netplay, "games", "pm", "installed.json"]), &json!({ "id": "pm", "complete": false, "own": {} }).to_string());
    write(&join(&[&recomp, "UserData", "sd.raw"]), "an old card");
    r.manager.start_card_migration().await;
    r.record("card migration: old copies deleted", Ok(Value::Null));

    let pplus_manifest = join(&[&netplay, "pponline-sd", "manifest.json"]);
    let (copy, card) = (join(&[&netplay, "pponline-sd", "sd.raw"]), join(&[&netplay, "User", "Wii", "sd.raw"]));
    write(&pplus_manifest, &manifest(json!({ "path": 5, "size": 4 }), json!({})));
    r.manager.start_card_migration().await;
    r.record("card migration: P+'s copy folder without its card", Ok(Value::Null));

    write(&card, "card");
    write(&copy, "copy");
    write(&pplus_manifest, &manifest(json!({ "path": 5, "size": 4 }), json!({})));
    r.manager.start_card_migration().await;
    r.record("card migration: P+'s manifest with a card path that is no text", Ok(Value::Null));

    write(&copy, "copy");
    set_time(&card, 1700000002);
    write(&pplus_manifest, &manifest(json!({ "path": card, "size": 4, "mtimeMs": 1 }), json!({})));
    r.manager.start_card_migration().await;
    r.record("card migration: P+'s copy of a card changed since", Ok(Value::Null));

    write(&copy, "copy");
    write(&pplus_manifest, &manifest(json!({ "path": card, "size": 4, "mtimeMs": 1700000002000u64 }), json!({})));
    r.manager.start_card_migration().await;
    r.record("card migration: P+'s copy of the card as it is, the card no FAT image", Ok(Value::Null));

    write(&pplus_manifest, &manifest(json!({ "path": 5 }), json!({ "variant": "x" })));
    write(&copy, "copy");
    r.manager.start_card_migration().await;
    r.record("card migration: P+'s copy of another variant", Ok(Value::Null));
}

async fn snapshots(r: &mut Run) {
    r.fresh(false, false);
    let netplay = r.at(&["userData", "netplay"]);
    let m = r.manager.clone();
    let o = m.snapshot_request().await.map(|_| Value::Null);
    r.record("snapshots: a request with nothing open", o);
    let o = Ok(json!(m.last_search_keys().await));
    r.record("snapshots: no last search", o);
    let search = join(&[&netplay, "User", "Online", "search-games.json"]);
    write(&search, &json!({ "games": [{ "key": "a" }, { "key": 5 }, {}, { "key": "b" }, { "name": "c" }] }).to_string());
    let o = Ok(json!(m.last_search_keys().await));
    r.record("snapshots: the last search's keys", o);
    write(&search, &json!({ "games": [{ "key": "a" }, null] }).to_string());
    let o = Ok(json!(m.last_search_keys().await));
    r.record("snapshots: a last search with a game that is null", o);
    write(&search, &json!({ "games": { "key": "a" } }).to_string());
    let o = Ok(json!(m.last_search_keys().await));
    r.record("snapshots: a last search whose games are no list", o);
    let o = val(m.snapshot_targets().await);
    r.record("snapshots: targets with nothing set up", o);
    r.host.env.lock().unwrap().insert("PPO_DOLPHIN_PATH".into(), join(&[&netplay, "Dolphin.exe"]));
    let target = SnapshotTarget {
        engine: SnapshotEngine::Dolphin,
        key: "pplus".into(),
        name: "Project+".into(),
        card: r.at(&["card.raw"]),
        boot: r.at(&["boot.dol"]),
        folder: None,
    };
    let o = val(m.snapshot_inputs(&target).await);
    r.record("snapshots: inputs without a Dolphin", o);
    write(&join(&[&netplay, "Dolphin.exe"]), "exe");
    write(&join(&[&netplay, "dolphin.json"]), r#"{"version":"1","executable":"Dolphin.exe","entries":["Dolphin.exe"],"files":1,"size":3}"#);
    set_time(&join(&[&netplay, "Dolphin.exe"]), 1700000000);
    write(
        &join(&[&netplay, "User", "Config", "Dolphin.ini"]),
        "[Core]\nCPUCore = 1\nGFXBackend = Vulkan\n[Online]\nMusic = False\nDelay = 4\n[Interface]\nX = 1\n",
    );
    write(&join(&[&netplay, "User", "Config", "GFX.ini"]), "[Settings]\nMSAA = 4\n[Hacks]\nEFBToTextureEnable = False\n");
    let save = join(&[&netplay, "User", "Wii", "title", "00010000", "52534245", "data"]);
    write(&join(&[&save, "autosv0.bin"]), &"a".repeat(0x300));
    write(&join(&[&save, "other.bin"]), "other");
    set_time(&join(&[&save, "other.bin"]), 1700000001);
    let o = val(m.snapshot_inputs(&target).await);
    r.record("snapshots: inputs of a Dolphin target", o);
    r.host.env.lock().unwrap().clear();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "slow: run with --run-ignored all (docs/ci.md, Launcher tests)"]
async fn the_manager_does_what_was_recorded() {
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(format!("{}/tests/golden/{}", env!("CARGO_MANIFEST_DIR"), ppo_common::testing::platform_golden("manager.json"))).unwrap()).unwrap();
    let tmp = tempfile::Builder::new().prefix("manager-").tempdir().unwrap();
    let dir = tmp.path().to_string_lossy().into_owned();
    let app = AppInfo::for_tests(&dir);
    let settings = SettingsManager::new(&app, Events::new(RecordedEvents::new())).unwrap();
    let host = Arc::new(Host::default());
    let mut run = Run {
        dir,
        host: host.clone(),
        log: ppo_core::log::capture(),
        manager: DolphinManager::new(settings.clone(), app, host),
        settings,
        events: Arc::new(Mutex::new(Vec::new())),
        calls: Arc::new(Mutex::new(Vec::new())),
        steps: Vec::new(),
    };
    moves(&mut run).await;
    closing(&mut run).await;
    bundled(&mut run).await;
    launching(&mut run).await;
    migration(&mut run).await;
    snapshots(&mut run).await;

    let want = golden["steps"].as_array().unwrap();
    assert_eq!(run.steps.len(), want.len());
    let mut wrong = Vec::new();
    for (got, want) in run.steps.iter().zip(want) {
        for key in ["result", "error", "events", "log", "dialogs", "calls", "settings", "tree"] {
            // (The answer and the events are what the page receives: compared as it reads them.)
            let same = match (key, got.get(key), want.get(key)) {
                ("result" | "events", Some(a), Some(b)) => ppo_common::testing::page_difference(a, b).is_none(),
                (_, a, b) => same_json(a, b),
            };
            if !same {
                wrong.push(format!("step {}, {key}:\n  got  {:?}\n  want {:?}", want["step"], got.get(key), want.get(key)));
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
