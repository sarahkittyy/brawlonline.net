//! The 29 endpoints given payloads of every wrong shape (tests/golden/payload.golden.ts), on the same
//! two games and stand-ins as setup.ts was: the answer or the rejection's text, the events, the calls
//! made of the managers and the log's lines. After each step a Dolphin started is closed and the
//! settings are put back, as the script does. One test in a binary of its own: it points
//! USERPROFILE, APPDATA and TZ at its own and collects the process's log.
//!
//! Three things the golden file has that the port cannot give, each compared as named here:
//! - a null payload, and an `undefined` in a list, arrive as the bridge sends them, which is the
//!   same as no payload and a null (ppo_ipc's `plain`): those steps are compared with the step of
//!   the value they arrive as;
//! - texts that name a variable are the launcher's bundle's (`n.trim is not a function`), where the
//!   golden script ran the TypeScript (`code.trim is not a function`);
//! - a Date's text names its zone by the IANA name (V8: ICU's long name).
//!
//! The steps in `NOT_PORTED` are not compared: what they do is listed in PORT_NOTES.md.
#![cfg(windows)]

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

/// The TypeScript's names in V8's texts, and the launcher's bundle's (release/app/dist/main/app.js).
const BUNDLE_NAMES: [(&str, &str); 4] = [
    ("code.trim is not a function", "n.trim is not a function"),
    ("options.buildIds is not iterable", "e.buildIds is not iterable"),
    ("codes.on.map is not a function", "n.on.map is not a function"),
    ("codes.yours.map is not a function", "n.yours.map is not a function"),
];

/// A uid that is truthy but whose text is empty (`[]`): the original looks the room up with it
/// and sends its card's listing; the port's uid is its text, and an empty one is none.
const NOT_PORTED: [(&str, &str); 2] = [("mods_host", "uid []"), ("mods_join", "uid []")];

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
    fn set_mod_builds(&self, _builds: ModBuildsFn) {}
    fn launch_plus_family_dolphin(&self, build: Value) -> BoxFuture<'static, ModsResult<Value>> {
        self.call(format!("launchPlusFamilyDolphin {}", build["id"].as_str().unwrap_or_default()));
        async { Ok(json!({ "status": "unsupported" })) }.boxed()
    }
}

struct Accounts {
    calls: Calls,
    rooms: Mutex<Vec<Value>>,
}

fn failure(code: &str, status: f64, message: &str) -> AccountsFailure {
    AccountsFailure { code: code.into(), status, message: message.into() }
}

impl ModsAccounts for Accounts {
    fn mod_room(&self, uid: &str, code: &str) -> BoxFuture<'static, AccountsResult<Value>> {
        self.calls.lock().unwrap().push(format!("modRoom {uid} {code}"));
        let answer = self.rooms.lock().unwrap().iter().find(|r| r["code"] == code).cloned().ok_or_else(|| failure("unknown_room", 404.0, "No such room."));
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

/// The script's `mask`: the folder, the working folder, UUIDs, times and durations.
fn mask(dir: &str, value: &Value) -> Value {
    let mut text = serde_json::to_string(value).unwrap();
    let escaped = |s: &str| {
        let e = serde_json::to_string(s).unwrap();
        e[1..e.len() - 1].to_owned()
    };
    let once = escaped(dir);
    text = text.replace(&escaped(&once), "<dir>");
    text = text.replace(&once, "<dir>");
    text = text.replace(&escaped(&std::env::current_dir().unwrap().to_string_lossy()), "<cwd>");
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

/// A Date's text without its zone's name: "GMT+0100 (...)".
fn without_zone_names(text: &str) -> String {
    Regex::new(r"(GMT[+-]\d{4}) \([^)]*\)").unwrap().replace_all(text, "$1 (zone)").into_owned()
}

async fn settle(mods: &ModsManager, ms: u64) {
    for _ in 0..600 {
        if mods.get_state().hashing.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_endpoints_take_any_payload_as_the_original_did() {
    let file: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/payload.json")).unwrap()).unwrap();
    // (The golden file's dates are in its zone.)
    std::env::set_var("TZ", file["zone"].as_str().unwrap());
    let tmp = common::TempDir::new("mods-payload-");
    let dir = tmp.str();
    let at = |parts: &[&str]| {
        let mut all = vec![dir.as_str()];
        all.extend_from_slice(parts);
        node_path::join(&all)
    };
    std::env::set_var("USERPROFILE", at(&["home"]));
    std::env::set_var("APPDATA", at(&["home", "AppData", "Roaming"]));
    let brawl_iso = at(&["games", "brawl.iso"]);
    let melee_iso = at(&["games", "melee.iso"]);
    write(&brawl_iso, "brawl");
    write(&melee_iso, "melee");
    let rex_dol = at(&["REX", "User", "Launcher", "REX Launcher.dol"]);
    write(&rex_dol, "rex");
    write(
        &at(&["netplay", "User", "Cache", "CodeDatabase", "GALE01.txt"]),
        &["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n"),
    );

    let calls: Calls = Arc::default();
    let dolphin = Arc::new(Dolphin { dir: dir.clone(), calls: calls.clone(), closers: Arc::default() });
    let accounts = Arc::new(Accounts { calls: calls.clone(), rooms: Mutex::new(Vec::new()) });
    let recorded = RecordedEvents::new();
    let log = ppo_core::log::capture();
    let mut registry = Registry::new();

    // The disc checks, as the script's stand-ins answer.
    let mut base = ModsManagerOptions::new(Arc::new(|| async { Ok(String::new()) }.boxed()));
    let c = calls.clone();
    base.disc_identity = Some(Arc::new(move |_tool, disc, _progress| {
        c.lock().unwrap().push(format!("discIdentity {disc}"));
        let answer = if disc.contains("melee") { "aa".repeat(20) } else { BRAWL_DISC.to_owned() };
        async move { Ok(answer) }.boxed()
    }));
    let c = calls.clone();
    base.read_disc_info = Some(Arc::new(move |_tool, disc| {
        c.lock().unwrap().push(format!("readDiscInfo {disc}"));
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
    let c = calls.clone();
    let mods = setup(
        &mut registry,
        Events::new(recorded.clone()),
        ModsSetup {
            settings: Arc::new(Settings(settings.clone())),
            dolphin: dolphin.clone(),
            dolphin_setup: dolphin.clone(),
            accounts: accounts.clone(),
            open_path: Arc::new(move |p| {
                c.lock().unwrap().push(format!("openPath {p}"));
                async { String::new() }.boxed()
            }),
            base: Some(base),
        },
    );
    settle(&mods, 300).await;
    let rex = registry.invoke("mods_addBuild", json!({ "input": { "name": "", "discPath": brawl_iso, "launcherPath": rex_dol, "sdPath": null } })).unwrap().await.unwrap();
    settle(&mods, 300).await;
    let melee = registry.invoke("mods_addBuild", json!({ "input": { "name": "Melee", "discPath": melee_iso, "launcherPath": null, "sdPath": null } })).unwrap().await.unwrap();
    settle(&mods, 300).await;
    let (rex, melee) = (rex["build"]["id"].as_str().unwrap().to_owned(), melee["build"]["id"].as_str().unwrap().to_owned());
    let rex_hash = mods.builds().into_iter().find(|b| b["id"] == json!(rex)).unwrap()["hash"].clone();
    accounts.rooms.lock().unwrap().push(json!({
        "code": "BKSD",
        "build": { "hash": rex_hash, "name": "REX", "disc": BRAWL_DISC, "discLabel": "RSBE01" },
        "hostName": "ANGE",
        "players": 1,
        "open": 4,
    }));
    let saved = settings.lock().unwrap().clone();
    recorded.take();
    calls.lock().unwrap().clear();
    log.take();

    // (A text of a payload: "<dir>" is the folder, with "/" for the separator after it; "<rex>" and
    // "<melee>" the games' ids.)
    fn given(value: &Value, dir: &str, rex: &str, melee: &str) -> Value {
        match value {
            Value::String(s) if s.starts_with("<dir>") => {
                let mut parts = vec![dir];
                parts.extend(s["<dir>".len()..].split('/').filter(|p| !p.is_empty()));
                Value::String(node_path::join(&parts))
            }
            Value::String(s) if s == "<rex>" => Value::String(rex.to_owned()),
            Value::String(s) if s == "<melee>" => Value::String(melee.to_owned()),
            Value::Array(items) => Value::Array(items.iter().map(|v| given(v, dir, rex, melee)).collect()),
            Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), given(v, dir, rex, melee))).collect()),
            other => other.clone(),
        }
    }

    let steps = file["steps"].as_array().unwrap();
    let of = |channel: &str, name: &str| -> &Value {
        steps.iter().find(|s| s["channel"] == channel && s["name"] == name).unwrap_or_else(|| panic!("no step {channel} {name}"))
    };
    let mut wrong = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let channel = step["channel"].as_str().unwrap();
        let name = step["name"].as_str().unwrap();
        let payload = given(&step["payload"], &dir, &rex, &melee);
        let answered = registry.invoke(channel, payload).unwrap_or_else(|| panic!("no handler of {channel}")).await;
        let mut got = match answered {
            Ok(answer) => json!({ "result": answer }),
            Err(err) => json!({ "error": err.js_string() }),
        };
        settle(&mods, 30).await;
        let closers: Vec<OnClose> = dolphin.closers.lock().unwrap().drain(..).collect();
        for close in closers {
            close().await;
        }
        settle(&mods, 30).await;
        got["events"] = Value::Array(recorded.take().into_iter().map(|(channel, payload)| json!([channel, payload])).collect());
        got["calls"] = json!(calls.lock().unwrap().drain(..).collect::<Vec<_>>());
        got["log"] = json!(log
            .take()
            .into_iter()
            .map(|l| format!("{} ({}): {}", l.level.name(), l.scope, l.text))
            .filter(|l| !l.starts_with("error (ipc)"))
            .collect::<Vec<_>>());
        let got = mask(&dir, &got);
        *settings.lock().unwrap() = saved.clone();
        mods.dismiss_error();
        recorded.take();

        // What the step's payload arrives as.
        let theirs = if name == "payload null" {
            of(channel, "payload no payload")
        } else if name.contains("[undefined]") {
            of(channel, &name.replace("[undefined]", "[null]"))
        } else {
            step
        };
        let mut expected = json!({});
        for key in ["result", "error", "events", "calls", "log"] {
            if let Some(v) = theirs.get(key) {
                expected[key] = v.clone();
            }
        }
        let mut text = serde_json::to_string(&expected).unwrap();
        for (source, bundle) in BUNDLE_NAMES {
            text = text.replace(source, bundle);
        }
        let expected = without_zone_names(&text);
        let got = without_zone_names(&serde_json::to_string(&got).unwrap());
        // As text: a parsed comparison could take `1.0` for `1`.
        if got != expected && !NOT_PORTED.contains(&(channel, name)) {
            wrong.push(format!("step {i} {channel} {name}:\n  got  {got}\n  want {expected}"));
        }
    }
    if let Ok(out) = std::env::var("PPO_MODS_PAYLOAD_DIFF") {
        std::fs::write(out, wrong.join("\n")).unwrap();
    }
    assert!(wrong.is_empty(), "{} of {} steps differ:\n{}", wrong.len(), steps.len(), wrong.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}
