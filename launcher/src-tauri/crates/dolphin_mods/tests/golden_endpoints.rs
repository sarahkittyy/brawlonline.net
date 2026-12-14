//! The steps of tests/golden/endpoints.golden.ts on setup.rs: every channel invoked as the page
//! does, with the same stand-ins, and the same answers or rejections, events, calls of the managers
//! and log lines (see the script). One test in a binary of its own: it points USERPROFILE and APPDATA
//! at its scratch folder and collects the process's log.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use ppo_common::node_path;
use ppo_dolphin_mods::disc_info::DiscInfo;
use ppo_dolphin_mods::mods_args::{ModsOfflineSaves, ModsRoomArg};
use ppo_dolphin_mods::mods_manager::*;
use ppo_dolphin_mods::setup::*;
use ppo_dolphin_mods::types::DiscPlatform;
use ppo_ipc::{Events, RecordedEvents, Registry};
use regex::Regex;
use serde_json::{json, Value};

const BRAWL_DISC: &str = "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483";

type Calls = Arc<Mutex<Vec<String>>>;

struct Settings(Arc<Mutex<Value>>);

impl ModsSettings for Settings {
    fn get(&self) -> Value {
        self.0.lock().unwrap().clone()
    }
    fn update_setting(&self, key: &str, value: Value) -> BoxFuture<'static, ModsResult<()>> {
        self.0.lock().unwrap().as_object_mut().unwrap().insert(key.to_owned(), value);
        async { Ok(()) }.boxed()
    }
}

struct Dolphin {
    dir: String,
    calls: Calls,
    closers: Arc<Mutex<Vec<OnClose>>>,
    mod_builds: Mutex<Option<ModBuildsFn>>,
}

impl Dolphin {
    fn user(&self) -> String {
        node_path::join(&[&self.dir, "netplay", "User"])
    }
    fn call(&self, text: String) {
        self.calls.lock().unwrap().push(text);
    }
}

impl ModsDolphin for Dolphin {
    fn netplay_user_folder(&self) -> String {
        self.user()
    }
    fn netplay_online_dir(&self) -> String {
        node_path::join(&[&self.user(), "Online"])
    }
    fn is_netplay_running(&self) -> bool {
        false
    }
    fn close_netplay_for_other_game(&self) -> BoxFuture<'static, ModsResult<bool>> {
        async { Err(ModsError::named("TypeError", "this.dolphin.closeNetplayForOtherGame is not a function")) }.boxed()
    }
    fn netplay_open_message(&self) -> String {
        String::new()
    }
    fn configure_netplay_dolphin(&self, extra_args: Vec<String>, _on_close: Arc<dyn Fn() + Send + Sync>) -> BoxFuture<'static, ModsResult<()>> {
        self.call(format!("configureDolphin netplay {}", serde_json::to_string(&extra_args).unwrap()));
        async { Ok(()) }.boxed()
    }
    fn launch_mods_dolphin(&self, build: Value, room: Option<ModsRoomArg>, on_close: OnClose, offline: Option<ModsOfflineSaves>) -> BoxFuture<'static, ModsResult<()>> {
        let arg = room.map(|r| serde_json::to_string(&r).unwrap()).unwrap_or_else(|| "null".into());
        let saves = offline.map(|s| serde_json::to_string(&s).unwrap()).unwrap_or_else(|| "null".into());
        self.call(format!("launchModsDolphin {} {arg} {saves}", build["id"].as_str().unwrap_or_default()));
        self.closers.lock().unwrap().push(on_close);
        async { Ok(()) }.boxed()
    }
    fn is_downloaded_card(&self, sd_path: Option<&str>) -> bool {
        self.call(format!("isDownloadedCard {}", sd_path.unwrap_or("-")));
        false
    }
    fn netplay_launcher_dol(&self) -> ModsResult<String> {
        Ok(node_path::join(&[&self.user(), "Launcher", "Project+ Netplay Launcher.dol"]))
    }
}

impl ModsDolphinSetup for Dolphin {
    fn bundled_dolphin_ready(&self) -> BoxFuture<'static, ModsResult<()>> {
        self.call("bundledDolphinReady".into());
        async { Ok(()) }.boxed()
    }
    fn dolphin_tool_path(&self) -> ModsResult<String> {
        self.call("dolphinToolPath".into());
        Ok(node_path::join(&[&self.dir, "DolphinTool.exe"]))
    }
    fn set_mod_builds(&self, builds: ModBuildsFn) {
        *self.mod_builds.lock().unwrap() = Some(builds);
    }
    fn launch_plus_family_dolphin(&self, build: Value) -> BoxFuture<'static, ModsResult<Value>> {
        self.call(format!("launchPlusFamilyDolphin {}", build["id"].as_str().unwrap_or_default()));
        async { Ok(json!({ "status": "unsupported" })) }.boxed()
    }
}

struct Accounts {
    calls: Calls,
    room_error: Mutex<Option<AccountsFailure>>,
    rooms: Mutex<Vec<Value>>,
}

fn failure(code: &str, status: f64, message: &str) -> AccountsFailure {
    AccountsFailure { code: code.into(), status, message: message.into() }
}

impl ModsAccounts for Accounts {
    fn mod_room(&self, uid: &str, code: &str) -> BoxFuture<'static, AccountsResult<Value>> {
        self.calls.lock().unwrap().push(format!("modRoom {uid} {code}"));
        let answer = match self.room_error.lock().unwrap().clone() {
            Some(err) => Err(err),
            None => self.rooms.lock().unwrap().iter().find(|r| r["code"] == code).cloned().ok_or_else(|| failure("unknown_room", 404.0, "No such room.")),
        };
        async move { answer }.boxed()
    }
    fn upload_sd_listing(&self, uid: &str, root: &str, _listing: Vec<u8>) -> BoxFuture<'static, AccountsResult<()>> {
        self.calls.lock().unwrap().push(format!("uploadSdListing {uid} {root}"));
        async { Ok(()) }.boxed()
    }
    fn sd_listing(&self, uid: &str, root: &str) -> BoxFuture<'static, AccountsResult<Vec<u8>>> {
        self.calls.lock().unwrap().push(format!("sdListing {uid} {root}"));
        async { Err(failure("not_found", 404.0, "Not found.")) }.boxed()
    }
    fn upload_room_save(&self, uid: &str, key: &str, _pack: Vec<u8>) -> BoxFuture<'static, AccountsResult<()>> {
        self.calls.lock().unwrap().push(format!("uploadRoomSave {uid} {key}"));
        async { Err(failure("too_big", 413.0, "The save is too big.")) }.boxed()
    }
    fn room_save(&self, uid: &str, key: &str) -> BoxFuture<'static, AccountsResult<Vec<u8>>> {
        self.calls.lock().unwrap().push(format!("roomSave {uid} {key}"));
        async { Err(failure("not_found", 404.0, "Not found.")) }.boxed()
    }
    fn rooms(&self, uid: &str) -> BoxFuture<'static, AccountsResult<Value>> {
        self.calls.lock().unwrap().push(format!("rooms {uid}"));
        async { Ok(json!({ "modRooms": [] })) }.boxed()
    }
}

fn write(file: &str, text: &str) {
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A whole number as JavaScript writes it (the page reads `1.0` and `1` as the same number).
fn js_numbers(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() && n.as_f64().is_some_and(|f| f.fract() == 0.0 && f.abs() < 9e15) => json!(n.as_f64().unwrap() as i64),
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, js_numbers(v))).collect()),
        Value::Array(items) => Value::Array(items.into_iter().map(js_numbers).collect()),
        other => other,
    }
}

struct Run {
    dir: String,
    registry: Registry,
    recorded: Arc<RecordedEvents>,
    mods: Option<ModsManager>,
    dolphin: Arc<Dolphin>,
    accounts: Arc<Accounts>,
    open_path_answer: Arc<Mutex<String>>,
    calls: Calls,
    log: Arc<ppo_core::log::Captured>,
    steps: Vec<Value>,
}

impl Run {
    fn at(&self, parts: &[&str]) -> String {
        let mut all = vec![self.dir.as_str()];
        all.extend_from_slice(parts);
        node_path::join(&all)
    }

    fn mask(&self, value: &Value) -> Value {
        let mut text = serde_json::to_string(value).unwrap();
        let escaped = serde_json::to_string(&self.dir).unwrap();
        let escaped = &escaped[1..escaped.len() - 1];
        let twice = serde_json::to_string(escaped).unwrap();
        text = text.replace(&twice[1..twice.len() - 1], "<dir>");
        text = text.replace(escaped, "<dir>");
        let subs = [
            (r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", "<uuid>"),
            (r"(\d+):\d{9,}(\.\d+)?", "${1}:<mtime>"),
            (r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?Z", "<date>"),
            (r"\d+ ms\b", "<n> ms"),
            (r"\d+\.\d s\b", "<n> s"),
        ];
        for (pattern, with) in subs {
            text = Regex::new(pattern).unwrap().replace_all(&text, with).into_owned();
        }
        serde_json::from_str(&text).unwrap()
    }

    async fn settle(&self) {
        if let Some(mods) = &self.mods {
            for _ in 0..600 {
                if mods.get_state().hashing.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    async fn record(&mut self, mut step: Value, output: Value) -> Value {
        self.settle().await;
        let events: Vec<Value> = self.recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect();
        let calls: Vec<String> = self.calls.lock().unwrap().drain(..).collect();
        let log: Vec<String> = self
            .log
            .take()
            .into_iter()
            .map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text))
            .filter(|l| !l.starts_with("error (ipc)"))
            .collect();
        let map = step.as_object_mut().unwrap();
        map.insert("output".into(), js_numbers(output.clone()));
        map.insert("events".into(), js_numbers(Value::Array(events)));
        map.insert("calls".into(), json!(calls));
        map.insert("log".into(), json!(log));
        let masked = self.mask(&step);
        self.steps.push(masked);
        output
    }

    async fn invoke(&mut self, channel: &str, payload: Value) -> Value {
        let answer = self.registry.invoke(channel, payload.clone()).expect("a handler").await;
        let output = match answer {
            Ok(v) => v,
            Err(err) => json!({ "error": err.js_string() }),
        };
        self.record(json!({ "op": "invoke", "channel": channel, "payload": payload }), output).await
    }

    async fn close(&mut self) {
        let closers: Vec<OnClose> = self.dolphin.closers.lock().unwrap().drain(..).collect();
        for close in closers {
            close().await;
        }
        self.record(json!({ "op": "close" }), Value::Null).await;
    }

    async fn set(&mut self, step: Value) {
        if let Some(err) = step.get("roomError") {
            *self.accounts.room_error.lock().unwrap() = if err.is_null() {
                None
            } else {
                Some(failure(err["code"].as_str().unwrap(), err["status"].as_f64().unwrap(), err["message"].as_str().unwrap()))
            };
        }
        if let Some(answer) = step.get("openPath").and_then(Value::as_str) {
            *self.open_path_answer.lock().unwrap() = answer.to_owned();
        }
        if let Some(room) = step.get("room") {
            self.accounts.rooms.lock().unwrap().push(room.clone());
        }
        let mut step = step;
        step.as_object_mut().unwrap().insert("op".into(), json!("set"));
        self.record(step, Value::Null).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_channel_answers_as_setup_ts_does() {
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/endpoints.json")).unwrap()).unwrap();
    let tmp = common::TempDir::new("mods-endpoints-");
    let dir = tmp.str();
    let at = |parts: &[&str]| {
        let mut all = vec![dir.as_str()];
        all.extend_from_slice(parts);
        node_path::join(&all)
    };
    // The player's own Dolphin folders: under the scratch folder (this binary has no other test).
    std::env::set_var("USERPROFILE", at(&["home"]));
    std::env::set_var("APPDATA", at(&["home", "AppData", "Roaming"]));
    let brawl_iso = at(&["games", "brawl.iso"]);
    let melee_iso = at(&["games", "melee.iso"]);
    write(&brawl_iso, "brawl");
    write(&melee_iso, "melee");
    let rex_dol = at(&["REX", "User", "Launcher", "REX Launcher.dol"]);
    write(&rex_dol, "rex");
    write(&at(&["REX", "User", "Wii", "title", "00010000", "52534245", "data", "autosv0.bin"]), "rex rules");
    write(
        &at(&["netplay", "User", "Cache", "CodeDatabase", "GALE01.txt"]),
        &["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n"),
    );

    let calls: Calls = Arc::default();
    let dolphin = Arc::new(Dolphin { dir: dir.clone(), calls: calls.clone(), closers: Arc::default(), mod_builds: Mutex::new(None) });
    let accounts = Arc::new(Accounts { calls: calls.clone(), room_error: Mutex::new(None), rooms: Mutex::new(Vec::new()) });
    let open_path_answer = Arc::new(Mutex::new(String::new()));
    let recorded = RecordedEvents::new();
    let mut r = Run {
        dir: dir.clone(),
        registry: Registry::new(),
        recorded: recorded.clone(),
        mods: None,
        dolphin: dolphin.clone(),
        accounts: accounts.clone(),
        open_path_answer: open_path_answer.clone(),
        calls: calls.clone(),
        log: ppo_core::log::capture(),
        steps: Vec::new(),
    };

    // The disc checks, as the script's stand-ins answer.
    let mut base = ModsManagerOptions::new(Arc::new(|| async { Ok(String::new()) }.boxed()));
    base.disc_identity = Some(Arc::new(|_tool, disc, _progress| {
        let answer = if disc.contains("melee") { "aa".repeat(20) } else { BRAWL_DISC.to_owned() };
        async move { Ok(answer) }.boxed()
    }));
    base.read_disc_info = Some(Arc::new(|_tool, disc| {
        let info = if disc.contains("melee") {
            DiscInfo { game_id: "GALE01".into(), title: "Super Smash Bros. Melee".into(), revision: 2.0, platform: DiscPlatform::Gamecube, title_id: None }
        } else {
            DiscInfo {
                game_id: "RSBE01".into(),
                title: "Super Smash Bros. Brawl".into(),
                revision: 1.0,
                platform: DiscPlatform::Wii,
                title_id: Some("0001000052534245".into()),
            }
        };
        async move { Ok(info) }.boxed()
    }));
    let settings = Arc::new(Mutex::new(json!({ "modBuilds": [], "settings": { "isoPath": null } })));
    let (c, answer) = (calls.clone(), open_path_answer.clone());
    let mods = setup(
        &mut r.registry,
        Events::new(recorded.clone()),
        ModsSetup {
            settings: Arc::new(Settings(settings.clone())),
            dolphin: dolphin.clone(),
            dolphin_setup: dolphin.clone(),
            accounts: accounts.clone(),
            open_path: Arc::new(move |p| {
                c.lock().unwrap().push(format!("openPath {p}"));
                let answer = answer.lock().unwrap().clone();
                async move { answer }.boxed()
            }),
            base: Some(base),
        },
    );
    r.mods = Some(mods);
    let channels = json!(r.registry.channels());
    r.record(json!({ "op": "setup" }), channels).await;

    r.invoke("mods_getState", json!({})).await;
    r.invoke("mods_inspectFolder", json!({ "folder": r.at(&["REX"]) })).await;
    let added = r.invoke("mods_addBuild", json!({ "input": { "name": "", "discPath": brawl_iso, "launcherPath": rex_dol, "sdPath": null } })).await;
    let rex = added["build"]["id"].as_str().unwrap().to_owned();
    r.invoke("mods_hashBuild", json!({ "id": rex })).await;
    let added = r.invoke("mods_addBuild", json!({ "input": { "name": "Melee", "discPath": melee_iso, "launcherPath": null, "sdPath": null } })).await;
    let melee = added["build"]["id"].as_str().unwrap().to_owned();
    r.invoke("mods_addBuild", json!({ "input": { "name": "Gone", "discPath": r.at(&["nowhere.iso"]), "launcherPath": null, "sdPath": null } })).await;
    r.invoke("mods_updateBuild", json!({ "id": rex, "input": { "name": "REX Mine" } })).await;
    r.invoke("mods_updateBuild", json!({ "id": "nope", "input": { "name": "x" } })).await;
    r.invoke("mods_hashBuild", json!({ "id": "nope" })).await;
    r.invoke("mods_checkFiles", json!({ "id": rex })).await;
    r.invoke("mods_cardCodesets", json!({ "sdPath": r.at(&["no card.raw"]), "discPath": brawl_iso })).await;
    r.invoke("mods_codeLists", json!({ "id": melee })).await;
    let mine = json!({ "name": "Mine", "kind": "gecko", "lines": ["04001234 00000001"] });
    let mut on = mine.clone();
    on["source"] = json!("yours");
    r.invoke("mods_setCodes", json!({ "id": melee, "codes": { "on": [on], "yours": [mine] } })).await;
    r.invoke("mods_databaseCodes", json!({ "id": melee })).await;
    r.invoke("mods_saveInfo", json!({ "id": rex })).await;
    r.invoke("mods_saveInfo", json!({ "id": melee })).await;
    r.invoke("mods_importSave", json!({ "id": rex, "source": r.at(&["no save"]) })).await;
    r.invoke("mods_openSaveFolder", json!({ "id": rex })).await;
    r.set(json!({ "openPath": "There is no application for this folder." })).await;
    r.invoke("mods_openSaveFolder", json!({ "id": rex })).await;
    r.invoke("mods_setController", json!({ "controller": "wiimote" })).await;
    r.invoke("mods_refreshControllers", json!({})).await;
    r.invoke("mods_dismissError", json!({})).await;
    r.invoke("mods_configureControllers", json!({})).await;

    r.invoke("mods_host", json!({ "buildId": rex, "public": true, "uid": "host" })).await;
    r.invoke("mods_host", json!({ "buildId": rex, "public": true, "uid": "host" })).await;
    r.invoke("mods_request", json!({ "request": { "op": "kick", "slot": 2 } })).await;
    r.invoke("mods_setController", json!({ "controller": "gc" })).await;
    r.invoke("mods_configureControllers", json!({})).await;
    r.close().await;

    r.invoke("mods_joinByCode", json!({ "uid": "u", "code": "ZZZZ" })).await;
    r.set(json!({ "roomError": { "code": "server_error", "status": 500, "message": "The server is down." } })).await;
    r.invoke("mods_joinByCode", json!({ "uid": "u", "code": "ZZZZ" })).await;
    r.set(json!({ "roomError": null })).await;
    let state = r.invoke("mods_getState", json!({})).await;
    let rex_build = state["builds"].as_array().unwrap().iter().find(|b| b["id"] == json!(rex)).unwrap().clone();
    r.set(json!({
        "room": {
            "code": "BKSD",
            "build": { "hash": rex_build["hash"], "name": "REX", "disc": BRAWL_DISC, "discLabel": "RSBE01" },
            "hostName": "ANGE",
            "players": 1,
            "open": 4,
        }
    }))
    .await;
    r.invoke("mods_joinByCode", json!({ "uid": "u", "code": "bksd" })).await;
    r.close().await;
    r.invoke("mods_join", json!({ "buildId": rex, "code": "BKSD", "uid": "u" })).await;
    r.invoke("mods_join", json!({ "buildId": rex, "code": "BKSD", "uid": "u", "trustHost": true })).await;
    r.close().await;
    r.invoke("mods_checkRoomCards", json!({ "uid": "u", "roomRoot": "r".repeat(64), "buildIds": [rex, melee] })).await;
    r.invoke("mods_setRoomGame", json!({ "roomHash": rex_build["hash"], "buildId": rex })).await;
    r.invoke("mods_setRoomGame", json!({ "roomHash": rex_build["hash"], "buildId": null })).await;
    r.invoke("mods_setRoomGame", json!({ "roomHash": rex_build["hash"], "buildId": "nope" })).await;
    r.invoke("mods_playOffline", json!({ "buildId": melee })).await;
    r.invoke("mods_playOffline", json!({ "buildId": rex })).await;
    r.close().await;
    r.invoke("mods_onlineBuildOf", json!({ "id": rex })).await;
    r.invoke("mods_onlineBuildOf", json!({ "id": "nope" })).await;
    r.invoke("mods_playOnline", json!({ "id": rex })).await;
    r.invoke("mods_playOnline", json!({ "id": "nope" })).await;
    r.invoke("mods_playOnlineGame", json!({ "gameId": "cobalt-1.34" })).await;
    r.invoke("mods_hasOnlineGame", json!({ "gameId": "cobalt-1.34" })).await;
    let builds = dolphin.mod_builds.lock().unwrap().clone().expect("setup gave the Dolphin manager its builds");
    r.record(json!({ "op": "modBuilds" }), Value::Array(builds())).await;
    r.invoke("mods_removeBuild", json!({ "id": melee })).await;
    r.invoke("mods_removeBuild", json!({ "id": "nope" })).await;
    r.invoke("mods_getState", json!({})).await;

    if let Ok(file) = std::env::var("PPO_MODS_GOLDEN_OUT") {
        std::fs::write(file, serde_json::to_string_pretty(&r.steps).unwrap()).unwrap();
    }
    let want = golden.as_array().unwrap();
    let mut wrong = Vec::new();
    for (got, want) in r.steps.iter().zip(want) {
        for key in ["op", "channel", "output", "events", "calls", "log"] {
            if got.get(key) != want.get(key) {
                let show = |v: Option<&Value>| v.map(|v| v.to_string()).unwrap_or_default();
                wrong.push(format!("step {} {}, {key}:\n  got  {}\n  want {}", want["op"], want["channel"], show(got.get(key)), show(want.get(key))));
            }
        }
    }
    assert_eq!(r.steps.len(), want.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
