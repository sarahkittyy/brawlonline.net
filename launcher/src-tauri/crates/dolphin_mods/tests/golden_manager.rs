//! The steps of tests/golden/manager.golden.ts on the Rust manager, with the same stand-ins: the
//! same answers or errors, events, log lines and Dolphins launched (see the script). One test in a
//! binary of its own, as it collects the process's log.

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::{BoxFuture, FutureExt};
use ppo_common::node_error::NodeError;
use ppo_common::node_path;
use ppo_dolphin_mods::disc_info::DiscInfo;
use ppo_dolphin_mods::mods_args::{ModsOfflineSaves, ModsRoomArg};
use ppo_dolphin_mods::mods_manager::*;
use ppo_dolphin_mods::room_save::RoomSaveStore;
use ppo_dolphin_mods::sd_listing::SdListingStore;
use ppo_dolphin_mods::types::*;
use regex::Regex;
use serde_json::{json, Value};

const BRAWL_DISC: &str = "a56ffa9437ddf80f4e4fa9c9bfddc7094d216483";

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
    user: String,
    launches: Arc<Mutex<Vec<Value>>>,
    closers: Arc<Mutex<Vec<OnClose>>>,
}

impl ModsDolphin for Dolphin {
    fn netplay_user_folder(&self) -> String {
        self.user.clone()
    }
    fn netplay_online_dir(&self) -> String {
        node_path::join(&[&self.user, "Online"])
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
    fn configure_netplay_dolphin(&self, _extra_args: Vec<String>, _on_close: Arc<dyn Fn() + Send + Sync>) -> BoxFuture<'static, ModsResult<()>> {
        async { Err(ModsError::named("TypeError", "this.dolphin.configureDolphin is not a function")) }.boxed()
    }
    fn launch_mods_dolphin(&self, build: Value, room: Option<ModsRoomArg>, on_close: OnClose, offline: Option<ModsOfflineSaves>) -> BoxFuture<'static, ModsResult<()>> {
        self.launches.lock().unwrap().push(json!({
            "build": build["id"],
            "room": room.map(|r| serde_json::to_value(r).unwrap()).unwrap_or(Value::Null),
            "saves": offline.map(|s| serde_json::to_value(s).unwrap()).unwrap_or(Value::Null),
        }));
        self.closers.lock().unwrap().push(on_close);
        async { Ok(()) }.boxed()
    }
    fn is_downloaded_card(&self, _sd_path: Option<&str>) -> bool {
        false
    }
    fn netplay_launcher_dol(&self) -> ModsResult<String> {
        Err(ModsError::named("TypeError", "this.dolphin.getInstallation is not a function"))
    }
}

#[derive(Clone, Default)]
struct Store(Arc<Mutex<HashMap<String, Vec<u8>>>>);

impl Store {
    fn up(&self, key: &str, bytes: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        self.0.lock().unwrap().insert(key.to_owned(), bytes);
        async { Ok(()) }.boxed()
    }
    fn down(&self, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        let found = self.0.lock().unwrap().get(key).cloned();
        async move { Ok(found) }.boxed()
    }
}

impl SdListingStore for Store {
    fn upload(&self, _uid: &str, root: &str, listing: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        self.up(root, listing)
    }
    fn fetch(&self, _uid: &str, root: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        self.down(root)
    }
}

impl RoomSaveStore for Store {
    fn upload(&self, _uid: &str, key: &str, pack: Vec<u8>) -> BoxFuture<'static, Result<(), NodeError>> {
        self.up(key, pack)
    }
    fn fetch(&self, _uid: &str, key: &str) -> BoxFuture<'static, Result<Option<Vec<u8>>, NodeError>> {
        self.down(key)
    }
}

fn write(file: &str, text: &str) {
    std::fs::create_dir_all(std::path::Path::new(file).parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// The bridge's undefined is the script's null (its replacer writes undefined as null); a whole
/// number is written as JavaScript writes it (the page reads `1.0` and `1` as the same number).
fn undefined_to_null(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_f64() && n.as_f64().is_some_and(|f| f.fract() == 0.0 && f.abs() < 9e15) => json!(n.as_f64().unwrap() as i64),
        Value::Object(map) if ppo_ipc::js::is_undefined(&Value::Object(map.clone())) => Value::Null,
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, undefined_to_null(v))).collect()),
        Value::Array(items) => Value::Array(items.into_iter().map(undefined_to_null).collect()),
        other => other,
    }
}

struct Run {
    dir: String,
    mods: ModsManager,
    settings: Arc<Mutex<Value>>,
    rooms: Arc<Mutex<HashMap<String, Value>>>,
    listings: Store,
    launches: Arc<Mutex<Vec<Value>>>,
    closers: Arc<Mutex<Vec<OnClose>>>,
    events: Arc<Mutex<Vec<Value>>>,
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
        text = text.replace(&escaped[1..escaped.len() - 1], "<tmp>");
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
        for _ in 0..600 {
            if self.mods.get_state().hashing.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }

    async fn step(&mut self, name: &str, outcome: ModsResult<Value>) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("step".into(), json!(name));
        let answer = match outcome {
            Ok(answer) => {
                out.insert("answer".into(), undefined_to_null(answer.clone()));
                answer
            }
            Err(err) => {
                out.insert("error".into(), json!(err.to_string()));
                Value::Null
            }
        };
        self.settle().await;
        let events: Vec<Value> = self.events.lock().unwrap().drain(..).collect();
        out.insert("events".into(), undefined_to_null(Value::Array(events)));
        let log: Vec<Value> = self.log.take().into_iter().map(|l| json!(format!("{} ({}): {}", l.level.name(), l.scope, l.text))).collect();
        out.insert("log".into(), Value::Array(log));
        let launches: Vec<Value> = self.launches.lock().unwrap().drain(..).collect();
        out.insert("launches".into(), Value::Array(launches));
        let masked = self.mask(&Value::Object(out));
        self.steps.push(masked);
        answer
    }

    async fn close_dolphin(&self) -> ModsResult<Value> {
        let closers: Vec<OnClose> = self.closers.lock().unwrap().drain(..).collect();
        for close in closers {
            close().await;
        }
        Ok(json!("<undefined>"))
    }
}

/// The same lines, those of each named game in the same order: the built-in Project+ and Brawl are
/// hashed at once (as in the original), and their lines interleave as the two tasks run.
fn interleaved(got: &Value, want: &Value, names: &[&str]) -> bool {
    let lines = |v: &Value| v.as_array().cloned().unwrap_or_default().into_iter().map(|l| l.as_str().unwrap_or_default().to_owned()).collect::<Vec<_>>();
    let (got, want) = (lines(got), lines(want));
    let mut sorted = (got.clone(), want.clone());
    sorted.0.sort();
    sorted.1.sort();
    sorted.0 == sorted.1
        && names.iter().all(|name| {
            let of = |lines: &[String]| lines.iter().filter(|l| l.contains(name)).cloned().collect::<Vec<_>>();
            of(&got) == of(&want)
        })
}

fn unit(r: ModsResult<()>) -> ModsResult<Value> {
    r.map(|()| json!("<undefined>"))
}

fn val<T: serde::Serialize>(r: ModsResult<T>) -> ModsResult<Value> {
    r.map(|v| serde_json::to_value(v).unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_manager_does_what_the_typescript_did() {
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/manager.json")).unwrap()).unwrap();
    let tmp = common::TempDir::new("mods-golden-");
    let dir = tmp.str();
    let at = |parts: &[&str]| {
        let mut all = vec![dir.as_str()];
        all.extend_from_slice(parts);
        node_path::join(&all)
    };
    let brawl_iso = at(&["games", "brawl.iso"]);
    let melee_iso = at(&["games", "melee.iso"]);
    write(&brawl_iso, "brawl");
    write(&melee_iso, "melee");
    let rex_dol = at(&["REX", "User", "Launcher", "REX Launcher.dol"]);
    let rex_card = at(&["REX", "User", "Wii", "sd.raw"]);
    write(&rex_dol, "rex");
    write(&rex_card, "rex card");
    write(&at(&["REX", "User", "Wii", "title", "00010000", "52534245", "data", "autosv0.bin"]), "rex rules");
    let user = at(&["netplay", "User"]);

    let settings = Arc::new(Mutex::new(json!({ "modBuilds": [], "settings": { "isoPath": null } })));
    let launches: Arc<Mutex<Vec<Value>>> = Arc::default();
    let closers: Arc<Mutex<Vec<OnClose>>> = Arc::default();
    let rooms: Arc<Mutex<HashMap<String, Value>>> = Arc::default();
    let listings = Store::default();
    let saves = Store::default();
    let tool = at(&["DolphinTool.exe"]);
    let mut options = ModsManagerOptions::new(Arc::new(move || {
        let tool = tool.clone();
        async move { Ok(tool) }.boxed()
    }));
    let looked = rooms.clone();
    options.lookup_room = Some(Arc::new(move |_uid, code| {
        let room = looked.lock().unwrap().get(&code).cloned();
        async move { Ok(room) }.boxed()
    }));
    options.sd_hash = Some(Arc::new(|_tool, sd, _user, _progress| async move { Ok(format!("root of {}", std::fs::read_to_string(&sd).unwrap())) }.boxed()));
    options.listings = Some(Arc::new(listings.clone()));
    let own = at(&["own Dolphin"]);
    options.own_dolphin_folders = Some(Arc::new(move || vec![own.clone()]));
    options.code_database = Some(Arc::new(|game_id| {
        let text = (game_id == "GALE01")
            .then(|| ["GALE01", "Super Smash Bros. Melee", "", "Debug Menu [someone]", "04001234 00000001", "Press Z", ""].join("\r\n"));
        async move { Ok(text) }.boxed()
    }));
    options.room_saves = Some(Arc::new(saves.clone()));
    options.collect_vff = Some(Arc::new(|_| async { Ok(None) }.boxed()));
    options.disc_identity = Some(Arc::new(|_tool, disc, _progress| {
        let answer = if disc.contains("melee") { "aa".repeat(20) } else { BRAWL_DISC.to_owned() };
        async move { Ok(answer) }.boxed()
    }));
    options.read_disc_info = Some(Arc::new(|_tool, disc| {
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
    let dolphin = Dolphin { user: user.clone(), launches: launches.clone(), closers: closers.clone() };
    let mods = ModsManager::new(Arc::new(Settings(settings.clone())), Arc::new(dolphin), options);
    let events: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = events.clone();
    mods.on_event(move |event| seen.lock().unwrap().push(serde_json::to_value(event).unwrap()));
    let mut r = Run { dir: dir.clone(), mods: mods.clone(), settings, rooms, listings, launches, closers, events, log: ppo_core::log::capture(), steps: Vec::new() };
    let id_of = |v: &Value| v["id"].as_str().unwrap_or_default().to_owned();

    r.step("the first state", val(Ok(mods.get_state()))).await;
    let o = val(mods.inspect_folder(&r.at(&["REX"])).await);
    r.step("inspectFolder of the mod's folder", o).await;
    let input = |name: &str, disc: &str, launcher: Option<&str>, sd: Option<&str>| ModBuildInput {
        name: name.into(),
        disc_path: disc.into(),
        launcher_path: launcher.map(str::to_owned),
        sd_path: sd.map(str::to_owned),
        card_codes: None,
    };
    let o = val(mods.add_build(input("", &brawl_iso, Some(&rex_dol), Some(&rex_card))).await);
    let rex = id_of(&r.step("addBuild of the mod", o).await);
    let o = val(mods.hash_build(&rex).await);
    r.step("hashBuild of the mod", o).await;
    let o = val(mods.add_build(input("Gone", &r.at(&["nowhere.iso"]), None, None)).await);
    r.step("addBuild of a disc that is not there", o).await;
    let o = val(mods.add_build(input("Melee", &melee_iso, None, None)).await);
    let melee = id_of(&r.step("addBuild of a GameCube game", o).await);
    let o = val(mods.add_build(input("REX again", &brawl_iso, Some(&rex_dol), Some(&rex_card))).await);
    r.step("addBuild of the mod again", o).await;
    let o = val(mods.update_build(&rex, ModBuildPatch { name: Some("REX Mine".into()), ..ModBuildPatch::default() }).await);
    r.step("updateBuild renames the mod", o).await;
    let o = val(mods.update_build("nope", ModBuildPatch { name: Some("x".into()), ..ModBuildPatch::default() }).await);
    r.step("updateBuild of an unknown game", o).await;

    write(&node_path::join(&[&user, "Launcher", "Project+ Netplay Launcher.dol"]), "launcher");
    write(&node_path::join(&[&user, "Wii", "sd.raw"]), "pplus card");
    r.settings.lock().unwrap()["settings"]["isoPath"] = json!(brawl_iso);
    mods.refresh_built_in().await;
    r.step("refreshBuiltIn with P+ installed and the Brawl disc set", Ok(json!("<undefined>"))).await;
    let built_in: Vec<Value> = mods.builds().into_iter().map(Value::Object).filter(|b| b["builtIn"] == true).collect();
    for b in &built_in {
        let o = val(mods.hash_build(&id_of(b)).await);
        r.step(&format!("hashBuild of {}", b["name"].as_str().unwrap()), o).await;
    }
    r.step("the builds", val(Ok(mods.builds()))).await;
    let o = val(mods.check_files(&rex).await);
    r.step("checkFiles of the mod", o).await;
    let o = val(mods.check_files("nope").await);
    r.step("checkFiles of an unknown game", o).await;
    let o = val(mods.code_lists(&melee).await);
    r.step("codeLists of the GameCube game", o).await;
    let o = val(mods.database_codes(&melee).await);
    r.step("databaseCodes of the GameCube game", o).await;
    let codes: ModBuildCodes = serde_json::from_value(json!({
        "on": [{ "name": "Mine", "kind": "gecko", "lines": ["04001234 00000001"], "source": "yours" }],
        "yours": [{ "name": "Mine", "kind": "gecko", "lines": ["04001234 00000001"] }],
    }))
    .unwrap();
    let o = mods.set_codes(&melee, codes).await;
    r.step("setCodes of the GameCube game", o).await;

    let host = || ModsHostOptions { build_id: rex.clone(), public: true, uid: Some("host".into()), search: None };
    let o = unit(mods.host(host()).await);
    r.step("host of the mod", o).await;
    let o = unit(mods.host(host()).await);
    r.step("host again while Dolphin is open", o).await;
    r.step("the state with a room open", val(Ok(mods.get_state()))).await;
    let o = async {
        std::fs::create_dir_all(node_path::join(&[&user, "Online"])).unwrap();
        mods.request(ModRoomRequest::Kick { slot: 2 }).await?;
        Ok(serde_json::from_str::<Value>(&std::fs::read_to_string(node_path::join(&[&user, "Online", "mods-request.json"])).unwrap()).unwrap())
    }
    .await;
    r.step("request of a kick", o).await;
    let o = r.close_dolphin().await;
    r.step("Dolphin closes", o).await;

    let by_code = |code: &str| ModsJoinByCodeOptions { uid: "u".into(), code: code.into() };
    let o = val(mods.join_by_code(by_code("")).await);
    r.step("joinByCode with no code", o).await;
    let o = val(mods.join_by_code(by_code("ZZZZ")).await);
    r.step("joinByCode of no room", o).await;
    let rex_build = Value::Object(mods.builds().into_iter().find(|b| b["id"] == json!(rex)).unwrap());
    r.rooms.lock().unwrap().insert(
        "BKSD".into(),
        json!({
            "code": "BKSD",
            "build": { "hash": rex_build["hash"], "name": "REX", "disc": BRAWL_DISC, "discLabel": "RSBE01", "sd": rex_build["parts"]["sdCard"] },
            "hostName": "ANGE",
            "players": 1,
            "open": 4,
            "started": false,
        }),
    );
    let o = val(mods.join_by_code(by_code("bksd")).await);
    r.step("joinByCode of a room of the mod", o).await;
    let o = r.close_dolphin().await;
    r.step("Dolphin closes after the join", o).await;

    r.rooms.lock().unwrap().insert(
        "CARD".into(),
        json!({
            "code": "CARD",
            "build": { "hash": rex_build["hash"], "name": "REX", "disc": BRAWL_DISC, "discLabel": "RSBE01", "sd": "other root" },
            "hostName": "NEST",
            "players": 2,
            "open": 2,
        }),
    );
    r.listings.0.lock().unwrap().insert("other root".into(), vec![4, 0, 0, 0, 1, 2, 3, 4]);
    let join = |sd_sync: Option<ModsSdChoice>| ModsJoinOptions {
        build_id: rex.clone(),
        code: "CARD".into(),
        uid: Some("u".into()),
        sd_sync,
        disc_only: None,
        search: None,
        trust_host: None,
    };
    let o = val(mods.join(join(None)).await);
    r.step("join of a room with another SD card", o).await;
    let o = val(mods.join(join(Some(ModsSdChoice::Yes))).await);
    r.step("join of it, yes to the SD card", o).await;
    let o = r.close_dolphin().await;
    r.step("Dolphin closes after the SD card join", o).await;

    let o = unit(mods.play_offline(&melee).await);
    r.step("playOffline of the GameCube game", o).await;
    let o = r.close_dolphin().await;
    r.step("Dolphin closes after offline play", o).await;
    let o = val(mods.save_info(&rex).await);
    r.step("saveInfo of the mod", o).await;
    let o = val(mods.save_info(&melee).await);
    r.step("saveInfo of the GameCube game", o).await;
    let o = val(mods.save_folder(&rex).await);
    r.step("saveFolder of the mod", o).await;
    let o = val(mods.import_save(&rex, &r.at(&["no save"])).await);
    r.step("importSave from a folder that is not there", o).await;
    let o = val(
        mods.check_room_cards(ModsRoomCardsOptions { uid: "u".into(), room_root: "other root".into(), build_ids: vec![rex.clone(), melee.clone(), "nope".into()] })
            .await,
    );
    r.step("checkRoomCards", o).await;
    let o = unit(mods.set_room_game(&"h".repeat(64), Some("nope")).await);
    r.step("setRoomGame of an unknown game", o).await;
    let o = unit(mods.set_room_game(rex_build["hash"].as_str().unwrap(), Some(&rex)).await);
    r.step("setRoomGame of the mod", o).await;
    let o = unit(mods.set_controller(ModsController::Wiimote).await);
    r.step("setController", o).await;
    r.step("controller", val(Ok(mods.controller()))).await;
    let o = unit(mods.remove_build(&id_of(&built_in[0])).await);
    r.step("removeBuild of the built-in Project+", o).await;
    let o = unit(mods.remove_build(&rex).await);
    r.step("removeBuild of the mod", o).await;
    let o = unit(mods.remove_build("nope").await);
    r.step("removeBuild of an unknown game", o).await;
    r.step("the last state", val(Ok(mods.get_state()))).await;

    // (To compare by hand: the steps as this run made them.)
    if let Ok(file) = std::env::var("PPO_MODS_GOLDEN_OUT") {
        std::fs::write(file, serde_json::to_string_pretty(&r.steps).unwrap()).unwrap();
    }
    let want = golden.as_array().unwrap();
    let mut wrong = Vec::new();
    for (got, want) in r.steps.iter().zip(want) {
        for key in ["step", "answer", "error", "events", "log", "launches"] {
            if key == "log" && interleaved(&got["log"], &want["log"], &["Project+ v3.2.1", "Brawl (USA)"]) {
                continue;
            }
            if got.get(key) != want.get(key) {
                wrong.push(format!("step {}, {key}:\n  got  {}\n  want {}", want["step"], got.get(key).map(|v| v.to_string()).unwrap_or_default(), want.get(key).map(|v| v.to_string()).unwrap_or_default()));
            }
        }
    }
    assert_eq!(r.steps.len(), want.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
